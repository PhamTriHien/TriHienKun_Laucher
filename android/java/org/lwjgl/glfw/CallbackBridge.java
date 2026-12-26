package org.lwjgl.glfw;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.util.DisplayMetrics;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.FloatBuffer;

public final class CallbackBridge {
    public static final int CLIPBOARD_COPY = 2000;
    public static final int CLIPBOARD_PASTE = 2001;
    public static final int CLIPBOARD_OPEN = 2002;

    public static volatile int windowWidth;
    public static volatile int windowHeight;
    public static volatile int physicalWidth;
    public static volatile int physicalHeight;
    public static volatile float scaleFactor = 1.0f;
    public static volatile float mouseX;
    public static volatile float mouseY;

    private static volatile Context appContext;
    private static volatile String syncedClipboardText = "";

    public static final ByteBuffer sGamepadButtonBuffer;
    public static final FloatBuffer sGamepadAxisBuffer;

    static {
        ByteBuffer btns = null;
        FloatBuffer axes = null;
        try {
            btns = nativeCreateGamepadButtonBuffer();
            ByteBuffer rawAxes = nativeCreateGamepadAxisBuffer();
            if (rawAxes != null) {
                axes = rawAxes.order(ByteOrder.LITTLE_ENDIAN).asFloatBuffer();
            }
        } catch (Throwable ignored) {
        }
        sGamepadButtonBuffer = btns;
        sGamepadAxisBuffer = axes;
    }

    private CallbackBridge() {
    }

    public static void attachContext(Context ctx) {
        if (ctx != null) {
            appContext = ctx.getApplicationContext();
        }
    }

    public static void setSyncedClipboardText(String text) {
        syncedClipboardText = text != null ? text : "";
    }

    public static String accessAndroidClipboard(int type, String copy) {
        Context ctx = appContext;
        if (type == CLIPBOARD_COPY) {
            syncedClipboardText = copy != null ? copy : "";
            if (ctx != null && copy != null) {
                try {
                    ClipboardManager cm =
                        (ClipboardManager) ctx.getSystemService(Context.CLIPBOARD_SERVICE);
                    if (cm != null) {
                        cm.setPrimaryClip(ClipData.newPlainText("Minecraft", copy));
                    }
                } catch (Throwable ignored) {
                }
            }
            return null;
        }
        if (type == CLIPBOARD_PASTE) {
            if (ctx != null) {
                try {
                    ClipboardManager cm =
                        (ClipboardManager) ctx.getSystemService(Context.CLIPBOARD_SERVICE);
                    if (cm != null && cm.hasPrimaryClip()) {
                        ClipData clip = cm.getPrimaryClip();
                        if (clip != null && clip.getItemCount() > 0) {
                            CharSequence text = clip.getItemAt(0).coerceToText(ctx);
                            if (text != null && text.length() > 0) {
                                String resolved = text.toString();
                                syncedClipboardText = resolved;
                                return resolved;
                            }
                        }
                    }
                } catch (Throwable ignored) {
                }
            }
            String cached = syncedClipboardText;
            return cached != null ? cached : "";
        }
        if (ctx == null) {
            return "";
        }
        try {
            if (type == CLIPBOARD_OPEN) {
                if (copy != null && (copy.startsWith("http://") || copy.startsWith("https://"))) {
                    Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(copy));
                    intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                    ctx.startActivity(intent);
                }
            }
            return null;
        } catch (Throwable ignored) {
            return "";
        }
    }

    public static boolean notifyLauncher(int type, int... action) {
        return false;
    }

    public static void onDirectInputEnable() {
    }

    public static void setGamepadButton(int index, boolean pressed) {
        ByteBuffer buf = sGamepadButtonBuffer;
        if (buf != null && index >= 0 && index < buf.capacity()) {
            buf.put(index, (byte) (pressed ? 1 : 0));
        }
    }

    public static void setGamepadAxis(int index, float value) {
        FloatBuffer buf = sGamepadAxisBuffer;
        if (buf != null && index >= 0 && index < buf.capacity()) {
            buf.put(index, Math.max(-1.0f, Math.min(1.0f, value)));
        }
    }

    public static void onGrabStateChanged(boolean grabbing) {
        com.trihienkun.laucher.ThkNativeBridge.nativeNotifyGrabState(grabbing);
    }

    public static float getAndroidDPI() {
        DisplayMetrics metrics = new DisplayMetrics();
        metrics.setToDefaults();
        return metrics.density * scaleFactor;
    }

    public static native void nativeSetUseInputStackQueue(boolean useInputStackQueue);

    public static native boolean nativeSendChar(char codepoint);

    public static native boolean nativeSendCharMods(char codepoint, int mods);

    public static native void nativeSendKey(int key, int scancode, int action, int mods);

    public static native void nativeSendCursorPos(float x, float y);

    public static native void nativeSendMouseButton(int button, int action, int mods);

    public static native void nativeSendScroll(double xoffset, double yoffset);

    public static native void nativeSendScreenSize(int width, int height);

    public static native void nativeSetWindowAttrib(int attrib, int value);

    public static native ByteBuffer nativeCreateGamepadButtonBuffer();

    public static native ByteBuffer nativeCreateGamepadAxisBuffer();
}
