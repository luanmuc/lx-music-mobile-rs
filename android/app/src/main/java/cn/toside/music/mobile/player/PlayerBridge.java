package cn.toside.music.mobile.player;

import android.content.ComponentName;
import android.content.Context;
import android.media.audiofx.Equalizer;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;

import androidx.core.content.ContextCompat;
import androidx.media3.common.MediaItem;
import androidx.media3.common.MediaMetadata;
import androidx.media3.common.PlaybackParameters;
import androidx.media3.common.Player;
import androidx.media3.common.TrackSelectionParameters;
import androidx.media3.session.MediaController;
import androidx.media3.session.SessionCommand;
import androidx.media3.session.SessionToken;

import com.google.common.util.concurrent.ListenableFuture;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

import cn.toside.music.mobile.R;

/**
 * Rust 控制层调用 Media3 的 JNI 静态入口。所有对外方法线程安全：
 * 非主线程调用会投递到主线程；需要返回状态的 {@link #getState()} 从任意非主线程阻塞等待主线程结果。
 */
public final class PlayerBridge {
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static Context appContext;
    private static ListenableFuture<MediaController> controllerFuture;
    private static MediaController controller;
    private static final ArrayList<Runnable> pending = new ArrayList<>();
    private static final ArrayList<String> pendingActions = new ArrayList<>();
    private static float playbackRate = 1.0f;
    private static float playbackPitch = 1.0f;
    private static Equalizer equalizer;
    private static boolean equalizerEnabled = false;
    private static int[] equalizerBands = new int[] {0, 0, 0, 0, 0};
    private static long cacheSizeMb = 0L;
    private static boolean audioOffloadEnabled = false;
    private static boolean released = true;
    private static boolean reconnectScheduled = false;
    private static final long RECONNECT_DELAY_MS = 1000L;

    private static final MediaController.Listener CONTROLLER_LISTENER = new MediaController.Listener() {
        @Override
        public void onDisconnected(MediaController disconnected) {
            if (controller != disconnected) return;
            controller = null;
            controllerFuture = null;
            releaseEqualizerOnMain();
            if (released || appContext == null) return;
            // 对应原版 MusicModule.onServiceDisconnected 后下次调用重新 startService/bindService：
            // 服务被系统回收或重建后自动重连，期间 Rust 下发命令保留在 pending 队列，连接成功统一补发。
            scheduleReconnect();
        }
    };

    private PlayerBridge() {}

    public static void init(Context context, long cacheSizeMb) {
        PlayerBridge.cacheSizeMb = Math.max(0L, cacheSizeMb);
        final Context application = context.getApplicationContext();
        MAIN.post(() -> {
            released = false;
            appContext = application;
            if (controller != null || controllerFuture != null) return;
            connectController(application);
        });
    }

    private static void connectController(Context application) {
        if (released || application == null) return;
        SessionToken token = new SessionToken(
                application,
                new ComponentName(application, Media3PlaybackService.class));
        final ListenableFuture<MediaController> future = new MediaController.Builder(application, token)
                .setListener(CONTROLLER_LISTENER)
                .buildAsync();
        controllerFuture = future;
        future.addListener(() -> {
            if (controllerFuture != future) return;
            try {
                MediaController connected = future.get();
                if (released || appContext == null || controllerFuture != future) {
                    connected.release();
                    return;
                }
                controllerFuture = null;
                controller = connected;
                ensureEqualizerOnMain();
                ArrayList<Runnable> queued = new ArrayList<>(pending);
                pending.clear();
                for (Runnable command : queued) command.run();
            } catch (Exception ignored) {
                if (controllerFuture != future) return;
                controllerFuture = null;
                controller = null;
                if (!released && appContext != null) scheduleReconnect();
            }
        }, ContextCompat.getMainExecutor(application));
    }

