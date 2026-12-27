package com.ingun.downloader;

import android.app.DownloadManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.os.ParcelFileDescriptor;
import android.provider.MediaStore;
import android.util.Log;
import android.webkit.MimeTypeMap;
import android.widget.Toast;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.HashSet;
import java.util.Locale;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** One for the whole process: passes on what the core says and does what only Android can do. */
final class Engine {
    static final Handler MAIN = new Handler(Looper.getMainLooper());
    static final String TAG = "IngUn";
    private static final String RUNNING = "running", ENDED = "ended";

    private static final ExecutorService WORK = Executors.newSingleThreadExecutor();
    private static final Set<Page> pages = new HashSet<>();
    /** Finished files that are on their way to the shared folder, or did not fit there. */
    private static final Set<Long> moving = new HashSet<>();

    private static Context app;
    private static JSONObject settings = new JSONObject();
    /** How many downloads run or wait, and how many files are being saved. */
    static int open, saving;
    static long got, size, speed;

    private Engine() {
    }

    static void start(Context context) {
        if (app != null) {
            return;
        }
        app = context.getApplicationContext();
        NotificationManager notes = app.getSystemService(NotificationManager.class);
        notes.createNotificationChannel(new NotificationChannel(RUNNING, app.getString(R.string.running), NotificationManager.IMPORTANCE_LOW));
        notes.createNotificationChannel(new NotificationChannel(ENDED, app.getString(R.string.ended), NotificationManager.IMPORTANCE_DEFAULT));
        File folder = app.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
        if (folder == null) {
            folder = new File(app.getFilesDir(), "downloads");
        }
        Native.start(new File(app.getFilesDir(), "core").getPath(), folder.getPath());
        send("ready", null);
    }

    static void send(String command, JSONObject more) {
        try {
            Native.send((more == null ? new JSONObject() : more).put("c", command).toString());
        } catch (JSONException e) {
            throw new AssertionError(e);
        }
    }

    static void add(String url) {
        try {
            send("add", new JSONObject().put("urls", url));
        } catch (JSONException e) {
            throw new AssertionError(e);
        }
    }

    static void attach(Page page) {
        pages.add(page);
    }

    static void detach(Page page) {
        pages.remove(page);
    }

    static boolean setting(String key) {
        return settings.optBoolean(key);
    }

    static boolean isDark() {
        String theme = settings.optString("theme");
        int night = app.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        return theme.equals("dark") || !theme.equals("light") && night == Configuration.UI_MODE_NIGHT_YES;
    }

    /** The app's own words in the language that was chosen in it. */
    static Context words() {
        String lang = settings.optString("lang", "auto");
        if (lang.equals("auto")) {
            return app;
        }
        Configuration configuration = new Configuration(app.getResources().getConfiguration());
        configuration.setLocale(Locale.forLanguageTag(lang));
        return app.createConfigurationContext(configuration);
    }

    static void toast(int text) {
        Toast.makeText(app, words().getString(text), Toast.LENGTH_LONG).show();
    }

    /** A message of the core. */
    static void heard(String message) {
        JSONObject m;
        try {
            m = new JSONObject(message);
        } catch (JSONException e) {
            Log.e(TAG, "a message that is not JSON", e);
            return;
        }
        switch (m.optString("type")) {
            case "settings" -> {
                settings = m.optJSONObject("settings");
                pages.forEach(Page::color);
            }
            case "items" -> items(m.optJSONArray("items"));
            case "progress" -> progress(m.optJSONArray("items"));
            case "ended" -> ended(m);
            default -> {
            }
        }
        for (Page page : pages) {
            page.tell(message);
        }
    }

    private static void items(JSONArray items) {
        open = 0;
        for (int i = 0; i < items.length(); i++) {
            JSONObject item = items.optJSONObject(i);
            String state = item.optString("state");
            if (state.equals("active") || state.equals("queued")) {
                open++;
            } else if (state.equals("done") && item.optString("uri").isEmpty() && item.optBoolean("exists")) {
                publish(item.optLong("id"));
            }
        }
        DownloadService.refresh(app);
    }

    private static void progress(JSONArray items) {
        got = size = speed = 0;
        for (int i = 0; i < items.length(); i++) {
            JSONObject item = items.optJSONObject(i);
            speed += item.optLong("speed");
            // Videos only know their share.
            got += item.optLong("size") > 0 ? item.optLong("got") * 1000 / item.optLong("size") : item.optLong("thousandths");
            size += 1000;
        }
        DownloadService.refresh(app);
    }

    // Finished files

