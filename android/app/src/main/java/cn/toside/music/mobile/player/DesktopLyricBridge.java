package cn.toside.music.mobile.player;

import android.content.Context;
import android.content.Intent;
import android.graphics.Color;
import android.graphics.PixelFormat;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.util.DisplayMetrics;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.TextView;

/**
 * 桌面歌词 Android 悬浮窗薄层。
 * 对应原版 cn.toside.music.mobile.lyric.Lyric / LyricView / LyricTextView 的窗口与样式原语：
 * 窗口、颜色、透明度、字号(/10)、宽度百分比、最大行数、对齐、锁定、单行、切换动画。
 * 歌词解析/播放进度/显示策略仍由 Rust 侧负责。
 */
public final class DesktopLyricBridge {
    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static volatile Context appContext;
    private static TextView view;
    private static WindowManager windowManager;
    private static String pendingText = "";

    // 默认值取自原版 LyricView 字段
    private static boolean isLock = true;
    private static boolean isSingleLine = false;
    private static boolean isShowToggleAnima = true;
    private static String unplayColor = "rgba(255, 255, 255, 1)";
    private static String playedColor = "rgba(7, 197, 86, 1)";
    private static String shadowColor = "rgba(0, 0, 0, 0.6)";
    private static String textX = "center";
    private static String textY = "center";
    private static float alpha = 1f;
    private static float textSize = 18f;
    private static int widthPercent = 100;
    private static int maxLineNum = 5;

    private DesktopLyricBridge() {}

    public static void init(Context context) {
        appContext = context.getApplicationContext();
    }

    private static boolean canDraw() {
        return appContext != null && Settings.canDrawOverlays(appContext);
    }