    private static void scheduleReconnect() {
        if (reconnectScheduled || released || appContext == null) return;
        reconnectScheduled = true;
        final Context application = appContext;
        MAIN.postDelayed(() -> {
            reconnectScheduled = false;
            if (released || appContext == null || controller != null || controllerFuture != null) return;
            connectController(application);
        }, RECONNECT_DELAY_MS);
    }

    public static void release() {
        MAIN.post(() -> {
            released = true;
            appContext = null;
            reconnectScheduled = false;
            pending.clear();
            releaseEqualizerOnMain();
            if (controller != null) {
                controller.release();
                controller = null;
            }
            if (controllerFuture != null) {
                MediaController.releaseFuture(controllerFuture);
                controllerFuture = null;
            }
        });
    }

    private static void onMain(Runnable command) {
        MAIN.post(() -> {
            if (controller != null) {
                try {
                    command.run();
                } catch (RuntimeException ignored) {
                    // 原生薄层不得因单次播放原语异常拖垮 UI 线程；错误由 Rust 轮询状态发现。
                }
            } else {
                pending.add(command);
            }
        });
    }

    public static boolean isConnected() {
        return controller != null;
    }

    public static long getCacheSizeMb() {
        return cacheSizeMb;
    }

    public static boolean getAudioOffloadEnabled() {
        return audioOffloadEnabled;
    }

    private static MediaItem buildMediaItem(JSONObject track) {
        String url = track.optString("url", "");
        if (url.isEmpty()) return null;
        String artist = track.optString("artist", "");
        String subSource = track.optString("subSource", "");
        String quality = track.optString("quality", "");
        String displayArtist = artist;
        if (!artist.isEmpty()) {
            StringBuilder sb = new StringBuilder(artist);
            if (!subSource.isEmpty()) sb.append(" · ").append(subSource);
            if (!quality.isEmpty()) sb.append(" · ").append(quality);
            displayArtist = sb.toString();
        }
        MediaMetadata.Builder metadata = new MediaMetadata.Builder()
                .setTitle(track.optString("title", ""))
                .setArtist(displayArtist)
                .setAlbumTitle(track.optString("album", ""))
                .setDurationMs(track.optLong("duration", 0L));
        String lyric = track.optString("lyric", "");
        String musicId = track.optString("musicId", "");
        String userAgent = track.optString("userAgent", "");
        Bundle extras = new Bundle();
        boolean hasExtras = false;
        if (!lyric.isEmpty()) {
            extras.putString("android.media.metadata.LYRICS", lyric);
            hasExtras = true;
        }
        if (!musicId.isEmpty()) {
            extras.putString("lx.musicId", musicId);
            hasExtras = true;
        }
        if (!userAgent.isEmpty()) {
            extras.putString("lx.userAgent", userAgent);
            hasExtras = true;
        }
        if (hasExtras) metadata.setExtras(extras);
        String artwork = track.optString("artwork", "");
        if (artwork.isEmpty() && appContext != null) {
            // 原版 MetadataManager：无封面/关闭通知栏图片时显示 default_artwork 占位图。
            artwork = "android.resource://" + appContext.getPackageName()
                    + "/" + R.drawable.default_artwork;
        }
        if (!artwork.isEmpty()) metadata.setArtworkUri(Uri.parse(artwork));
        return new MediaItem.Builder()
                .setMediaId(track.optString("id", ""))
                .setUri(url)
                .setMediaMetadata(metadata.build())
                .build();
    }

    private static ArrayList<MediaItem> parseMediaItems(String queueJson) throws Exception {
        JSONArray array = new JSONArray(queueJson);
        ArrayList<MediaItem> items = new ArrayList<>();
        for (int i = 0; i < array.length(); i++) {
            MediaItem item = buildMediaItem(array.getJSONObject(i));
            if (item != null) items.add(item);
        }
        return items;
    }

