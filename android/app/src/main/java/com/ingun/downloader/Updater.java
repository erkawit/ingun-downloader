package com.ingun.downloader;

import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.os.Build;
import android.util.Log;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/** Installs a new version that the core has loaded and checked. The system refuses one with another signature. */
public final class Updater extends BroadcastReceiver {
    static void install(Context context) {
        Context app = context.getApplicationContext();
        new Thread(() -> {
            String path = Native.updateFile();
            if (path.isEmpty()) {
                fail(null);
                return;
            }
            File file = new File(path);
            PackageInstaller installer = app.getPackageManager().getPackageInstaller();
            PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
            params.setAppPackageName(app.getPackageName());
            params.setSize(file.length());
            if (Build.VERSION.SDK_INT >= 31) {
                // The user has just pressed Install. The system still asks the first time.
                params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED);
            }
            try (PackageInstaller.Session session = installer.openSession(installer.createSession(params))) {
                try (InputStream from = new FileInputStream(file); OutputStream to = session.openWrite("app", 0, file.length())) {
                    byte[] buffer = new byte[1 << 16];
                    for (int n; (n = from.read(buffer)) > 0; ) {
                        to.write(buffer, 0, n);
                    }
                    session.fsync(to);
                }
                int mutable = Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0;
                PendingIntent result = PendingIntent.getBroadcast(app, 0, new Intent(app, Updater.class), mutable | PendingIntent.FLAG_UPDATE_CURRENT);
                session.commit(result.getIntentSender());
            } catch (IOException | RuntimeException e) {
                fail(e);
            }
        }).start();
    }

    private static void fail(Exception e) {
        Log.e(Engine.TAG, "the update was not installed", e);
        Engine.MAIN.post(() -> Engine.toast(R.string.update_failed));
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onReceive(Context context, Intent intent) {
        Engine.start(context);
        if (Intent.ACTION_MY_PACKAGE_REPLACED.equals(intent.getAction())) {
            // The system ended the app for the update and does not let it open itself again. The settings arrive in a moment.
            PendingResult more = goAsync();
            Engine.MAIN.postDelayed(() -> {
                Context words = Engine.words();
                Engine.show(3, Engine.note(false).setContentTitle(words.getString(R.string.updated)).setContentText(words.getString(R.string.updated_text)).setAutoCancel(true).build());
                more.finish();
            }, 500);
            return;
        }
        int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent question = intent.getParcelableExtra(Intent.EXTRA_INTENT);
            if (question != null) {
                context.startActivity(question.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            }
        } else if (status != PackageInstaller.STATUS_SUCCESS && status != PackageInstaller.STATUS_FAILURE_ABORTED) {
            fail(new IOException(intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)));
        }
    }
}
