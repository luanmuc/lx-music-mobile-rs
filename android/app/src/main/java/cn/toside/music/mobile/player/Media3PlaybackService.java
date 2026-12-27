package cn.toside.music.mobile.player;

import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.media.AudioDeviceInfo;
import android.media.AudioManager;
import android.net.Uri;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.util.Log;

import androidx.annotation.OptIn;
import androidx.core.app.NotificationCompat;
import androidx.media3.common.AudioAttributes;
import androidx.media3.common.C;
import androidx.media3.common.ForwardingPlayer;
import androidx.media3.common.MediaItem;
import androidx.media3.common.Player;
import androidx.media3.common.TrackSelectionParameters;
import androidx.media3.common.util.UnstableApi;
import androidx.media3.common.util.Util;
import androidx.media3.database.StandaloneDatabaseProvider;
import androidx.media3.datasource.DataSource;
import androidx.media3.datasource.DefaultDataSource;
import androidx.media3.datasource.DefaultHttpDataSource;
import androidx.media3.datasource.cache.CacheDataSource;
import androidx.media3.datasource.cache.LeastRecentlyUsedCacheEvictor;
import androidx.media3.datasource.cache.SimpleCache;
import androidx.media3.exoplayer.DefaultLoadControl;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.drm.DrmSessionManagerProvider;
import androidx.media3.exoplayer.source.MediaSource;
import androidx.media3.exoplayer.source.ProgressiveMediaSource;
import androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy;
import androidx.media3.extractor.DefaultExtractorsFactory;
import androidx.media3.session.CommandButton;
import androidx.media3.session.DefaultMediaNotificationProvider;
import androidx.media3.session.MediaNotification;
import androidx.media3.session.MediaSession;
import androidx.media3.session.MediaSessionService;
import androidx.media3.session.SessionCommand;
import androidx.media3.session.SessionCommands;
import androidx.media3.session.SessionResult;

import com.google.common.collect.ImmutableList;
import com.google.common.util.concurrent.Futures;
import com.google.common.util.concurrent.ListenableFuture;

import java.io.File;
import java.util.List;

import cn.toside.music.mobile.R;
import cn.toside.music.mobile.player.focus.AudioFocusPolicy;
import cn.toside.music.mobile.player.focus.PendingSlots;

/**
 * Rust 播放控制层之下的 Media3 薄执行层。
 *
 * <p>只负责 ExoPlayer / MediaSession 原语：队列装载、播放暂停停止、seek、切歌、重复/随机模式、
 * 音量、倍速/音高、音频焦点与噪声耳机处理、媒体通知和前台服务生命周期。
 * 所有播放策略（取链、下一首选择、重试、淡入淡出、状态回写）均归 Rust 控制层，
 * Java 侧不保存业务状态机，也不主动改写播放队列。</p>
 *
 * <p>音频焦点策略逐行移植原版 fork 的 {@link AudioFocusPolicy}（纯逻辑状态机）与
 * {@link PendingSlots}（待执行任务代次），与 B27 {@code MusicManager} 的焦点/噪声/开关行为一致：
 * Media3 内置 AudioFocusManager 始终关闭，焦点只由本服务申请与释放。</p>
 */
@OptIn(markerClass = UnstableApi.class)
public class Media3PlaybackService extends MediaSessionService {
    private static final String TAG = "LXMedia3Service";
    private static final String CMD_UPDATE_FOCUS_OPTIONS = "lx.updateFocusOptions";
    private static final String CMD_SET_USER_VOLUME = "lx.setUserVolume";
    private static final String CMD_TOGGLE_DESKTOP_LYRIC = "lx.toggleDesktopLyric";
    private static final String CMD_CYCLE_REPEAT = "lx.cycleRepeat";
    private static final String CMD_SET_NOTIFICATION_REPEAT_MODE = "lx.setNotificationRepeatMode";
    private static final String CMD_SET_LYRIC_BUTTON_ACTIVE = "lx.setLyricButtonActive";
    private static final String CHANNEL_ID = "MusicService";

    private ExoPlayer player;
    private ForwardingPlayer sessionPlayer;
    private MediaSession session;
    private SimpleCache cache;
    private static volatile SimpleCache sharedCache;
    private Handler mainHandler;
    private AudioManager audioManager;
    private PowerManager.WakeLock wakeLock;
    private WifiManager.WifiLock wifiLock;
    private int previousPlaybackState = AudioFocusPolicy.PS_NONE;
    private static volatile int audioSessionId = 0;

    // lx-music fork B27：焦点精细处理（默认全开，与 defaultSetting.ts 一致）。
    private boolean handleAudioFocus = true;
    private boolean autoResumeAfterInterrupt = true;
    private boolean duckOnTransientDuck = true;
    private boolean hasAudioFocus = false;
    private boolean receivingNoisyEvents = false;
    private final AudioFocusPolicy focusPolicy = new AudioFocusPolicy();
    private final PendingSlots pendingSlots = new PendingSlots();
    private Runnable pendingResume = null;
    private Runnable pendingRecheck = null;
    // 通知栏自定义按钮状态（对应原版 MetadataManager 的 lyricButtonActive / repeatMode）。
    private int notificationRepeatMode = 1;
    private boolean lyricButtonActive = false;

