package com.ingun.downloader;

import android.app.Notification;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.text.format.Formatter;
import android.util.Log;

/** Keeps the app alive while something is loading, and shows how far it is. */
public final class DownloadService extends Service {
    private static final int NOTE = 1, INTERRUPTED = 2;
    private static final String PAUSE = "pause";
    private static final long LONGEST = 6 * 60 * 60 * 1000;
    private static DownloadService running;
    private static boolean starting;

    private PowerManager.WakeLock awake;
    private long shown;

    /** Starts, updates or ends the service, as the downloads need it. */
    static void refresh(Context context) {
        boolean needed = Engine.open + Engine.saving > 0;
        if (running != null) {
            running.show(needed);
        } else if (needed && !starting) {
            try {
                context.startForegroundService(new Intent(context, DownloadService.class));
                starting = true;
            } catch (IllegalStateException e) {
                // The app is not on the screen. The downloads go on for as long as the system lets them.
                Log.w(Engine.TAG, "no service from the background", e);
            }
        }
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public void onCreate() {
        super.onCreate();
        Engine.start(this);
        awake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "ingun:downloads");
        awake.setReferenceCounted(false);
        awake.acquire(LONGEST);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        starting = false;
        running = this;
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTE, note(), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        } else {
            startForeground(NOTE, note());
        }
        if (intent != null && PAUSE.equals(intent.getAction())) {
            Engine.send("pauseAll", null);
        }
        show(Engine.open + Engine.saving > 0);
        return START_NOT_STICKY;
    }

    private void show(boolean needed) {
        if (!needed) {
            running = null;
            stopForeground(STOP_FOREGROUND_REMOVE);
            stopSelf();
            return;
        }
        // The system drops notifications that change too often.
        long now = System.currentTimeMillis();
        if (now - shown > 900) {
            shown = now;
            Engine.show(NOTE, note());
        }
    }

    private Notification note() {
        Context words = Engine.words();
        Notification.Builder note = Engine.note(true).setOngoing(true).setOnlyAlertOnce(true);
        if (Engine.open == 0) {
            return note.setContentTitle(words.getString(R.string.saving)).setProgress(0, 0, true).build();
        }
        PendingIntent pause = PendingIntent.getForegroundService(this, 0, new Intent(this, DownloadService.class).setAction(PAUSE), PendingIntent.FLAG_IMMUTABLE);
        note.setContentTitle(words.getString(R.string.loading, Engine.open))
                .setProgress((int) Engine.size, (int) Engine.got, Engine.size == 0)
                .addAction(new Notification.Action.Builder(null, words.getString(R.string.pause), pause).build());
        if (Engine.speed > 0) {
            note.setContentText(Formatter.formatShortFileSize(words, Engine.speed) + "/s");
        }
        return note.build();
    }

    /** Android 15 ends such a service after six hours a day. */
    @Override
    public void onTimeout(int id, int type) {
        Engine.send("pauseAll", null);
        Context words = Engine.words();
        Engine.show(INTERRUPTED, Engine.note(false).setContentTitle(words.getString(R.string.interrupted))
                .setStyle(new Notification.BigTextStyle().bigText(words.getString(R.string.interrupted_text))).setAutoCancel(true).build());
        show(false);
    }

    @Override
    public void onDestroy() {
        if (running == this) {
            running = null;
        }
        awake.release();
        super.onDestroy();
    }
}
