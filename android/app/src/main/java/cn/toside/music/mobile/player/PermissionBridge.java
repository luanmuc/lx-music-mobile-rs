package cn.toside.music.mobile.player;

import android.Manifest;
import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.content.res.Configuration;
import android.util.DisplayMetrics;
import android.webkit.MimeTypeMap;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.provider.Settings;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.view.View;
import android.view.ViewTreeObserver;
import android.view.WindowManager;
import android.graphics.Rect;

import java.io.File;
import android.provider.OpenableColumns;
import android.database.Cursor;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.security.MessageDigest;
import java.util.LinkedHashSet;
import java.util.List;

import androidx.core.app.ActivityCompat;
import androidx.core.content.ContextCompat;
import androidx.core.app.NotificationManagerCompat;
import androidx.core.content.FileProvider;

/** 运行时权限薄层：启动请求通知权限；桌面歌词等按需跳转悬浮窗/应用详情授权页。 */
public final class PermissionBridge {
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static volatile Activity activity;
    private static volatile int qrState = 0; // 0 空闲 1 扫描中 2 成功 3 取消 4 失败 5 相机权限被拒
    private static volatile String qrContent = "";
    // 系统文件选择器（SAF）与旧版存储权限请求结果
    private static volatile int pickState = 0; // 0 空闲 1 等待 2 成功 3 取消 4 失败
    private static volatile String pickPath = "";
    private static volatile String pickError = "";
    private static volatile int legacyStorageState = 0; // 0 空闲 1 等待 2 允许 3 拒绝 4 永久拒绝
    private static volatile boolean resumeEvent = false;
    // 播放详情屏幕常亮（对应原版 screenkeepAwake / screenUnkeepAwake）：仅前台且详情要求时生效。
    private static volatile boolean foreground = false;
    private static volatile boolean keepScreenOnRequested = false;
    // 对应 B27 useKeyboard / common.autoHidePlayBar：输入法可见时隐藏迷你播放栏。
    private static volatile boolean keyboardVisible = false;
    // 对应原版 Linking getInitialURL/url 事件：MainActivity 收集 ACTION_VIEW 链接供 Rust 主循环消费。
    private static volatile String pendingDeeplink = null;
    private static volatile boolean backPressed = false;

    private PermissionBridge() {}

    public static void init(Activity host) {
        activity = host;
        // 原生线程只保存引用；窗口/View 访问必须投递回 Android 主线程，避免跨线程操作 ViewRootImpl。
        MAIN.post(() -> {
            final Activity current = activity;
            if (current == null) return;
            try {
                final View decor = current.getWindow().getDecorView();
                final int threshold = (int) (current.getResources().getDisplayMetrics().heightPixels * 0.15f);
                decor.getViewTreeObserver().addOnGlobalLayoutListener(new ViewTreeObserver.OnGlobalLayoutListener() {
                    @Override
                    public void onGlobalLayout() {
                        try {
                            Rect visible = new Rect();
                            decor.getWindowVisibleDisplayFrame(visible);
                            int rootHeight = decor.getRootView().getHeight();
                            int hidden = rootHeight - visible.bottom;
                            keyboardVisible = hidden > Math.max(threshold, 120);
                        } catch (Throwable ignored) {
                        }
                    }
                });
            } catch (Throwable ignored) {
            }
        });
    }

    /** 收集 ACTION_VIEW 的 lxmusic:// 深链；由 MainActivity onResume/onNewIntent 调用。 */
    public static void handleViewIntent(Intent intent) {
        if (intent == null) return;
        if (!Intent.ACTION_VIEW.equals(intent.getAction())) return;
        android.net.Uri data = intent.getData();
        if (data == null) return;
        String link = data.toString();
        if (link != null && (link.startsWith("lxmusic://") || link.startsWith("file://") || link.startsWith("content://"))) {
            pendingDeeplink = link;
            intent.setData(null);
        }
    }

