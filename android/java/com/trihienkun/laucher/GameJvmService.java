package com.trihienkun.laucher;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.net.ConnectivityManager;
import android.net.LinkProperties;
import android.net.Network;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.Message;
import android.os.Messenger;
import android.view.Surface;

import java.net.InetAddress;
import java.util.ArrayList;
import java.util.List;

public final class GameJvmService extends Service {
    static {
        ThkNativeBridge.ensureLoaded();
    }

    public static final int MSG_START_JVM = 1;
    public static final int MSG_UPDATE_SURFACE = 2;
    public static final int MSG_STOP_JVM = 3;
    public static final int MSG_SYNC_CLIPBOARD = 4;

    private static final String CHANNEL_ID = "thk_game_session_channel";
    private static final int NOTIFICATION_ID = 7105;

    private Messenger messenger;
    private boolean foregroundPromoted = false;

    @Override
    public void onCreate() {
        super.onCreate();
        messenger = new Messenger(new IncomingHandler(Looper.getMainLooper()));
        createNotificationChannel();
    }

    @Override
    public void onDestroy() {
        demoteForeground();
        super.onDestroy();
    }

    private void createNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm != null) {
                NotificationChannel ch = new NotificationChannel(
                    CHANNEL_ID,
                    "TriHienKun Phiên Game",
                    NotificationManager.IMPORTANCE_LOW
                );
                ch.setDescription("Duy trì tiến trình Minecraft khi đang chơi");
                ch.setShowBadge(false);
                nm.createNotificationChannel(ch);
            }
        }
    }

    @SuppressWarnings("deprecation")
    private void promoteForeground() {
        if (foregroundPromoted) {
            return;
        }
        try {
            int piFlags = PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE;
            Intent launchIntent = new Intent(this, MainActivity.class);
            launchIntent.addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK
                    | Intent.FLAG_ACTIVITY_REORDER_TO_FRONT
                    | Intent.FLAG_ACTIVITY_SINGLE_TOP
            );
            PendingIntent contentPending =
                PendingIntent.getActivity(this, 200, launchIntent, piFlags);

            Notification.Builder builder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(this, CHANNEL_ID)
                : new Notification.Builder(this);
            builder.setSmallIcon(R.mipmap.ic_launcher)
                .setContentTitle("TriHienKun Laucher")
                .setContentText("Minecraft đang chạy")
                .setOngoing(true)
                .setContentIntent(contentPending);

            Notification notification = builder.build();
            if (Build.VERSION.SDK_INT >= 34) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
                );
            } else {
                startForeground(NOTIFICATION_ID, notification);
            }
            foregroundPromoted = true;
        } catch (Throwable ignored) {
        }
    }

    private void demoteForeground() {
        if (!foregroundPromoted) {
            return;
        }
        foregroundPromoted = false;
        try {
            stopForeground(STOP_FOREGROUND_REMOVE);
        } catch (Throwable ignored) {
        }
    }

    @Override
    public IBinder onBind(Intent intent) {
        return messenger.getBinder();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        promoteForeground();
        return START_NOT_STICKY;
    }

    public static void notifyJvmExit(int code) {
        ThkNativeBridge.nativeNotifyJvmExit(code);
    }

    @SuppressWarnings("deprecation")
    private static Surface extractSurface(Bundle bundle) {
        if (bundle == null) {
            return null;
        }
        bundle.setClassLoader(Surface.class.getClassLoader());
        return bundle.getParcelable("surface");
    }

    @SuppressWarnings("deprecation")
    private String[] queryActiveDns() {
        List<String> dnsList = new ArrayList<>();
        try {
            ConnectivityManager cm = (ConnectivityManager) getSystemService(Context.CONNECTIVITY_SERVICE);
            if (cm != null) {
                Network active = cm.getActiveNetwork();
                if (active != null) {
                    collectDnsServers(cm.getLinkProperties(active), dnsList);
                }
                Network[] all = cm.getAllNetworks();
                if (all != null) {
                    for (Network net : all) {
                        if (net != null && !net.equals(active)) {
                            collectDnsServers(cm.getLinkProperties(net), dnsList);
                        }
                    }
                }
            }
        } catch (Throwable ignored) {
        }
        return dnsList.toArray(new String[0]);
    }

    private static void collectDnsServers(LinkProperties lp, List<String> out) {
        if (lp == null) {
            return;
        }
        for (InetAddress addr : lp.getDnsServers()) {
            if (addr == null || addr.isLoopbackAddress() || addr.isLinkLocalAddress()) {
                continue;
            }
            String raw = addr.getHostAddress();
            if (raw == null) {
                continue;
            }
            int pct = raw.indexOf('%');
            String clean = (pct >= 0 ? raw.substring(0, pct) : raw).trim();
            if (!clean.isEmpty() && !out.contains(clean)) {
                out.add(clean);
            }
        }
    }

    private final class IncomingHandler extends Handler {
        IncomingHandler(Looper looper) {
            super(looper);
        }

        @Override
        public void handleMessage(Message msg) {
            Bundle data = msg.getData();
            switch (msg.what) {
                case MSG_START_JVM: {
                    promoteForeground();
                    String specPath = data != null ? data.getString("spec_path", "") : "";
                    int sw = data != null ? data.getInt("width", 0) : 0;
                    int sh = data != null ? data.getInt("height", 0) : 0;
                    Surface s = extractSurface(data);
                    ThkNativeBridge.nativeStartGameJvm(
                        getApplicationContext(),
                        getFilesDir().getAbsolutePath(),
                        getApplicationInfo().sourceDir,
                        specPath != null ? specPath : "",
                        s,
                        sw,
                        sh,
                        queryActiveDns()
                    );
                    break;
                }
                case MSG_UPDATE_SURFACE: {
                    int sw = data != null ? data.getInt("width", 0) : 0;
                    int sh = data != null ? data.getInt("height", 0) : 0;
                    Surface s = extractSurface(data);
                    ThkNativeBridge.nativeUpdateGameSurface(s, sw, sh);
                    break;
                }
                case MSG_STOP_JVM: {
                    demoteForeground();
                    stopSelf();
                    ThkNativeBridge.nativeStopGameJvm();
                    break;
                }
                case MSG_SYNC_CLIPBOARD: {
                    String clipText = data != null ? data.getString("text", "") : "";
                    org.lwjgl.glfw.CallbackBridge.setSyncedClipboardText(clipText);
                    break;
                }
                default:
                    super.handleMessage(msg);
                    break;
            }
        }
    }
}
