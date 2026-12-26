package com.trihienkun.laucher;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

public final class ApkInstallResultReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        if (context == null || intent == null) {
            return;
        }
        MainActivity.handlePackageInstallerBroadcast(context, intent);
    }
}