    /** 把 file:// 或 content:// 转成可读本地路径；content:// 会复制到应用缓存目录。 */
    public static String resolveContentUri(String link) {
        if (link == null) return null;
        try {
            android.net.Uri uri = android.net.Uri.parse(link);
            if ("file".equals(uri.getScheme())) {
                String path = uri.getPath();
                return path != null && new File(path).exists() ? path : null;
            }
            if (!"content".equals(uri.getScheme()) || activity == null) return null;
            String name = null;
            String mime = activity.getContentResolver().getType(uri);
            try (Cursor cursor = activity.getContentResolver().query(uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
                if (cursor != null && cursor.moveToFirst()) {
                    int idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                    if (idx >= 0) name = cursor.getString(idx);
                }
            }
            if (name == null || name.isEmpty()) name = uri.getLastPathSegment();
            if (name == null || name.isEmpty()) name = "file";
            name = name.replace('/', '_').replace('\\', '_');
            if (!name.contains(".") && mime != null) {
                String ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(mime);
                if (ext != null && !ext.isEmpty()) name = name + "." + ext;
            }
            File dir = new File(activity.getCacheDir(), "deeplink");
            if (!dir.exists()) dir.mkdirs();
            File out = new File(dir, System.currentTimeMillis() + "_" + name);
            try (InputStream in = activity.getContentResolver().openInputStream(uri);
                 FileOutputStream os = new FileOutputStream(out)) {
                if (in == null) return null;
                byte[] buf = new byte[8192];
                int n;
                while ((n = in.read(buf)) > 0) os.write(buf, 0, n);
            }
            return out.getAbsolutePath();
        } catch (Exception ignored) {
            return null;
        }
    }

    public static String consumePendingDeeplink() {
        String link = pendingDeeplink;
        pendingDeeplink = null;
        return link;
    }

    public static void setBackPressed() {
        backPressed = true;
    }

    public static boolean consumeBackPressed() {
        boolean value = backPressed;
        backPressed = false;
        return value;
    }

    /** 输入法是否可见（由窗口可见区域与根视图高度差判定）。 */
    public static boolean isKeyboardVisible() {
        return keyboardVisible;
    }

    /** MainActivity.onResume 调用：供 Rust 识别从系统设置页返回事件。 */
    public static void onActivityResume() {
        resumeEvent = true;
        foreground = true;
        applyKeepScreenOn();
    }

    /** MainActivity.onPause 调用：退后台时释放屏幕常亮。 */
    public static void onActivityPause() {
        foreground = false;
        applyKeepScreenOn();
    }

    public static void setKeepScreenOn(boolean on) {
        keepScreenOnRequested = on;
        applyKeepScreenOn();
    }

    private static void applyKeepScreenOn() {
        final Activity host = activity;
        if (host == null) return;
        final boolean on = foreground && keepScreenOnRequested;
        MAIN.post(() -> {
            try {
                if (on) {
                    host.getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                } else {
                    host.getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                }
            } catch (Exception ignored) {
            }
        });
    }

    public static boolean consumeActivityResumed() {
        boolean v = resumeEvent;
        resumeEvent = false;
        return v;
    }

    /** Android 8+ 是否允许安装未知来源应用（低版本恒 true）。 */
    public static boolean canRequestPackageInstalls() {
        if (activity == null) return true;
        if (Build.VERSION.SDK_INT < 26) return true;
        try {
            return activity.getPackageManager().canRequestPackageInstalls();
        } catch (Exception ignored) {
            return true;
        }
    }

    public static void openUnknownAppSourcesSettings() {
        MAIN.post(() -> {
            if (activity == null) return;
            try {
                Intent intent = new Intent(
                        Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.parse("package:" + activity.getPackageName()));
                activity.startActivity(intent);
            } catch (Exception ignored) {
            }
        });
    }

    /** 系统公共下载目录（在线更新 APK 首选保存位置）。 */
    public static String getPublicDownloadDir() {
        try {
            File dir = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS);
            return dir == null ? "" : dir.getAbsolutePath();
        } catch (Exception ignored) {
            return "";
        }
    }

    /** 对应原版 CacheModule.getAppCacheSize：内部 cacheDir + 外部 cacheDir 的真实字节数。 */
    public static long getAppCacheSize() {
        if (activity == null) return 0;
        try {
            long size = dirSize(activity.getCacheDir());
            File external = activity.getExternalCacheDir();
            if (external != null) size += dirSize(external);
            return size;
        } catch (Exception ignored) {
            return 0;
        }
    }