    public static void setQueue(String queueJson, int startIndex, long positionMs, boolean playWhenReady) {
        onMain(() -> {
            try {
                ArrayList<MediaItem> items = parseMediaItems(queueJson);
                if (items.isEmpty()) return;
                int index = Math.max(0, Math.min(startIndex, items.size() - 1));
                controller.setMediaItems(items, index, Math.max(0L, positionMs));
                controller.prepare();
                controller.setPlayWhenReady(playWhenReady);
            } catch (Exception ignored) {
                // 非法队列 JSON 由 Rust 侧队列构造测试保证，不在 Java 侧再建第二套策略。
            }
        });
    }

    /** 对应原版 TrackPlayer.add(tracks)：追加轨道到原生队列，由 Rust 侧随后整体拉取镜像并清理旧轨。 */
    public static void addTracks(String queueJson) {
        onMain(() -> {
            try {
                ArrayList<MediaItem> items = parseMediaItems(queueJson);
                if (!items.isEmpty()) controller.addMediaItems(items);
            } catch (Exception ignored) {
            }
        });
    }

    /** 对应原版 TrackPlayer.remove(indices)：移除 [startIndex, startIndex + count) 的旧占位/当前两轨。 */
    public static void removeTracks(int startIndex, int count) {
        onMain(() -> {
            int total = controller.getMediaItemCount();
            int from = Math.max(0, startIndex);
            int to = Math.min(total, from + Math.max(0, count));
            if (from < to) controller.removeMediaItems(from, to);
        });
    }

    public static void play() {
        onMain(() -> {
            if (controller.getPlaybackState() == Player.STATE_ENDED) {
                controller.seekTo(0, 0L);
                controller.prepare();
            }
            controller.play();
        });
    }

    public static void pause() {
        onMain(() -> controller.pause());
    }

    public static void stop() {
        onMain(() -> {
            controller.stop();
            controller.seekTo(0, 0L);
        });
    }

    public static void seekTo(long positionMs) {
        onMain(() -> controller.seekTo(Math.max(0L, positionMs)));
    }

    public static void skipToIndex(int index) {
        onMain(() -> {
            if (index >= 0 && index < controller.getMediaItemCount()) controller.seekTo(index, 0L);
        });
    }

    public static void skipToNext() {
        onMain(() -> {
            if (controller.hasNextMediaItem()) controller.seekToNextMediaItem();
        });
    }

    public static void skipToPrevious() {
        onMain(() -> {
            if (controller.hasPreviousMediaItem()) controller.seekToPreviousMediaItem();
        });
    }

    public static void setRepeatMode(int repeatMode) {
        onMain(() -> controller.setRepeatMode(repeatMode));
    }

    public static void setShuffleMode(boolean enabled) {
        onMain(() -> controller.setShuffleModeEnabled(enabled));
    }

    private static TrackSelectionParameters withOffload(TrackSelectionParameters current, boolean enabled) {
        TrackSelectionParameters.AudioOffloadPreferences prefs =
                new TrackSelectionParameters.AudioOffloadPreferences.Builder()
                        .setAudioOffloadMode(enabled
                                ? TrackSelectionParameters.AudioOffloadPreferences.AUDIO_OFFLOAD_MODE_ENABLED
                                : TrackSelectionParameters.AudioOffloadPreferences.AUDIO_OFFLOAD_MODE_DISABLED)
                        .build();
        TrackSelectionParameters.Builder builder = current == null
                ? new TrackSelectionParameters.Builder(appContext)
                : current.buildUpon();
        return builder.setAudioOffloadPreferences(prefs).build();
    }

    public static void setAudioOffload(boolean enabled) {
        audioOffloadEnabled = enabled;
        onMain(() -> controller.setTrackSelectionParameters(
                withOffload(controller.getTrackSelectionParameters(), enabled)));
    }

    public static void updateFocusOptions(boolean handleAudioFocus, boolean autoResumeAfterInterrupt, boolean duckOnTransientDuck) {
        final boolean handle = handleAudioFocus;
        final boolean autoResume = autoResumeAfterInterrupt;
        final boolean duck = duckOnTransientDuck;
        onMain(() -> {
            Bundle args = new Bundle();
            args.putBoolean("handleAudioFocus", handle);
            args.putBoolean("autoResumeAfterInterrupt", autoResume);
            args.putBoolean("duckOnTransientDuck", duck);
            controller.sendCustomCommand(
                    new SessionCommand("lx.updateFocusOptions", Bundle.EMPTY), args);
        });
    }