    /** Moves a file to the folder where people and other apps look for it. */
    private static void publish(long id) {
        if (!moving.add(id)) {
            return;
        }
        saving++;
        WORK.execute(() -> {
            JSONObject moved = null;
            boolean full = false;
            try {
                JSONObject item = new JSONObject(Native.item(id));
                File file = new File(item.getString("path"));
                Uri uri = Build.VERSION.SDK_INT >= 29 ? share(file) : shareOld(file);
                moved = new JSONObject().put("id", id).put("uri", uri.toString()).put("name", name(uri, file.getName()));
                if (Build.VERSION.SDK_INT >= 29 && !file.delete()) {
                    Log.w(TAG, "a file stays behind");
                }
            } catch (IOException | JSONException | RuntimeException e) {
                Log.e(TAG, "could not save the file", e);
                full = true;
            }
            JSONObject result = moved;
            boolean failed = full;
            MAIN.post(() -> {
                saving--;
                if (result != null) {
                    // It may be loaded again later under the same number.
                    moving.remove(id);
                    send("moved", result);
                }
                if (failed) {
                    toast(R.string.no_space);
                }
                DownloadService.refresh(app);
            });
        });
    }

    static String mime(String name) {
        int dot = name.lastIndexOf('.');
        String type = dot < 0 ? null : MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substring(dot + 1).toLowerCase(Locale.ROOT));
        return type == null ? "application/octet-stream" : type;
    }

    @android.annotation.TargetApi(29)
    private static Uri share(File file) throws IOException {
        ContentResolver resolver = app.getContentResolver();
        ContentValues values = new ContentValues();
        values.put(MediaStore.Downloads.DISPLAY_NAME, file.getName());
        values.put(MediaStore.Downloads.MIME_TYPE, mime(file.getName()));
        values.put(MediaStore.Downloads.IS_PENDING, 1);
        Uri uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values);
        if (uri == null) {
            throw new IOException("no place in Downloads");
        }
        try {
            try (FileInputStream from = new FileInputStream(file); ParcelFileDescriptor to = resolver.openFileDescriptor(uri, "w"); FileOutputStream out = new FileOutputStream(to.getFileDescriptor())) {
                long length = file.length();
                for (long at = 0; at < length; ) {
                    long moved = from.getChannel().transferTo(at, length - at, out.getChannel());
                    if (moved <= 0) {
                        throw new IOException("the file ended early");
                    }
                    at += moved;
                }
                out.getFD().sync();
            }
            values.clear();
            values.put(MediaStore.Downloads.IS_PENDING, 0);
            resolver.update(uri, values, null, null);
            return uri;
        } catch (IOException | RuntimeException e) {
            resolver.delete(uri, null, null);
            throw e;
        }
    }

    /** Before Android 10. Without the permission the file stays in the app's own folder, but can be opened all the same. */
    @SuppressWarnings("deprecation")
    private static Uri shareOld(File file) throws IOException {
        File place = file;
        if (app.checkSelfPermission(android.Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED) {
            File folder = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS);
            folder.mkdirs();
            String name = file.getName();
            int dot = name.lastIndexOf('.') > 0 ? name.lastIndexOf('.') : name.length();
            File free = new File(folder, name);
            for (int i = 1; free.exists(); i++) {
                free = new File(folder, name.substring(0, dot) + " (" + i + ")" + name.substring(dot));
            }
            // Both are on the same storage.
            if (file.renameTo(free)) {
                place = free;
            }
        }
        DownloadManager manager = app.getSystemService(DownloadManager.class);
        long id = manager.addCompletedDownload(place.getName(), place.getName(), true, mime(place.getName()), place.getPath(), Math.max(1, place.length()), false);
        Uri uri = manager.getUriForDownloadedFile(id);
        if (uri == null) {
            throw new IOException("the system does not know the file");
        }
        return uri;
    }

    /** The system may have chosen another name, because the first one was taken. */
    private static String name(Uri uri, String fallback) {
        try (Cursor c = app.getContentResolver().query(uri, new String[]{MediaStore.MediaColumns.DISPLAY_NAME}, null, null, null)) {
            return c != null && c.moveToFirst() && c.getString(0) != null ? c.getString(0) : fallback;
        } catch (RuntimeException e) {
            return fallback;
        }
    }

    static JSONObject item(long id) {
        try {
            return new JSONObject(Native.item(id));
        } catch (JSONException e) {
            return null;
        }
    }

    // Notifications

    static Notification.Builder note(boolean running) {
        Intent open = new Intent(app, MainActivity.class).setAction(Intent.ACTION_MAIN);
        return new Notification.Builder(app, running ? RUNNING : ENDED)
                .setSmallIcon(R.drawable.note)
                .setColor(app.getColor(R.color.accent))
                .setContentIntent(PendingIntent.getActivity(app, 0, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));
    }

    static void show(int id, Notification note) {
        // Without the permission the system drops it.
        app.getSystemService(NotificationManager.class).notify(id, note);
    }

    private static void ended(JSONObject m) {
        if (!setting("notify") || pages.stream().anyMatch(Page::isInFront)) {
            return;
        }
        String title = words().getString(m.optBoolean("ok") ? R.string.done : R.string.failed);
        show(100 + (int) m.optLong("id"), note(false).setContentTitle(title).setContentText(m.optString("name")).setAutoCancel(true).build());
    }
}