    /** 对应原版 CacheModule.clearAppCache：只清理缓存目录内容，不碰 filesDir 业务数据。 */
    public static void clearAppCache() {
        if (activity == null) return;
        try {
            clearDirChildren(activity.getCacheDir());
            File external = activity.getExternalCacheDir();
            if (external != null) clearDirChildren(external);
        } catch (Exception ignored) {
        }
    }

    private static long dirSize(File dir) {
        if (dir == null || !dir.exists()) return 0;
        if (dir.isFile()) return dir.length();
        long total = 0;
        File[] files = dir.listFiles();
        if (files != null) {
            for (File f : files) total += dirSize(f);
        }
        return total;
    }

    private static void clearDirChildren(File dir) {
        if (dir == null || !dir.exists()) return;
        File[] files = dir.listFiles();
        if (files == null) return;
        for (File f : files) deleteRecursive(f);
    }

    private static void deleteRecursive(File file) {
        if (file == null) return;
        if (file.isDirectory()) {
            File[] files = file.listFiles();
            if (files != null) {
                for (File f : files) deleteRecursive(f);
            }
        }
        try {
            file.delete();
        } catch (Exception ignored) {
        }
    }

    /** Build.SUPPORTED_ABIS 以逗号拼接，供在线更新选择 APK 架构。 */
    public static String getSupportedAbis() {
        try {
            StringBuilder sb = new StringBuilder();
            for (String abi : Build.SUPPORTED_ABIS) {
                if (sb.length() > 0) sb.append(',');
                sb.append(abi);
            }
            return sb.toString();
        } catch (Exception ignored) {
            return "";
        }
    }

    /** 对应原版 UtilsModule.installApk：FileProvider + 系统安装器；安装完成后由 ApkInstallReceiver 删除 APK。 */
    public static boolean installApk(String filePath) {
        if (activity == null || filePath == null || filePath.isEmpty()) return false;
        File file = new File(filePath);
        if (!file.exists()) return false;
        try {
            activity.getSharedPreferences("apk_install", Context.MODE_PRIVATE)
                    .edit().putString("installApkPath", filePath).apply();
        } catch (Exception ignored) {
        }
        MAIN.post(() -> {
            try {
                if (Build.VERSION.SDK_INT >= 24) {
                    Uri uri = fileUri(file);
                    if (uri == null) return;
                    Intent intent = new Intent(Intent.ACTION_INSTALL_PACKAGE);
                    intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
                    intent.setData(uri);
                    intent.putExtra(Intent.EXTRA_INSTALLER_PACKAGE_NAME, activity.getPackageName());
                    activity.startActivity(intent);
                } else {
                    Intent intent = new Intent(Intent.ACTION_VIEW);
                    intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                    intent.setDataAndType(Uri.fromFile(file), "application/vnd.android.package-archive");
                    activity.startActivity(intent);
                }
            } catch (Exception ignored) {
            }
        });
        return true;
    }

    /** 对应原版 useColorScheme/Appearance 的夜间模式判断，供主题自动亮暗切换使用。 */
    public static boolean isNightMode() {
        if (activity == null) return false;
        int mode = activity.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        return mode == Configuration.UI_MODE_NIGHT_YES;
    }

    /** 打开外部链接（关于页 GitHub 链接/协议等）。 */
    public static void openUrl(String url) {
        MAIN.post(() -> {
            if (activity == null || url == null || url.isEmpty()) return;
            try {
                Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                activity.startActivity(intent);
            } catch (Exception ignored) {
            }
        });
    }

    public static boolean hasOverlayPermission() {
        return activity != null && Settings.canDrawOverlays(activity);
    }