    private final AudioManager.OnAudioFocusChangeListener audioFocusListener = focusChange -> {
        if (player == null || !handleAudioFocus) return;
        switch (focusChange) {
            case AudioManager.AUDIOFOCUS_GAIN:
                dispatch(AudioFocusPolicy.Event.GAIN);
                break;
            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                dispatch(AudioFocusPolicy.Event.LOSS_TRANSIENT);
                break;
            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK:
                dispatch(AudioFocusPolicy.Event.LOSS_CAN_DUCK);
                break;
            case AudioManager.AUDIOFOCUS_LOSS:
                dispatch(AudioFocusPolicy.Event.LOSS_PERMANENT);
                break;
            default:
                break;
        }
    };

    private final BroadcastReceiver noisyReceiver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            // 耳机拔线/蓝牙断开交给策略处理（复位压低音量 + 明确不续播，避免挂断电话后外放）。
            if (handleAudioFocus) {
                dispatch(AudioFocusPolicy.Event.NOISY_DISCONNECTED);
            } else if (player != null) {
                // 关闭焦点接管时仍保留拔线暂停的安全行为，直接原生暂停。
                player.pause();
            }
        }
    };

    /** 对应原版 RNTP LocalPlayback.isCached：SimpleCache.getCachedSpans(url) 非空即命中。 */
    public static boolean isCached(String url) {
        SimpleCache current = sharedCache;
        if (current == null || url == null || url.isEmpty()) return false;
        try {
            return !current.getCachedSpans(url).isEmpty();
        } catch (Exception ignored) {
            return false;
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();
        mainHandler = new Handler(Looper.getMainLooper());
        audioManager = (AudioManager) getSystemService(Context.AUDIO_SERVICE);
        initPlaybackLocks();
        ensureNotificationChannel();
        setMediaNotificationProvider(new LxNotificationProvider());

        AudioAttributes audioAttributes = new AudioAttributes.Builder()
                .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
                .setUsage(C.USAGE_MEDIA)
                .build();
        // 对应原版 B27 setupPlayer({ maxBuffer: 1000, ... }) 派生出的 DefaultLoadControl：
        // minBuffer=50s（默认）、maxBuffer=1000s（1000 * 1000ms）、playBuffer=1s、rebuffer=2s、backBuffer=0。
        DefaultLoadControl loadControl = new DefaultLoadControl.Builder()
                .setBufferDurationsMs(50_000, 1_000_000, 1_000, 2_000)
                .setBackBuffer(0, false)
                .build();
        ExoPlayer.Builder builder = new ExoPlayer.Builder(this)
                // 与原版 MusicManager 一致：内置 AudioFocusManager 必须关闭，焦点统一由本服务管理。
                .setAudioAttributes(audioAttributes, false)
                .setHandleAudioBecomingNoisy(false)
                .setLoadControl(loadControl)
                // 原版 fork 显式 WAKE_MODE_NONE，唤醒交由本服务按 onPlay/onPause/onStop 手动持有 PARTIAL_WAKE_LOCK。
                .setWakeMode(C.WAKE_MODE_NONE);
        // 对应原版 RNTP LocalPlayback：缓存目录 files/TrackPlayer，maxCacheSize = cacheSize(MB) * 1024 * 1024。
        long cacheBytes = PlayerBridge.getCacheSizeMb() * 1024L * 1024L;
        if (cacheBytes > 0) {
            File cacheDir = new File(getFilesDir(), "TrackPlayer");
            cache = new SimpleCache(
                    cacheDir,
                    new LeastRecentlyUsedCacheEvictor(cacheBytes),
                    new StandaloneDatabaseProvider(this));
            sharedCache = cache;
        }
        // 逐轨数据源：本地走 DefaultDataSource；远程按 track.userAgent 建 DefaultHttpDataSource，
        // 启用跨协议重定向与 8s 超时，并按原版仅对远程轨启用 CacheDataSource（FLAG_IGNORE_CACHE_ON_ERROR）。
        builder.setMediaSourceFactory(new LxMediaSourceFactory(this, cache));
        player = builder.build();
        // 原版 setupPlayer 显式写入音频卸载偏好：关闭时也写 DISABLED，不带无缝/变速约束。
        applyAudioOffload(player, PlayerBridge.getAudioOffloadEnabled());
        audioSessionId = player.getAudioSessionId();
        previousPlaybackState = forkPlaybackState(player);
        player.addListener(new Player.Listener() {
            @Override
            public void onPlaybackStateChanged(int playbackState) {
                handlePlaybackStateChange();
            }

            @Override
            public void onPlayWhenReadyChanged(boolean playWhenReady, int reason) {
                handlePlaybackStateChange();
            }

            @Override
            public void onPlaybackSuppressionReasonChanged(int playbackSuppressionReason) {
                handlePlaybackStateChange();
            }
        });

        sessionPlayer = new ForwardingPlayer(player) {
            @Override
            public void play() {
                if (handleAudioFocus && !requestAudioFocus()) {
                    dispatch(AudioFocusPolicy.Event.FOCUS_DENIED);
                    return;
                }
                dispatch(AudioFocusPolicy.Event.USER_PLAY);
                ensureNoisyReceiver();
                super.play();
            }

            @Override
            public void pause() {
                dispatch(AudioFocusPolicy.Event.USER_PAUSE);
                super.pause();
            }

            @Override
            public void setPlayWhenReady(boolean playWhenReady) {
                // controller.setPlayWhenReady(true) / setQueue 的自动播放可能直接走该入口。
                if (playWhenReady) {
                    if (handleAudioFocus && !requestAudioFocus()) {
                        dispatch(AudioFocusPolicy.Event.FOCUS_DENIED);
                        return;
                    }
                    dispatch(AudioFocusPolicy.Event.USER_PLAY);
                    ensureNoisyReceiver();
                } else {
                    dispatch(AudioFocusPolicy.Event.USER_PAUSE);
                }
                super.setPlayWhenReady(playWhenReady);
            }

            @Override
            public void stop() {
                cancelPendingResume();
                cancelPendingRecheck();
                resetFocus();
                abandonAudioFocus();
                unregisterNoisyReceiver();
                super.stop();
            }

            @Override
            public void setVolume(float volume) {
                // 程序音量（初始化设定值/淡入淡出/睡眠渐弱）走这里，不标记 USER_VOLUME。
                applyProgrammaticVolume(volume);
            }
        };

        session = new MediaSession.Builder(this, sessionPlayer)
                .setId("lx-music-rs")
                .setCallback(new MediaSession.Callback() {
                    @Override
                    public MediaSession.ConnectionResult onConnect(MediaSession session, MediaSession.ControllerInfo controller) {
                        SessionCommands commands = new SessionCommands.Builder()
                                .add(new SessionCommand(CMD_UPDATE_FOCUS_OPTIONS, Bundle.EMPTY))
                                .add(new SessionCommand(CMD_SET_USER_VOLUME, Bundle.EMPTY))
                                .add(new SessionCommand(CMD_TOGGLE_DESKTOP_LYRIC, Bundle.EMPTY))
                                .add(new SessionCommand(CMD_CYCLE_REPEAT, Bundle.EMPTY))
                                .add(new SessionCommand(CMD_SET_NOTIFICATION_REPEAT_MODE, Bundle.EMPTY))
                                .add(new SessionCommand(CMD_SET_LYRIC_BUTTON_ACTIVE, Bundle.EMPTY))
                                .build();
                        return new MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                                .setAvailableSessionCommands(commands)
                                .build();
                    }

                    @Override
                    public ListenableFuture<SessionResult> onCustomCommand(
                            MediaSession session,
                            MediaSession.ControllerInfo controller,
                            SessionCommand customCommand,
                            Bundle args) {
                        if (CMD_UPDATE_FOCUS_OPTIONS.equals(customCommand.customAction)) {
                            updateFocusOptions(
                                    args.getBoolean("handleAudioFocus", true),
                                    args.getBoolean("autoResumeAfterInterrupt", true),
                                    args.getBoolean("duckOnTransientDuck", true));
                            return Futures.immediateFuture(new SessionResult(SessionResult.RESULT_SUCCESS));
                        }
                        if (CMD_SET_USER_VOLUME.equals(customCommand.customAction)) {
                            setUserVolume(args.getFloat("volume", 1f));
                            return Futures.immediateFuture(new SessionResult(SessionResult.RESULT_SUCCESS));
                        }
                        if (CMD_TOGGLE_DESKTOP_LYRIC.equals(customCommand.customAction)) {
                            PlayerBridge.queuePendingAction("toggleDesktopLyric");
                            return Futures.immediateFuture(new SessionResult(SessionResult.RESULT_SUCCESS));
                        }
                        if (CMD_CYCLE_REPEAT.equals(customCommand.customAction)) {
                            PlayerBridge.queuePendingAction("cycleRepeat");
                            return Futures.immediateFuture(new SessionResult(SessionResult.RESULT_SUCCESS));
                        }
                        if (CMD_SET_NOTIFICATION_REPEAT_MODE.equals(customCommand.customAction)) {
                            notificationRepeatMode = args.getInt("mode", 1);
                            refreshNotificationButtons();
                            return Futures.immediateFuture(new SessionResult(SessionResult.RESULT_SUCCESS));
                        }
                        if (CMD_SET_LYRIC_BUTTON_ACTIVE.equals(customCommand.customAction)) {
                            lyricButtonActive = args.getBoolean("active", false);
                            refreshNotificationButtons();
                            return Futures.immediateFuture(new SessionResult(SessionResult.RESULT_SUCCESS));
                        }
                        return Futures.immediateFuture(new SessionResult(SessionResult.RESULT_ERROR_NOT_SUPPORTED));
                    }
                })
                .build();
    }

    // ================= 通知栏动作与自定义按钮（对齐原版 MetadataManager） =================

    private void ensureNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationManager manager = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
            if (manager != null && manager.getNotificationChannel(CHANNEL_ID) == null) {
                NotificationChannel channel = new NotificationChannel(
                        CHANNEL_ID,
                        getString(R.string.notification_channel_name),
                        NotificationManager.IMPORTANCE_DEFAULT);
                channel.setShowBadge(false);
                channel.setSound(null, null);
                manager.createNotificationChannel(channel);
            }
        }
    }

    private int repeatModeIconRes(int mode) {
        switch (mode) {
            case 0:
                return R.drawable.notify_mode_order;
            case 2:
                return R.drawable.notify_mode_single;
            case 3:
                return R.drawable.notify_mode_random;
            case 1:
            default:
                return R.drawable.notify_mode_loop;
        }
    }

    /** 原版 MetadataManager.updatePlayback 的按钮顺序：上一首、播放/暂停、下一首、词、播放模式。 */
    /** 原 fork MetadataManager.updatePlayback 的按钮顺序与文案逐项一致（文案在原版硬编码，不随语言切换）。 */
    private ImmutableList<CommandButton> buildNotificationButtons(boolean isPlaying) {
        ImmutableList.Builder<CommandButton> builder = ImmutableList.builder();
        builder.add(new CommandButton.Builder()
                .setPlayerCommand(Player.COMMAND_SEEK_TO_PREVIOUS)
                .setCustomIconResId(R.drawable.previous)
                .setDisplayName("Previous")
                .setSlots(CommandButton.SLOT_BACK)
                .build());
        builder.add(new CommandButton.Builder()
                .setPlayerCommand(Player.COMMAND_PLAY_PAUSE)
                .setCustomIconResId(isPlaying ? R.drawable.pause : R.drawable.play)
                .setDisplayName(isPlaying ? "Pause" : "Play")
                .setSlots(CommandButton.SLOT_CENTRAL)
                .build());
        builder.add(new CommandButton.Builder()
                .setPlayerCommand(Player.COMMAND_SEEK_TO_NEXT)
                .setCustomIconResId(R.drawable.next)
                .setDisplayName("Next")
                .setSlots(CommandButton.SLOT_FORWARD)
                .build());
        builder.add(new CommandButton.Builder()
                .setSessionCommand(new SessionCommand(CMD_TOGGLE_DESKTOP_LYRIC, Bundle.EMPTY))
                .setCustomIconResId(lyricButtonActive ? R.drawable.lyric : R.drawable.lyric_inactive)
                .setDisplayName("词")
                .setSlots(CommandButton.SLOT_BACK_SECONDARY)
                .build());
        builder.add(new CommandButton.Builder()
                .setSessionCommand(new SessionCommand(CMD_CYCLE_REPEAT, Bundle.EMPTY))
                .setCustomIconResId(repeatModeIconRes(notificationRepeatMode))
                .setDisplayName("播放模式")
                .setSlots(CommandButton.SLOT_FORWARD_SECONDARY)
                .build());
        return builder.build();
    }

    private void refreshNotificationButtons() {
        MediaSession current = session;
        if (current == null) return;
        boolean isPlaying = sessionPlayer != null && sessionPlayer.isPlaying();
        // setMediaButtonPreferences 触发 MediaNotificationManager 重建通知，provider 重新读取字段。
        current.setMediaButtonPreferences(buildNotificationButtons(isPlaying));
    }

    private final class LxNotificationProvider extends DefaultMediaNotificationProvider {
        LxNotificationProvider() {
            super(Media3PlaybackService.this, mediaSession -> 1, CHANNEL_ID, R.string.notification_channel_name);
            setSmallIcon(R.drawable.play);
        }

        @Override
        protected ImmutableList<CommandButton> getMediaButtons(
                MediaSession mediaSession,
                Player.Commands playerCommands,
                ImmutableList<CommandButton> customLayout,
                boolean isPlaying) {
            return buildNotificationButtons(isPlaying);
        }

        @Override
        protected int[] addNotificationActions(
                MediaSession mediaSession,
                ImmutableList<CommandButton> mediaButtons,
                NotificationCompat.Builder builder,
                MediaNotification.ActionFactory actionFactory) {
            int[] compact = super.addNotificationActions(
                    mediaSession, mediaButtons, builder, actionFactory);
            // B27 updateOptions 的 compactCapabilities 为 [Play, Pause, Stop, SkipToNext]，
            // fork updatePlayback 实际加入的按钮顺序为 Previous(0), Play/Pause(1), Next(2), 词(3), 播放模式(4)，
            // MediaStyle.setShowActionsInCompactView(1,2)，即紧凑布局只显示播放/暂停与下一首，不显示上一首。
            // Media3 默认按 slot 顺序给出 [Previous, Play/Pause, Next] 三个索引，这里裁成 [Play/Pause, Next]。
            if (compact.length >= 3) {
                return new int[] {compact[1], compact[2]};
            }
            return compact;
        }
    }

    private static void applyAudioOffload(Player target, boolean enabled) {
        TrackSelectionParameters.AudioOffloadPreferences prefs =
                new TrackSelectionParameters.AudioOffloadPreferences.Builder()
                        .setAudioOffloadMode(enabled
                                ? TrackSelectionParameters.AudioOffloadPreferences.AUDIO_OFFLOAD_MODE_ENABLED
                                : TrackSelectionParameters.AudioOffloadPreferences.AUDIO_OFFLOAD_MODE_DISABLED)
                        .build();
        target.setTrackSelectionParameters(target.getTrackSelectionParameters().buildUpon()
                .setAudioOffloadPreferences(prefs)
                .build());
    }

    public static int getAudioSessionId() {
        return audioSessionId;
    }

    @Override
    public MediaSession onGetSession(MediaSession.ControllerInfo controllerInfo) {
        return session;
    }

    @Override
    public void onTaskRemoved(Intent rootIntent) {
        // 原版 B27 utils.updateOptions 未启用 stopWithApp（fork 默认 stopWithApp=false）：
        // 从最近任务划掉 App 时不主动停止服务/播放，也不注销 noisy 接收器。
        // 不能调用 MediaSessionService 默认实现：它在未播放时会 pauseAllPlayersAndStopSelf()，与原版行为不符。
    }

    // ================= 原版 fork 唤醒锁 / 音频数据源 / 播放状态同步 =================

    @SuppressWarnings("deprecation")
    private void initPlaybackLocks() {
        try {
            PowerManager powerManager = (PowerManager) getSystemService(Context.POWER_SERVICE);
            if (powerManager != null) {
                wakeLock = powerManager.newWakeLock(
                        PowerManager.PARTIAL_WAKE_LOCK, "track-player-wake-lock");
                wakeLock.setReferenceCounted(false);
            }
        } catch (RuntimeException err) {
            wakeLock = null;
            Log.w(TAG, "create wake lock failed", err);
        }
        try {
            WifiManager wifiManager = (WifiManager) getApplicationContext()
                    .getSystemService(Context.WIFI_SERVICE);
            if (wifiManager != null) {
                wifiLock = wifiManager.createWifiLock(
                        WifiManager.WIFI_MODE_FULL, "track-player-wifi-lock");
                wifiLock.setReferenceCounted(false);
            }
        } catch (RuntimeException err) {
            wifiLock = null;
            Log.w(TAG, "create wifi lock failed", err);
        }
    }

    /** 原 fork Utils.isLocal：无 scheme/host、file/content/android_resource/res、localhost/回环地址视为本地。 */
    private static boolean isLocalUri(Uri uri) {
        if (uri == null) return false;
        String scheme = uri.getScheme();
        String host = uri.getHost();
        return scheme == null
                || scheme.equals("file")
                || scheme.equals("android.resource")
                || scheme.equals("content")
                || scheme.equals("res")
                || host == null
                || host.equals("localhost")
                || host.equals("127.0.0.1")
                || host.equals("[::1]");
    }

    private static final class LxMediaSourceFactory implements MediaSource.Factory {
        private final Context context;
        private final SimpleCache cache;
        private DrmSessionManagerProvider drmSessionManagerProvider;
        private LoadErrorHandlingPolicy loadErrorHandlingPolicy;

        LxMediaSourceFactory(Context context, SimpleCache cache) {
            this.context = context.getApplicationContext();
            this.cache = cache;
        }

        @Override
        public MediaSource.Factory setDrmSessionManagerProvider(DrmSessionManagerProvider provider) {
            this.drmSessionManagerProvider = provider;
            return this;
        }

        @Override
        public MediaSource.Factory setLoadErrorHandlingPolicy(LoadErrorHandlingPolicy policy) {
            this.loadErrorHandlingPolicy = policy;
            return this;
        }

        @Override
        public int[] getSupportedTypes() {
            return new int[] {C.CONTENT_TYPE_OTHER};
        }

        @Override
        public MediaSource createMediaSource(MediaItem mediaItem) {
            DataSource.Factory dataSourceFactory = buildDataSourceFactory(mediaItem);
            ProgressiveMediaSource.Factory factory = new ProgressiveMediaSource.Factory(
                    dataSourceFactory,
                    new DefaultExtractorsFactory().setConstantBitrateSeekingEnabled(true));
            if (drmSessionManagerProvider != null) {
                factory.setDrmSessionManagerProvider(drmSessionManagerProvider);
            }
            if (loadErrorHandlingPolicy != null) {
                factory.setLoadErrorHandlingPolicy(loadErrorHandlingPolicy);
            }
            return factory.createMediaSource(mediaItem);
        }

        private DataSource.Factory buildDataSourceFactory(MediaItem mediaItem) {
            Uri uri = mediaItem.localConfiguration == null ? null : mediaItem.localConfiguration.uri;
            if (uri == null || isLocalUri(uri)) {
                return new DefaultDataSource.Factory(context);
            }
            String userAgent = "";
            if (mediaItem.mediaMetadata != null && mediaItem.mediaMetadata.extras != null) {
                userAgent = mediaItem.mediaMetadata.extras.getString("lx.userAgent", "");
            }
            if (userAgent == null || userAgent.isEmpty()) {
                userAgent = Util.getUserAgent(context, "react-native-track-player");
            }
            DataSource.Factory httpFactory = new DefaultHttpDataSource.Factory()
                    .setUserAgent(userAgent)
                    .setConnectTimeoutMs(DefaultHttpDataSource.DEFAULT_CONNECT_TIMEOUT_MILLIS)
                    .setReadTimeoutMs(DefaultHttpDataSource.DEFAULT_READ_TIMEOUT_MILLIS)
                    .setAllowCrossProtocolRedirects(true);
            if (cache == null) return httpFactory;
            return new CacheDataSource.Factory()
                    .setCache(cache)
                    .setUpstreamDataSourceFactory(httpFactory)
                    .setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR);
        }
    }

    private static boolean isPlayingCompat(int state) {
        return state == AudioFocusPolicy.PS_PLAYING || state == AudioFocusPolicy.PS_BUFFERING;
    }

    private static boolean isPausedCompat(int state) {
        return state == AudioFocusPolicy.PS_PAUSED || state == AudioFocusPolicy.PS_CONNECTING;
    }

    private static boolean isStoppedCompat(int state) {
        return state == AudioFocusPolicy.PS_NONE || state == AudioFocusPolicy.PS_STOPPED;
    }

    /** 原 fork ExoPlayback.getState() 的播放状态映射（含 BUFFERING+未播放=CONNECTING）。 */
    private static int forkPlaybackState(Player target) {
        if (target == null) return AudioFocusPolicy.PS_NONE;
        switch (target.getPlaybackState()) {
            case Player.STATE_BUFFERING:
                return target.getPlayWhenReady()
                        ? AudioFocusPolicy.PS_BUFFERING
                        : AudioFocusPolicy.PS_CONNECTING;
            case Player.STATE_ENDED:
                return AudioFocusPolicy.PS_STOPPED;
            case Player.STATE_READY:
                return target.getPlayWhenReady() && target.isPlaying()
                        ? AudioFocusPolicy.PS_PLAYING
                        : AudioFocusPolicy.PS_PAUSED;
            case Player.STATE_IDLE:
            default:
                return AudioFocusPolicy.PS_NONE;
        }
    }

    private void handlePlaybackStateChange() {
        if (player == null) return;
        int state = forkPlaybackState(player);
        if (state == previousPlaybackState) return;
        if (isPlayingCompat(state) && !isPlayingCompat(previousPlaybackState)) {
            onPlaybackStarted();
        } else if (isPausedCompat(state) && !isPausedCompat(previousPlaybackState)) {
            releasePlaybackLocks();
        } else if (isStoppedCompat(state) && !isStoppedCompat(previousPlaybackState)) {
            onPlaybackStopped();
        }
        previousPlaybackState = state;
    }

    private void onPlaybackStarted() {
        if (player == null || player.getCurrentMediaItem() == null) return;
        if (handleAudioFocus && !requestAudioFocus()) {
            dispatch(AudioFocusPolicy.Event.FOCUS_DENIED);
        }
        ensureNoisyReceiver();
        if (wakeLock != null && !wakeLock.isHeld()) wakeLock.acquire();
        Uri uri = player.getCurrentMediaItem().localConfiguration == null
                ? null
                : player.getCurrentMediaItem().localConfiguration.uri;
        if (wifiLock != null && !wifiLock.isHeld()
                && (uri == null || !isLocalUri(uri))) {
            wifiLock.acquire();
        }
    }

    private void releasePlaybackLocks() {
        if (wakeLock != null && wakeLock.isHeld()) wakeLock.release();
        if (wifiLock != null && wifiLock.isHeld()) wifiLock.release();
    }

    private void onPlaybackStopped() {
        unregisterNoisyReceiver();
        releasePlaybackLocks();
        resetFocus();
        abandonAudioFocus();
    }

    // ================= 音频焦点策略执行器（对应原版 MusicManager 焦点部分） =================

    private boolean requestAudioFocus() {
        if (!handleAudioFocus) return true;
        if (hasAudioFocus) return true;
        if (audioManager == null) return false;
        int result = audioManager.requestAudioFocus(
                audioFocusListener,
                AudioManager.STREAM_MUSIC,
                AudioManager.AUDIOFOCUS_GAIN);
        hasAudioFocus = result == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
        return hasAudioFocus;
    }

    private void abandonAudioFocus() {
        if (hasAudioFocus) {
            if (audioManager != null) audioManager.abandonAudioFocus(audioFocusListener);
            hasAudioFocus = false;
        }
    }

    private void ensureNoisyReceiver() {
        if (receivingNoisyEvents) return;
        try {
            IntentFilter filter = new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                registerReceiver(noisyReceiver, filter, Context.RECEIVER_NOT_EXPORTED);
            } else {
                registerReceiver(noisyReceiver, filter);
            }
            receivingNoisyEvents = true;
        } catch (RuntimeException err) {
            Log.w(TAG, "register noisy receiver failed", err);
        }
    }

    private void unregisterNoisyReceiver() {
        if (!receivingNoisyEvents) return;
        try {
            unregisterReceiver(noisyReceiver);
        } catch (RuntimeException ignored) {
            // 已注销时忽略。
        }
        receivingNoisyEvents = false;
    }

    private boolean isInCall() {
        if (audioManager == null) return false;
        int mode = audioManager.getMode();
        return mode == AudioManager.MODE_IN_CALL
                || mode == AudioManager.MODE_IN_COMMUNICATION
                || mode == AudioManager.MODE_RINGTONE;
    }

    private static boolean isExternalAudioDeviceType(int type) {
        switch (type) {
            case AudioDeviceInfo.TYPE_BLUETOOTH_A2DP:
            case AudioDeviceInfo.TYPE_BLUETOOTH_SCO:
            case AudioDeviceInfo.TYPE_BLE_HEADSET:
            case AudioDeviceInfo.TYPE_BLE_SPEAKER:
            case AudioDeviceInfo.TYPE_WIRED_HEADSET:
            case AudioDeviceInfo.TYPE_WIRED_HEADPHONES:
            case AudioDeviceInfo.TYPE_USB_HEADSET:
            case AudioDeviceInfo.TYPE_USB_DEVICE:
            case AudioDeviceInfo.TYPE_USB_ACCESSORY:
                return true;
            default:
                return false;
        }
    }

    @SuppressWarnings("deprecation")
    private boolean hasExternalAudioDevice() {
        if (audioManager == null) return false;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            try {
                android.media.AudioAttributes attrs = new android.media.AudioAttributes.Builder()
                        .setUsage(android.media.AudioAttributes.USAGE_MEDIA)
                        .setContentType(android.media.AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build();
                List<AudioDeviceInfo> activeDevices = audioManager.getAudioDevicesForAttributes(attrs);
                if (activeDevices != null) {
                    for (AudioDeviceInfo d : activeDevices) {
                        if (isExternalAudioDeviceType(d.getType())) return true;
                    }
                    return false;
                }
            } catch (Exception ignored) {
                // 个别 ROM 未实现/抛异常时退回旧版保守判定。
            }
        }
        try {
            if (audioManager.isBluetoothA2dpOn()) return true;
            if (audioManager.isBluetoothScoOn()) return true;
            if (audioManager.isWiredHeadsetOn()) return true;
        } catch (Exception ignored) {
            // 继续走设备枚举兜底。
        }
        AudioDeviceInfo[] outs;
        try {
            outs = audioManager.getDevices(AudioManager.GET_DEVICES_OUTPUTS);
        } catch (Exception e) {
            return false;
        }
        if (outs == null) return false;
        for (AudioDeviceInfo d : outs) {
            if (isExternalAudioDeviceType(d.getType())) return true;
        }
        return false;
    }

    private int compatPlaybackState() {
        if (player == null) return AudioFocusPolicy.PS_NONE;
        switch (player.getPlaybackState()) {
            case Player.STATE_BUFFERING:
                return AudioFocusPolicy.PS_BUFFERING;
            case Player.STATE_READY:
                return player.getPlayWhenReady()
                        ? AudioFocusPolicy.PS_PLAYING
                        : AudioFocusPolicy.PS_PAUSED;
            case Player.STATE_ENDED:
                return AudioFocusPolicy.PS_STOPPED;
            case Player.STATE_IDLE:
            default:
                return AudioFocusPolicy.PS_NONE;
        }
    }

    private AudioFocusPolicy.Snapshot snapshot() {
        if (player == null) {
            return new AudioFocusPolicy.Snapshot(AudioFocusPolicy.PS_NONE, false, false, 1f);
        }
        return new AudioFocusPolicy.Snapshot(
                compatPlaybackState(),
                player.getPlayWhenReady(),
                player.isPlaying(),
                player.getVolume(),
                isInCall(),
                hasExternalAudioDevice());
    }

    private void dispatch(AudioFocusPolicy.Event event) {
        if (event == AudioFocusPolicy.Event.USER_PAUSE || event == AudioFocusPolicy.Event.USER_PLAY) {
            cancelPendingResume();
            cancelPendingRecheck();
        }
        if (!handleAudioFocus) return;
        if (event == AudioFocusPolicy.Event.GAIN) cancelPendingRecheck();
        focusPolicy.configure(autoResumeAfterInterrupt, duckOnTransientDuck);
        execute(focusPolicy.handle(event, snapshot()));
    }

    private void execute(List<AudioFocusPolicy.Action> actions) {
        for (AudioFocusPolicy.Action action : actions) {
            switch (action.type) {
                case AudioFocusPolicy.A_PAUSE:
                    if (player != null) player.pause();
                    break;
                case AudioFocusPolicy.A_PLAY:
                    if (player != null) player.play();
                    break;
                case AudioFocusPolicy.A_SET_VOLUME:
                    if (player != null) player.setVolume(action.volume);
                    break;
                case AudioFocusPolicy.A_REQUEST_FOCUS:
                    if (!requestAudioFocus()) {
                        Log.w(TAG, "audio focus request failed");
                    }
                    break;
                case AudioFocusPolicy.A_ABANDON_FOCUS:
                    abandonAudioFocus();
                    break;
                case AudioFocusPolicy.A_SCHEDULE_RESUME:
                    scheduleResume(action.delayMs);
                    break;
                case AudioFocusPolicy.A_SCHEDULE_RECHECK:
                    scheduleRecheck(action.delayMs);
                    break;
                case AudioFocusPolicy.A_NOTIFY_FOCUS_DENIED:
                    Log.w(TAG, "audio focus denied while playing, pause instead");
                    break;
                default:
                    break;
            }
        }
    }

    private void scheduleResume(long delayMs) {
        if (mainHandler == null) return;
        cancelPendingResume();
        final long token = pendingSlots.armResume();
        pendingResume = () -> {
            pendingResume = null;
            if (!pendingSlots.isResumeCurrent(token)) return;
            pendingSlots.disarmResume();
            if (player == null || !hasAudioFocus
                    || focusPolicy.getPhase() != AudioFocusPolicy.Phase.NORMAL) {
                return;
            }
            boolean pausedReady = player.getPlaybackState() == Player.STATE_READY
                    && !player.getPlayWhenReady();
            // 缓冲中打断经 pause() 后仍处于 BUFFERING，属于应续播场景。
            boolean buffering = player.getPlaybackState() == Player.STATE_BUFFERING;
            if (pausedReady || buffering) player.play();
        };
        mainHandler.postDelayed(pendingResume, delayMs);
    }

    private void cancelPendingResume() {
        pendingSlots.disarmResume();
        if (pendingResume == null) return;
        if (mainHandler != null) mainHandler.removeCallbacks(pendingResume);
        pendingResume = null;
    }

    private void scheduleRecheck(long delayMs) {
        if (mainHandler == null) return;
        cancelPendingRecheck();
        final long token = pendingSlots.armRecheck();
        pendingRecheck = () -> {
            pendingRecheck = null;
            if (!pendingSlots.isRecheckCurrent(token)) return;
            pendingSlots.disarmRecheck();
            if (player == null || !handleAudioFocus) return;
            AudioFocusPolicy.Phase phase = focusPolicy.getPhase();
            if (phase == AudioFocusPolicy.Phase.NORMAL || phase == AudioFocusPolicy.Phase.LOST) return;
            if (isInCall()) {
                // 通话中不放弃焦点栈：保持系统侧焦点持有，等挂断后的 GAIN 或通话结束后的复核。
                scheduleRecheck(delayMs);
                return;
            }
            abandonAudioFocus();
            if (requestAudioFocus()) {
                dispatch(AudioFocusPolicy.Event.FOCUS_RECHECK);
                return;
            }
            // 对方仍持有（长视频等）：降级为暂停并保留欠账，继续低频复核。
            dispatch(AudioFocusPolicy.Event.RECHECK_DENIED);
            scheduleRecheck(delayMs);
        };
        mainHandler.postDelayed(pendingRecheck, delayMs);
    }

    private void cancelPendingRecheck() {
        pendingSlots.disarmRecheck();
        if (pendingRecheck == null) return;
        if (mainHandler != null) mainHandler.removeCallbacks(pendingRecheck);
        pendingRecheck = null;
    }

    private void updateFocusOptions(boolean handle, boolean autoResume, boolean duck) {
        boolean previousHandle = this.handleAudioFocus;
        this.handleAudioFocus = handle;
        this.autoResumeAfterInterrupt = autoResume;
        this.duckOnTransientDuck = duck;
        focusPolicy.configure(autoResumeAfterInterrupt, duckOnTransientDuck);

        if (previousHandle && !handleAudioFocus) {
            resetFocus();
            abandonAudioFocus();
            return;
        }
        if (!previousHandle && handleAudioFocus) {
            focusPolicy.reset();
            if (player != null && player.isPlaying() && !requestAudioFocus()) {
                dispatch(AudioFocusPolicy.Event.FOCUS_DENIED);
            }
        }
        if (!autoResumeAfterInterrupt) {
            cancelPendingResume();
        }
        if (!duckOnTransientDuck && focusPolicy.isDucked()) {
            float restored = focusPolicy.restoreDuck();
            if (restored >= 0f && player != null) player.setVolume(restored);
            if (focusPolicy.getPhase() == AudioFocusPolicy.Phase.NORMAL) cancelPendingRecheck();
        }
    }

    private void resetFocus() {
        if (player != null && focusPolicy.isDucked()) {
            player.setVolume(focusPolicy.getVolumeBeforeDuck());
        }
        cancelPendingResume();
        cancelPendingRecheck();
        focusPolicy.reset();
    }

    private void applyProgrammaticVolume(float volume) {
        if (player == null) return;
        float base = Float.isNaN(volume) ? 1f : Math.max(0f, Math.min(1f, volume));
        if (handleAudioFocus && focusPolicy.isDucked()) {
            focusPolicy.updateBaseVolume(base);
            player.setVolume(base * AudioFocusPolicy.DUCK_RATIO);
        } else {
            player.setVolume(base);
        }
    }

    private void setUserVolume(float volume) {
        if (player == null) return;
        float clamped = Float.isNaN(volume) ? 1f : Math.max(0f, Math.min(1f, volume));
        dispatch(AudioFocusPolicy.Event.USER_VOLUME);
        player.setVolume(clamped);
    }

    @Override
    public void onDestroy() {
        cancelPendingResume();
        cancelPendingRecheck();
        resetFocus();
        abandonAudioFocus();
        unregisterNoisyReceiver();
        if (mainHandler != null) mainHandler.removeCallbacksAndMessages(null);
        if (session != null) {
            session.release();
            session = null;
        }
        if (player != null) {
            player.release();
            player = null;
        }
        if (cache != null) {
            sharedCache = null;
            cache.release();
            cache = null;
        }
        releasePlaybackLocks();
        wakeLock = null;
        wifiLock = null;
        previousPlaybackState = AudioFocusPolicy.PS_NONE;
        audioSessionId = 0;
        super.onDestroy();
    }
}