    public static void setUserVolume(float volume) {
        final float clamped = Float.isNaN(volume) ? 1.0f : Math.max(0.0f, Math.min(1.0f, volume));
        onMain(() -> {
            Bundle args = new Bundle();
            args.putFloat("volume", clamped);
            controller.sendCustomCommand(
                    new SessionCommand("lx.setUserVolume", Bundle.EMPTY), args);
        });
    }

    public static void setNotificationRepeatMode(int mode) {
        final int repeatMode = mode;
        onMain(() -> {
            Bundle args = new Bundle();
            args.putInt("mode", repeatMode);
            controller.sendCustomCommand(
                    new SessionCommand("lx.setNotificationRepeatMode", Bundle.EMPTY), args);
        });
    }

    public static void setLyricButtonActive(boolean active) {
        final boolean lyricActive = active;
        onMain(() -> {
            Bundle args = new Bundle();
            args.putBoolean("active", lyricActive);
            controller.sendCustomCommand(
                    new SessionCommand("lx.setLyricButtonActive", Bundle.EMPTY), args);
        });
    }

    /** 通知栏自定义按钮（词/播放模式）点击后由服务入队，等待 Rust 主循环轮询消费。 */
    public static synchronized void queuePendingAction(String action) {
        if (action != null && !action.isEmpty()) pendingActions.add(action);
    }

    public static synchronized String consumePendingActions() {
        if (pendingActions.isEmpty()) return "[]";
        JSONArray array = new JSONArray(pendingActions);
        pendingActions.clear();
        return array.toString();
    }

    private static void updateCurrentMediaItemMetadata(java.util.function.Consumer<MediaMetadata.Builder> mutator) {
        onMain(() -> {
            MediaController c = controller;
            if (c == null) return;
            MediaItem current = c.getCurrentMediaItem();
            if (current == null) return;
            MediaMetadata existing = current.mediaMetadata;
            MediaMetadata.Builder builder = existing == null
                    ? new MediaMetadata.Builder()
                    : existing.buildUpon();
            mutator.accept(builder);
            int index = c.getCurrentMediaItemIndex();
            long position = c.getCurrentPosition();
            boolean wasPlaying = c.isPlaying();
            c.replaceMediaItem(index, current.buildUpon().setMediaMetadata(builder.build()).build());
            // 保持播放进度：仅在替换导致位置回退时恢复（同一 URI/mediaId 通常原位保留）。
            if (position > 0 && c.getCurrentPosition() + 500 < position) c.seekTo(position);
            if (wasPlaying && !c.getPlayWhenReady()) c.play();
        });
    }

    public static void updateNowPlayingTitles(String title, String artist, String album) {
        updateCurrentMediaItemMetadata(builder -> {
            if (title != null) builder.setTitle(title);
            if (artist != null) builder.setArtist(artist);
            if (album != null) builder.setAlbumTitle(album);
        });
    }

    public static void updateNowPlayingLyric(String lyric) {
        updateCurrentMediaItemMetadata(builder -> {
            Bundle existingExtras = builder.build().extras;
            Bundle extras = existingExtras == null ? new Bundle() : new Bundle(existingExtras);
            extras.putString("android.media.metadata.LYRICS", lyric == null ? "" : lyric);
            builder.setExtras(extras);
        });
    }

    public static void setVolume(float volume) {
        final float clamped = Math.max(0.0f, Math.min(1.0f, volume));
        onMain(() -> controller.setVolume(clamped));
    }

    public static void setPlaybackRate(float rate) {
        final float clamped = Math.max(0.25f, Math.min(4.0f, rate));
        playbackRate = clamped;
        onMain(() -> controller.setPlaybackParameters(new PlaybackParameters(playbackRate, playbackPitch)));
    }