    /** 对应原版 NotificationPermissionUtil.isNotificationsEnabled：总开关 + 所有通道均非 IMPORTANCE_NONE。 */
    public static boolean isNotificationsEnabled() {
        if (activity == null) return false;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationManager manager =
                    (NotificationManager) activity.getSystemService(Context.NOTIFICATION_SERVICE);
            if (manager == null) return false;
            if (!manager.areNotificationsEnabled()) return false;
            try {
                List<NotificationChannel> channels = manager.getNotificationChannels();
                if (channels != null) {
                    for (NotificationChannel channel : channels) {
                        if (channel.getImportance() == NotificationManager.IMPORTANCE_NONE) {
                            return false;
                        }
                    }
                }
            } catch (Exception ignored) {
            }
            return true;
        }
        return NotificationManagerCompat.from(activity).areNotificationsEnabled();
    }

    /** 对应原版 NotificationPermissionUtil.openNotificationPermissionActivity（Android 8+ 应用通知设置页）。 */
    public static boolean openNotificationPermissionActivity() {
        if (activity == null) return false;
        try {
            String packageName = activity.getPackageName();
            Intent intent = new Intent();
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                intent.setAction(Settings.ACTION_APP_NOTIFICATION_SETTINGS);
                intent.putExtra("android.provider.extra.APP_PACKAGE", packageName);
            } else {
                intent.setAction("android.settings.APP_NOTIFICATION_SETTINGS");
                intent.putExtra("app_package", packageName);
                intent.putExtra("app_uid", activity.getApplicationInfo().uid);
            }
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            List<ResolveInfo> infos = activity.getPackageManager()
                    .queryIntentActivities(intent, PackageManager.MATCH_DEFAULT_ONLY);
            if (infos.isEmpty()) return false;
            activity.startActivity(intent);
            return true;
        } catch (Exception ignored) {
            return false;
        }
    }

    /** 对应原版 BatteryOptimizationUtil.isIgnoringBatteryOptimization（Android 6.0 以下恒 true）。 */
    public static boolean isIgnoringBatteryOptimization() {
        if (activity == null) return false;
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return true;
        PowerManager pm = (PowerManager) activity.getSystemService(Context.POWER_SERVICE);
        return pm != null && pm.isIgnoringBatteryOptimizations(activity.getPackageName());
    }

    /** 对应原版 BatteryOptimizationUtil.requestIgnoreBatteryOptimization（已忽略/已打开页返回 true）。 */
    public static boolean requestIgnoreBatteryOptimization() {
        if (activity == null) return false;
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return true;
        String packageName = activity.getPackageName();
        PowerManager pm = (PowerManager) activity.getSystemService(Context.POWER_SERVICE);
        if (pm != null && pm.isIgnoringBatteryOptimizations(packageName)) return true;
        try {
            Intent intent = new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS);
            intent.setData(Uri.parse("package:" + packageName));
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            List<ResolveInfo> resolveInfos = activity.getPackageManager()
                    .queryIntentActivities(intent, PackageManager.MATCH_DEFAULT_ONLY);
            if (resolveInfos.isEmpty()) return false;
            activity.startActivity(intent);
            return true;
        } catch (Exception ignored) {
            return false;
        }
    }

    public static void openOverlaySettings() {
        MAIN.post(() -> {
            if (activity == null) return;
            try {
                Intent intent = new Intent(
                        Settings.ACTION_MANAGE_OVERLAY_PERMISSION,
                        Uri.parse("package:" + activity.getPackageName()));
                activity.startActivity(intent);
            } catch (Exception ignored) {
            }
        });
    }

    /** 对应原版 clipboardWriteText：写入系统剪贴板。 */
    public static boolean copyToClipboard(String text) {
        if (activity == null || text == null) return false;
        MAIN.post(() -> {
            try {
                ClipboardManager manager =
                        (ClipboardManager) activity.getSystemService(Context.CLIPBOARD_SERVICE);
                if (manager != null) {
                    manager.setPrimaryClip(ClipData.newPlainText("lx-music", text));
                }
            } catch (Exception ignored) {
            }
        });
        return true;
    }

    /** 对应原版 UtilsModule.shareText(shareTitle, title, text)：分享面板标题、主题与正文。 */
    public static boolean shareText(String shareTitle, String title, String text) {
        if (activity == null || text == null) return false;
        MAIN.post(() -> {
            try {
                Intent send = new Intent(Intent.ACTION_SEND);
                send.setType("text/plain");
                send.putExtra(Intent.EXTRA_SUBJECT, title == null ? "" : title);
                send.putExtra(Intent.EXTRA_TEXT, text);
                Intent chooser = Intent.createChooser(send, shareTitle == null ? "" : shareTitle);
                chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                activity.startActivity(chooser);
            } catch (Exception ignored) {
            }
        });
        return true;
    }



    /** 对应原版 isWifiConnected：仅判断当前默认网络是否为 WiFi（含以太网不算）。 */
    public static boolean isWifiConnected() {
        if (activity == null) return false;
        try {
            ConnectivityManager cm =
                    (ConnectivityManager) activity.getSystemService(Context.CONNECTIVITY_SERVICE);
            if (cm == null) return false;
            if (Build.VERSION.SDK_INT >= 23) {
                Network network = cm.getActiveNetwork();
                if (network == null) return false;
                NetworkCapabilities caps = cm.getNetworkCapabilities(network);
                return caps != null && caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI);
            }
            android.net.NetworkInfo info = cm.getActiveNetworkInfo();
            return info != null && info.isConnected() && info.getType() == ConnectivityManager.TYPE_WIFI;
        } catch (Exception ignored) {
            return false;
        }
    }

    /** 对应原版下载完成提醒：发系统通知并短振动。 */
    public static void notifyDownloadComplete(String name) {
        if (activity == null || name == null) return;
        MAIN.post(() -> {
            try {
                NotificationManager manager =
                        (NotificationManager) activity.getSystemService(Context.NOTIFICATION_SERVICE);
                if (manager != null) {
                    String channelId = "lx_download_complete";
                    if (Build.VERSION.SDK_INT >= 26) {
                        NotificationChannel channel = new NotificationChannel(
                                channelId, "下载完成", NotificationManager.IMPORTANCE_DEFAULT);
                        manager.createNotificationChannel(channel);
                    }
                    Notification.Builder builder = Build.VERSION.SDK_INT >= 26
                            ? new Notification.Builder(activity, channelId)
                            : new Notification.Builder(activity);
                    builder.setContentTitle("下载完成")
                            .setContentText(name)
                            .setSmallIcon(android.R.drawable.stat_sys_download_done)
                            .setAutoCancel(true);
                    manager.notify((int) (System.currentTimeMillis() & 0x7fffffff), builder.build());
                }
                Vibrator vibrator = (Vibrator) activity.getSystemService(Context.VIBRATOR_SERVICE);
                if (vibrator != null && vibrator.hasVibrator()) {
                    if (Build.VERSION.SDK_INT >= 26) {
                        vibrator.vibrate(VibrationEffect.createOneShot(80, VibrationEffect.DEFAULT_AMPLITUDE));
                    } else {
                        vibrator.vibrate(80);
                    }
                }
            } catch (Exception ignored) {
            }
        });
    }


    private static Uri fileUri(File file) {
        if (activity == null) return null;
        try {
            return FileProvider.getUriForFile(activity, activity.getPackageName() + ".fileprovider", file);
        } catch (Exception ignored) {
            return null;
        }
    }

    private static String mimeOf(File file) {
        String name = file.getName();
        int dot = name.lastIndexOf('.');
        if (dot >= 0 && dot + 1 < name.length()) {
            String ext = name.substring(dot + 1).toLowerCase();
            String mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext);
            if (mime != null && !mime.isEmpty()) return mime;
        }
        return "audio/*";
    }

    /** 对应原版 openDownloadedFile：Android 用系统音乐/文件查看器打开本地文件。 */
    public static boolean openFile(String path) {
        if (activity == null || path == null || path.isEmpty()) return false;
        File file = new File(path);
        if (!file.exists()) return false;
        Uri uri = fileUri(file);
        if (uri == null) return false;
        MAIN.post(() -> {
            try {
                Intent intent = new Intent(Intent.ACTION_VIEW);
                intent.setDataAndType(uri, mimeOf(file));
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
                activity.startActivity(intent);
            } catch (Exception ignored) {
            }
        });
        return true;
    }

    /** 对应原版 shareDownloadedFile：FileProvider + ACTION_SEND 分享音频文件。 */
    public static boolean shareFile(String path, String title, String name) {
        if (activity == null || path == null || path.isEmpty()) return false;
        File file = new File(path);
        if (!file.exists()) return false;
        Uri uri = fileUri(file);
        if (uri == null) return false;
        MAIN.post(() -> {
            try {
                Intent send = new Intent(Intent.ACTION_SEND);
                send.setType(mimeOf(file));
                send.putExtra(Intent.EXTRA_STREAM, uri);
                send.putExtra(Intent.EXTRA_SUBJECT, name == null ? "" : name);
                send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                Intent chooser = Intent.createChooser(send, title == null ? "" : title);
                chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION);
                activity.startActivity(chooser);
            } catch (Exception ignored) {
            }
        });
        return true;
    }

    /** 对应原版 react-native-file-system AndroidScoped.openDocument：系统 SAF 选择文件并复制到缓存供应用读取。 */
    public static boolean startDocumentPicker(String exts) {
        if (activity == null) return false;
        pickState = 1;
        pickPath = "";
        pickError = "";
        MAIN.post(() -> {
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("*/*");
                activity.startActivityForResult(intent, 1003);
            } catch (Exception e) {
                pickError = e.getMessage() == null ? "open document failed" : e.getMessage();
                pickState = 4;
            }
        });
        return true;
    }

    public static void handleDocumentPickerResult(int requestCode, int resultCode, Intent data) {
        if (requestCode != 1003) return;
        if (resultCode != Activity.RESULT_OK || data == null || data.getData() == null) {
            pickState = resultCode == Activity.RESULT_OK ? 4 : 3;
            if (pickState == 4) pickError = "no data";
            return;
        }
        try {
            Uri uri = data.getData();
            String name = "picked_file";
            try (android.database.Cursor cursor = activity.getContentResolver().query(
                    uri, new String[] { android.provider.OpenableColumns.DISPLAY_NAME }, null, null, null)) {
                if (cursor != null && cursor.moveToFirst()) {
                    int idx = cursor.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME);
                    if (idx >= 0) {
                        String n = cursor.getString(idx);
                        if (n != null && !n.isEmpty()) name = n;
                    }
                }
            } catch (Exception ignored) {
            }
            name = name.replace('/', '_').replace('\\', '_');
            File dir = new File(activity.getCacheDir(), "lx-pick");
            if (!dir.exists()) dir.mkdirs();
            File out = new File(dir, System.currentTimeMillis() + "_" + name);
            try (InputStream in = activity.getContentResolver().openInputStream(uri);
                 FileOutputStream fos = new FileOutputStream(out)) {
                if (in == null) throw new Exception("openInputStream null");
                byte[] buf = new byte[65536];
                int n;
                while ((n = in.read(buf)) > 0) fos.write(buf, 0, n);
                fos.flush();
            }
            pickPath = out.getAbsolutePath();
            pickState = 2;
        } catch (Exception e) {
            pickError = e.getMessage() == null ? "copy failed" : e.getMessage();
            pickState = 4;
        }
    }

    public static String pollDocumentPickerResult() {
        int state = pickState;
        if (state == 0 || state == 1) return "";
        pickState = 0;
        if (state == 2) return "OK:" + pickPath;
        if (state == 3) return "\nCANCEL";
        return "\nERROR:" + pickError;
    }

    public static void resetDocumentPickerResult() {
        if (pickState != 1) {
            pickState = 0;
            pickPath = "";
            pickError = "";
        }
    }

    public static int pollLegacyStoragePermission() {
        return legacyStorageState;
    }

    public static void handleRequestPermissionsResult(int requestCode, int[] grantResults) {
        if (requestCode == 1003) {
            boolean granted = grantResults != null && grantResults.length > 0
                    && grantResults[0] == PackageManager.PERMISSION_GRANTED;
            if (granted) {
                MAIN.post(PermissionBridge::launchQrScanner);
            } else {
                qrState = 5;
            }
            return;
        }
        if (requestCode != 1002) return;
        boolean allGranted = grantResults != null && grantResults.length > 0;
        if (allGranted) {
            for (int r : grantResults) {
                if (r != PackageManager.PERMISSION_GRANTED) {
                    allGranted = false;
                    break;
                }
            }
        }
        if (allGranted) {
            legacyStorageState = 2;
        } else if (activity != null && !ActivityCompat.shouldShowRequestPermissionRationale(
                activity, Manifest.permission.WRITE_EXTERNAL_STORAGE)) {
            legacyStorageState = 4;
        } else {
            legacyStorageState = 3;
        }
    }

    /** 对应原版 checkStoragePermissions：Android 11+ 检查所有文件访问权限，旧系统检查 WRITE_EXTERNAL_STORAGE。 */
    public static boolean checkStoragePermissions() {
        if (activity == null) return false;
        if (Build.VERSION.SDK_INT >= 30) {
            return Environment.isExternalStorageManager();
        }
        return ContextCompat.checkSelfPermission(activity, Manifest.permission.WRITE_EXTERNAL_STORAGE)
                == PackageManager.PERMISSION_GRANTED;
    }

    public static int getSdkInt() {
        return Build.VERSION.SDK_INT;
    }

    /** Android 11+ 直达「所有文件访问」授权页；失败时回退到应用详情页。 */
    public static void openAllFilesPermissionSettings() {
        MAIN.post(() -> {
            if (activity == null) return;
            if (Build.VERSION.SDK_INT < 30) {
                openAppDetailsSettingsInternal();
                return;
            }
            try {
                Intent intent = new Intent(
                        Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                        Uri.parse("package:" + activity.getPackageName()));
                activity.startActivity(intent);
            } catch (Exception first) {
                try {
                    Intent intent = new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION);
                    activity.startActivity(intent);
                } catch (Exception ignored) {
                    openAppDetailsSettingsInternal();
                }
            }
        });
    }

    /** Android 10 及以下动态申请读写存储权限；Android 11+ 调用方应使用所有文件访问授权页。 */
    public static boolean requestLegacyStoragePermission() {
        if (activity == null) return false;
        if (Build.VERSION.SDK_INT >= 30) return false;
        if (ContextCompat.checkSelfPermission(activity, Manifest.permission.WRITE_EXTERNAL_STORAGE)
                == PackageManager.PERMISSION_GRANTED) {
            legacyStorageState = 2;
            return true;
        }
        legacyStorageState = 1;
        MAIN.post(() -> {
            if (activity == null) return;
            try {
                ActivityCompat.requestPermissions(
                        activity,
                        new String[] {
                            Manifest.permission.READ_EXTERNAL_STORAGE,
                            Manifest.permission.WRITE_EXTERNAL_STORAGE
                        },
                        1002);
            } catch (Exception ignored) {
            }
        });
        return false;
    }

    /** 对应原版 getExternalStoragePaths()：返回可读的外部存储根目录（换行分隔）。 */
    public static String getExternalStorageRoots() {
        LinkedHashSet<String> roots = new LinkedHashSet<>();
        try {
            File primary = Environment.getExternalStorageDirectory();
            if (primary != null) roots.add(primary.getAbsolutePath());
        } catch (Exception ignored) {
        }
        if (activity != null) {
            try {
                File[] dirs = activity.getExternalFilesDirs(null);
                if (dirs != null) {
                    for (File dir : dirs) {
                        if (dir == null) continue;
                        String path = dir.getAbsolutePath();
                        int idx = path.indexOf("/Android/");
                        if (idx > 0) path = path.substring(0, idx);
                        File root = new File(path);
                        if (root.exists() && root.canRead()) roots.add(path);
                    }
                }
            } catch (Exception ignored) {
            }
        }
        StringBuilder sb = new StringBuilder();
        for (String root : roots) {
            if (sb.length() > 0) sb.append('\n');
            sb.append(root);
        }
        return sb.toString();
    }

    public static void openAppDetailsSettings() {
        MAIN.post(() -> openAppDetailsSettingsInternal());
    }

    private static void openAppDetailsSettingsInternal() {
        if (activity == null) return;
        try {
            Intent intent = new Intent(
                    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.parse("package:" + activity.getPackageName()));
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            activity.startActivity(intent);
        } catch (Exception ignored) {
        }
    }

    public static String getAndroidId() {
        if (activity == null) return "";
        try {
            String id = Settings.Secure.getString(activity.getContentResolver(), Settings.Secure.ANDROID_ID);
            return id == null ? "" : id;
        } catch (Exception e) {
            return "";
        }
    }

    public static String getAppSignatureSha256() {
        if (activity == null) return "";
        try {
            android.content.pm.Signature[] sigs;
            if (Build.VERSION.SDK_INT >= 28) {
                android.content.pm.SigningInfo info = activity.getPackageManager().getPackageInfo(
                        activity.getPackageName(), android.content.pm.PackageManager.GET_SIGNING_CERTIFICATES).signingInfo;
                sigs = info != null ? info.getApkContentsSigners() : null;
            } else {
                sigs = activity.getPackageManager().getPackageInfo(
                        activity.getPackageName(), android.content.pm.PackageManager.GET_SIGNATURES).signatures;
            }
            if (sigs == null || sigs.length == 0) return "";
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            byte[] digest = md.digest(sigs[0].toByteArray());
            StringBuilder sb = new StringBuilder(digest.length * 2);
            for (byte b : digest) sb.append(String.format("%02x", b));
            return sb.toString();
        } catch (Exception e) {
            return "";
        }
    }


    public static void exitApp() {
        MAIN.post(() -> {
            if (activity != null) {
                activity.finishAffinity();
            }
            System.exit(0);
        });
    }

    /** 对应原版 BackHandler.exitApp()：把任务退到后台，不结束进程。 */
    public static boolean moveTaskToBack() {
        Activity act = activity;
        if (act == null) return false;
        return act.moveTaskToBack(true);
    }


    private static void launchQrScanner() {
        try {
            com.google.zxing.integration.android.IntentIntegrator integrator =
                    new com.google.zxing.integration.android.IntentIntegrator(activity);
            integrator.setDesiredBarcodeFormats(com.google.zxing.integration.android.IntentIntegrator.QR_CODE);
            integrator.setPrompt("扫描激活码二维码");
            integrator.setBeepEnabled(false);
            integrator.setOrientationLocked(false);
            integrator.initiateScan();
        } catch (Exception e) {
            qrState = 4;
        }
    }

    public static boolean startQrScan() {
        if (activity == null) return false;
        if (qrState == 1) return true;
        qrState = 1;
        qrContent = "";
        if (Build.VERSION.SDK_INT >= 23
                && ContextCompat.checkSelfPermission(activity, Manifest.permission.CAMERA)
                != PackageManager.PERMISSION_GRANTED) {
            MAIN.post(() -> {
                if (activity == null) {
                    qrState = 4;
                    return;
                }
                try {
                    ActivityCompat.requestPermissions(
                            activity,
                            new String[] {Manifest.permission.CAMERA},
                            1003);
                } catch (Exception e) {
                    qrState = 4;
                }
            });
            return true;
        }
        MAIN.post(PermissionBridge::launchQrScanner);
        return true;
    }

    public static void handleScanActivityResult(int requestCode, int resultCode, Intent data) {
        com.google.zxing.integration.android.IntentResult result =
                com.google.zxing.integration.android.IntentIntegrator.parseActivityResult(requestCode, resultCode, data);
        if (result == null) return;
        if (result.getContents() == null) {
            qrState = 3;
        } else {
            qrContent = result.getContents();
            qrState = 2;
        }
    }

    public static String pollQrScanResult() {
        if (qrState == 2) return "OK:" + qrContent;
        if (qrState == 3) return "\nCANCEL";
        if (qrState == 4) return "\nERROR";
        if (qrState == 5) return "\nPERMISSION_DENIED";
        return "";
    }

    public static void resetQrScanResult() {
        if (qrState != 1) {
            qrState = 0;
            qrContent = "";
        }
    }

    /** B27 pixelRatio.ts 所需的屏幕像素、密度与状态栏高度（px）。 */
    public static String getUiMetrics() {
        Activity a = activity;
        if (a == null) return "";
        DisplayMetrics dm = a.getResources().getDisplayMetrics();
        int statusBar = 0;
        int id = a.getResources().getIdentifier("status_bar_height", "dimen", "android");
        if (id > 0) statusBar = a.getResources().getDimensionPixelSize(id);
        return dm.widthPixels + "," + dm.heightPixels + "," + dm.density + "," + statusBar;
    }

}