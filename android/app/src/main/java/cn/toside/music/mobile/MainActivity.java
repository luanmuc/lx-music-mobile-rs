package cn.toside.music.mobile;

import android.app.NativeActivity;
import android.content.Intent;
import android.os.Bundle;
import android.util.Log;

import java.io.File;
import java.io.FileWriter;
import java.io.PrintWriter;
import java.util.Date;

import cn.toside.music.mobile.player.PermissionBridge;

/**
 * Phase 1 平台薄壳入口：由 android-activity / Slint Android 后端接管，
 * 原生库名通过 AndroidManifest 的 android.app.lib_name 指定。
 * 后续业务能力通过 JNI 调用同包下的平台薄层类，不在 Java 侧承载业务策略。
 */
public class MainActivity extends NativeActivity {
    private static final String TAG = "LXMusicCrash";

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        installCrashLogger();
        super.onCreate(savedInstanceState);
    }

    /** 在 NativeActivity 加载原生库前安装 Java 未捕获异常记录，崩溃时写入 files/logs/java-crash.log。 */
    private void installCrashLogger() {
        final Thread.UncaughtExceptionHandler previous = Thread.getDefaultUncaughtExceptionHandler();
        Thread.setDefaultUncaughtExceptionHandler((thread, throwable) -> {
            try {
                File dir = new File(getFilesDir(), "logs");
                if (!dir.exists()) dir.mkdirs();
                File out = new File(dir, "java-crash.log");
                try (FileWriter writer = new FileWriter(out, false);
                     PrintWriter printer = new PrintWriter(writer)) {
                    printer.println("time=" + new Date());
                    printer.println("thread=" + thread.getName());
                    throwable.printStackTrace(printer);
                    printer.flush();
                }
                Log.e(TAG, "Uncaught exception in " + thread.getName(), throwable);
            } catch (Throwable ignored) {
            }
            if (previous != null) {
                previous.uncaughtException(thread, throwable);
            } else {
                android.os.Process.killProcess(android.os.Process.myPid());
            }
        });
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        PermissionBridge.handleScanActivityResult(requestCode, resultCode, data);
        PermissionBridge.handleDocumentPickerResult(requestCode, resultCode, data);
    }

    @Override
    protected void onResume() {
        super.onResume();
        PermissionBridge.handleViewIntent(getIntent());
        PermissionBridge.onActivityResume();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        PermissionBridge.handleViewIntent(intent);
    }

    @Override
    protected void onPause() {
        PermissionBridge.onActivityPause();
        super.onPause();
    }

    @Override
    public void onBackPressed() {
        // 对应原版 BackHandler：设置详情返回上一级，其余默认退出；由 Rust 主循环统一决策。
        PermissionBridge.setBackPressed();
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        PermissionBridge.handleRequestPermissionsResult(requestCode, grantResults);
    }
}