    public static void setPitch(float pitch) {
        final float clamped = Math.max(0.25f, Math.min(4.0f, pitch));
        playbackPitch = clamped;
        onMain(() -> controller.setPlaybackParameters(new PlaybackParameters(playbackRate, playbackPitch)));
    }

    public static void setAudioSessionId(int sessionId) {
        // Media3 ExoPlayer 的 AudioTrack 会话由 Media3PlaybackService 统一提供，保留空实现兼容旧桥面。
    }

    private static void ensureEqualizerOnMain() {
        if (equalizer != null) return;
        int sessionId = Media3PlaybackService.getAudioSessionId();
        if (sessionId <= 0) return;
        try {
            equalizer = new Equalizer(0, sessionId);
            applyEqualizerStateOnMain();
        } catch (Exception ignored) {
            equalizer = null;
        }
    }

    private static void releaseEqualizerOnMain() {
        if (equalizer == null) return;
        try {
            equalizer.release();
        } catch (Exception ignored) {
        }
        equalizer = null;
    }

    private static void applyEqualizerStateOnMain() {
        if (equalizer == null) return;
        try {
            equalizer.setEnabled(equalizerEnabled);
            short bands = equalizer.getNumberOfBands();
            short[] range = equalizer.getBandLevelRange();
            for (short i = 0; i < bands && i < equalizerBands.length; i++) {
                int level = equalizerBands[i] * 100;
                if (level < range[0]) level = range[0];
                if (level > range[1]) level = range[1];
                equalizer.setBandLevel(i, (short) level);
            }
        } catch (Exception ignored) {
        }
    }

    public static void setEqualizerEnabled(boolean enabled) {
        equalizerEnabled = enabled;
        onMain(() -> {
            ensureEqualizerOnMain();
            applyEqualizerStateOnMain();
        });
    }

    public static void setEqualizerBands(String levelsCsv) {
        if (levelsCsv == null) return;
        String[] parts = levelsCsv.split(",");
        int[] parsed = new int[5];
        for (int i = 0; i < parsed.length; i++) {
            try {
                parsed[i] = i < parts.length ? Integer.parseInt(parts[i].trim()) : 0;
            } catch (Exception ignored) {
                parsed[i] = 0;
            }
        }
        equalizerBands = parsed;
        onMain(() -> {
            ensureEqualizerOnMain();
            applyEqualizerStateOnMain();
        });
    }

    private static String snapshotQueue() {
        MediaController c = controller;
        if (c == null) return "[]";
        try {
            JSONArray array = new JSONArray();
            for (int i = 0; i < c.getMediaItemCount(); i++) {
                MediaItem item = c.getMediaItemAt(i);
                JSONObject obj = new JSONObject();
                obj.put("id", item.mediaId == null ? "" : item.mediaId);
                MediaMetadata metadata = item.mediaMetadata;
                obj.put("title", metadata == null || metadata.title == null ? "" : metadata.title.toString());
                obj.put("artist", metadata == null || metadata.artist == null ? "" : metadata.artist.toString());
                obj.put("album", metadata == null || metadata.albumTitle == null ? "" : metadata.albumTitle.toString());
                obj.put("url", item.localConfiguration == null || item.localConfiguration.uri == null
                        ? "" : item.localConfiguration.uri.toString());
                obj.put("duration", metadata == null || metadata.durationMs == null
                        ? 0 : metadata.durationMs);
                Bundle extras = metadata == null ? null : metadata.extras;
                obj.put("musicId", extras == null ? "" : extras.getString("lx.musicId", ""));
                obj.put("userAgent", extras == null ? "" : extras.getString("lx.userAgent", ""));
                array.put(obj);
            }
            return array.toString();
        } catch (Exception err) {
            return "[]";
        }
    }

