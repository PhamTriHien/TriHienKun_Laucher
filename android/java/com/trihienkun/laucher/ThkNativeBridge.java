package com.trihienkun.laucher;

import android.content.Context;
import android.view.Surface;

public final class ThkNativeBridge {
    static {
        System.loadLibrary("thk_android_ffi");
    }

    private ThkNativeBridge() {
    }

    public static void ensureLoaded() {
    }

    public static native void nativeInitHost(
        MainActivity activity,
        String filesDir,
        String apkSourceDir,
        String socHint
    );

    public static native void nativeShutdownHost();

    public static native void nativeSyncHostState(
        boolean ignoreBatteryOptimizations,
        boolean canDrawOverlays,
        boolean notificationsEnabled,
        boolean keepAliveRunning,
        boolean overlayShowing,
        boolean surfaceReady,
        int surfaceWidth,
        int surfaceHeight,
        boolean gameProcessRunning,
        int safeInsetLeftPx,
        int safeInsetTopPx,
        int safeInsetRightPx,
        int safeInsetBottomPx
    );

    public static native void nativeSyncNetworkFromJava(
        String[] ifacePairs,
        String[] globalIpv6,
        String[] dnsServers
    );

    public static native String nativeReadSavedOrientation(String filesDir);

    public static native String nativeResolveLaunchOrientation(
        String filesDir,
        int windowWidth,
        int windowHeight
    );

    public static native void nativeWriteFocusMode(String filesDir, String mode);

    public static native String nativeStagePickedFd(
        String filesDir,
        int detachedFd,
        String displayName
    );

    public static native void nativeCompletePickRequest(
        String filesDir,
        String reqId,
        String[] stagedPaths
    );

    public static native void nativeReportApkInstallResult(
        String filesDir,
        String status,
        String detail
    );

    public static native void nativeSetPendingInstallApk(
        String filesDir,
        String apkPath
    );

    public static native String nativeTakePendingInstallApk(
        String filesDir
    );

    public static native void nativeReportClipboardText(
        String filesDir,
        String target,
        String requestId,
        String text,
        boolean focusUnavailable
    );

    public static native void nativeReportKeepAliveStopped(String filesDir);

    public static native void nativeStartGameJvm(
        Context appContext,
        String filesDir,
        String apkSourceDir,
        String specPath,
        Surface initialSurface,
        int width,
        int height,
        String[] dnsServers
    );

    public static native void nativeUpdateGameSurface(
        Surface surface,
        int width,
        int height
    );

    public static native void nativeStopGameJvm();

    public static native void nativeNotifyGrabState(boolean grabbing);

    public static native void nativeNotifyJvmExit(int code);

    public static native void nativeOverlayConnect(String filesDir);

    public static native void nativeOverlayDisconnect();

    public static native void nativeOverlayReloadControls(String controlsPath);

    public static native void nativeOverlayConfigureViewport(
        float viewW,
        float viewH,
        float density,
        float safeL,
        float safeT,
        float safeR,
        float safeB
    );

    public static native int nativeOverlayTouch(
        int actionMasked,
        int pointerId,
        float x,
        float y,
        long nowMs
    );

    public static native int nativeOverlayTick(long nowMs);

    public static native int nativeOverlayImeCommit(String text, long nowMs);

    public static native int nativeOverlayImeBackspace(int count, long nowMs);

    public static native int nativeOverlayKeyEvent(
        int androidKeycode,
        boolean down,
        int unicodeChar,
        int metaState,
        boolean isGamepad,
        long nowMs
    );

    public static native int nativeOverlayGenericMotion(
        int actionMasked,
        boolean isMouse,
        boolean isGamepad,
        float x,
        float y,
        float scrollX,
        float scrollY,
        float ax0,
        float ax1,
        float ax2,
        float ax3,
        float ax4,
        float ax5
    );

    public static native void nativeOverlaySetWindowFocus(boolean focused);

    public static native void nativeOverlaySetImeOpen(boolean open);

    public static native int nativeOverlayPrepareRenderFrame();

    public static native int[] nativeOverlayCopyRenderInts();

    public static native float[] nativeOverlayCopyRenderFloats();

    public static native String[] nativeOverlayCopyRenderStrings();
}