    public static void requestOverlayPermission() {
        MAIN.post(() -> {
            if (appContext == null || canDraw()) return;
            try {
                Intent intent = new Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION);
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                appContext.startActivity(intent);
            } catch (Exception ignored) {
            }
        });
    }

    /** 原版 setColor 支持 #rrggbb 与 rgba(r,g,b,a) 字符串。 */
    private static int parseColor(String value, int fallback) {
        if (value == null) return fallback;
        String s = value.trim();
        try {
            if (s.startsWith("#")) return Color.parseColor(s);
            if (s.startsWith("rgb")) {
                int l = s.indexOf('('), r = s.lastIndexOf(')');
                if (l >= 0 && r > l) {
                    String[] parts = s.substring(l + 1, r).split(",");
                    int red = Math.round(Float.parseFloat(parts[0].trim()));
                    int green = Math.round(Float.parseFloat(parts[1].trim()));
                    int blue = Math.round(Float.parseFloat(parts[2].trim()));
                    float a = parts.length > 3 ? Float.parseFloat(parts[3].trim()) : 1f;
                    if (a <= 0f) return Color.TRANSPARENT;
                    return Color.argb(Math.round(a * 255f), red, green, blue);
                }
            }
        } catch (Exception ignored) {
        }
        return fallback;
    }

    private static int gravity() {
        int gx = Gravity.CENTER_HORIZONTAL;
        if ("left".equals(textX)) gx = Gravity.LEFT;
        else if ("right".equals(textX)) gx = Gravity.RIGHT;
        int gy = Gravity.CENTER_VERTICAL;
        if ("top".equals(textY)) gy = Gravity.TOP;
        else if ("bottom".equals(textY)) gy = Gravity.BOTTOM;
        return gx | gy;
    }

    private static void applyStyleToView() {
        if (view == null) return;
        // 原版 setTextSize 接收 font_size / 10（如 180 -> 18），TextView.setTextSize 使用 sp。
        view.setTextSize(textSize);
        view.setAlpha(alpha);
        view.setTextColor(parseColor(playedColor, Color.WHITE));
        view.setShadowLayer(4f, 0f, 2f, parseColor(shadowColor, Color.BLACK));
        view.setGravity(gravity());
        view.setSingleLine(isSingleLine);
        view.setMaxLines(isSingleLine ? 1 : Math.max(1, maxLineNum));
        view.setText(pendingText.isEmpty() ? "洛雪音乐" : pendingText);
    }

    private static void applyLayoutToView() {
        if (view == null || windowManager == null) return;
        WindowManager.LayoutParams params = (WindowManager.LayoutParams) view.getLayoutParams();
        int flags = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
                | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN;
        if (isLock) flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
        params.flags = flags;
        DisplayMetrics metrics = appContext.getResources().getDisplayMetrics();
        if (widthPercent >= 100) {
            params.width = WindowManager.LayoutParams.MATCH_PARENT;
        } else {
            params.width = Math.max(1, Math.round(metrics.widthPixels * (widthPercent / 100f)));
        }
        params.gravity = gravity();
        try {
            windowManager.updateViewLayout(view, params);
        } catch (Exception ignored) {
        }
    }

    private static void removeViewOnMain() {
        if (view != null && windowManager != null) {
            try {
                windowManager.removeView(view);
            } catch (Exception ignored) {
            }
        }
        view = null;
    }

    public static void show() {
        MAIN.post(() -> {
            if (appContext == null) return;
            if (view != null) {
                applyStyleToView();
                applyLayoutToView();
                return;
            }
            if (!canDraw()) {
                requestOverlayPermission();
                return;
            }
            try {
                windowManager = (WindowManager) appContext.getSystemService(Context.WINDOW_SERVICE);
                TextView textView = new TextView(appContext);
                textView.setPadding(24, 12, 24, 12);
                WindowManager.LayoutParams params = new WindowManager.LayoutParams(
                        WindowManager.LayoutParams.MATCH_PARENT,
                        WindowManager.LayoutParams.WRAP_CONTENT,
                        WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
                        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                                | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
                                | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                        PixelFormat.TRANSLUCENT);
                params.gravity = Gravity.TOP | Gravity.CENTER_HORIZONTAL;
                params.y = 160;
                windowManager.addView(textView, params);
                view = textView;
                applyStyleToView();
                applyLayoutToView();
            } catch (Exception ignored) {
                view = null;
            }
        });
    }

    public static void hide() {
        MAIN.post(() -> removeViewOnMain());
    }

    public static void update(String text) {
        pendingText = text == null ? "" : text;
        MAIN.post(() -> {
            if (view != null) view.setText(pendingText);
        });
    }

    public static void setTextSize(float size) {
        textSize = Math.max(6f, size);
        MAIN.post(DesktopLyricBridge::applyStyleToView);
    }

    public static void setAlpha(float value) {
        alpha = Math.max(0f, Math.min(1f, value));
        MAIN.post(DesktopLyricBridge::applyStyleToView);
    }

    public static void setWidth(int percent) {
        widthPercent = Math.max(10, Math.min(100, percent));
        MAIN.post(DesktopLyricBridge::applyLayoutToView);
    }

    public static void setMaxLineNum(int count) {
        maxLineNum = Math.max(1, Math.min(8, count));
        MAIN.post(DesktopLyricBridge::applyStyleToView);
    }

    public static void setTextPosition(String x, String y) {
        if (x != null) textX = x.toLowerCase();
        if (y != null) textY = y.toLowerCase();
        MAIN.post(() -> {
            applyStyleToView();
            applyLayoutToView();
        });
    }

    public static void setColor(String unplay, String played, String shadow) {
        if (unplay != null) unplayColor = unplay;
        if (played != null) playedColor = played;
        if (shadow != null) shadowColor = shadow;
        MAIN.post(DesktopLyricBridge::applyStyleToView);
    }

    public static void setLock(boolean lock) {
        isLock = lock;
        MAIN.post(DesktopLyricBridge::applyLayoutToView);
    }

    public static void setSingleLine(boolean single) {
        isSingleLine = single;
        MAIN.post(() -> {
            applyStyleToView();
            applyLayoutToView();
        });
    }

    public static void setShowToggleAnima(boolean show) {
        isShowToggleAnima = show;
    }

    public static boolean isShowing() {
        return view != null;
    }
}