    /** 对应原版 TrackPlayer.getQueue()：阻塞等待主线程快照原生队列，供 Rust 侧同步镜像。 */
    public static String getQueue() {
        if (Looper.myLooper() == Looper.getMainLooper()) return snapshotQueue();
        final String[] holder = new String[1];
        final CountDownLatch latch = new CountDownLatch(1);
        MAIN.post(() -> {
            holder[0] = snapshotQueue();
            latch.countDown();
        });
        try {
            if (!latch.await(800, TimeUnit.MILLISECONDS)) return "[]";
            return holder[0];
        } catch (InterruptedException err) {
            Thread.currentThread().interrupt();
            return "[]";
        }
    }

    /** 对应原版 TrackPlayer.isCached(url)：查询 files/TrackPlayer 缓存里是否已有该 URL 的 span。 */
    public static boolean isCached(String url) {
        return Media3PlaybackService.isCached(url);
    }

    private static String snapshot() {
        MediaController c = controller;
        if (c == null) {
            return "{\"connected\":false,\"isPlaying\":false,\"playWhenReady\":false,"
                    + "\"playbackState\":1,\"position\":0,\"duration\":0,\"bufferedPosition\":0,"
                    + "\"currentIndex\":0,\"mediaItemCount\":0,\"repeatMode\":0,"
                    + "\"shuffleModeEnabled\":false}";
        }
        try {
            JSONObject json = new JSONObject();
            json.put("connected", true);
            json.put("isPlaying", c.isPlaying());
            json.put("playWhenReady", c.getPlayWhenReady());
            json.put("playbackState", c.getPlaybackState());
            json.put("position", c.getCurrentPosition());
            json.put("duration", c.getDuration());
            json.put("bufferedPosition", c.getBufferedPosition());
            json.put("currentIndex", c.getCurrentMediaItemIndex());
            json.put("mediaItemCount", c.getMediaItemCount());
            json.put("repeatMode", c.getRepeatMode());
            json.put("shuffleModeEnabled", c.getShuffleModeEnabled());
            MediaItem current = c.getCurrentMediaItem();
            json.put("currentMediaId", current == null || current.mediaId == null ? "" : current.mediaId);
            if (current != null && current.mediaMetadata != null) {
                json.put("title", current.mediaMetadata.title == null ? "" : current.mediaMetadata.title.toString());
                json.put("artist", current.mediaMetadata.artist == null ? "" : current.mediaMetadata.artist.toString());
            } else {
                json.put("title", "");
                json.put("artist", "");
            }
            return json.toString();
        } catch (Exception err) {
            return "{\"connected\":false,\"isPlaying\":false,\"playWhenReady\":false,"
                    + "\"playbackState\":1,\"position\":0,\"duration\":0,\"bufferedPosition\":0,"
                    + "\"currentIndex\":0,\"mediaItemCount\":0,\"repeatMode\":0,"
                    + "\"shuffleModeEnabled\":false}";
        }
    }

    public static String getState() {
        if (Looper.myLooper() == Looper.getMainLooper()) return snapshot();
        final String[] holder = new String[1];
        final CountDownLatch latch = new CountDownLatch(1);
        MAIN.post(() -> {
            holder[0] = snapshot();
            latch.countDown();
        });
        try {
            if (!latch.await(800, TimeUnit.MILLISECONDS)) {
                return "{\"connected\":false,\"isPlaying\":false,\"playWhenReady\":false,"
                        + "\"playbackState\":1,\"position\":0,\"duration\":0,\"bufferedPosition\":0,"
                        + "\"currentIndex\":0,\"mediaItemCount\":0,\"repeatMode\":0,"
                        + "\"shuffleModeEnabled\":false}";
            }
            return holder[0];
        } catch (InterruptedException err) {
            Thread.currentThread().interrupt();
            return "{\"connected\":false,\"isPlaying\":false,\"playWhenReady\":false,"
                    + "\"playbackState\":1,\"position\":0,\"duration\":0,\"bufferedPosition\":0,"
                    + "\"currentIndex\":0,\"mediaItemCount\":0,\"repeatMode\":0,"
                    + "\"shuffleModeEnabled\":false}";
        }
    }
}