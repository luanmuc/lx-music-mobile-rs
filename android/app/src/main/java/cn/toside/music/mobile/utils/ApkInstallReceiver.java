package cn.toside.music.mobile.utils;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;

import java.io.File;

/** 在线更新安装包清理：应用安装/升级完成后删除 installApk 记录的 APK。 */
public class ApkInstallReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        String action = intent.getAction();
        if (action == null) return;
        if (!Intent.ACTION_PACKAGE_ADDED.equals(action) && !Intent.ACTION_PACKAGE_REPLACED.equals(action)) return;
        String pkg = intent.getData() != null ? intent.getData().getSchemeSpecificPart() : null;
        if (pkg == null || !pkg.equals(context.getPackageName())) return;
        SharedPreferences sp = context.getSharedPreferences("apk_install", Context.MODE_PRIVATE);
        String path = sp.getString("installApkPath", null);
        if (path == null || path.isEmpty()) return;
        try {
            File f = new File(path);
            if (f.exists()) f.delete();
        } catch (Exception ignored) {
        } finally {
            sp.edit().remove("installApkPath").apply();
        }
    }
}
