package cn.toside.music.mobile;

import android.app.NativeActivity;
import android.content.Intent;
import cn.toside.music.mobile.player.PermissionBridge;

/**
 * Phase 1 平台薄壳入口：由 android-activity / Slint Android 后端接管，
 * 原生库名通过 AndroidManifest 的 android.app.lib_name 指定。
 * 后续业务能力通过 JNI 调用同包下的平台薄层类，不在 Java 侧承载业务策略。
 */
public class MainActivity extends NativeActivity {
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