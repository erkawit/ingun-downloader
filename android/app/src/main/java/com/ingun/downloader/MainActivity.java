package com.ingun.downloader;

import android.Manifest;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;

import org.json.JSONException;
import org.json.JSONObject;

import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** The list of downloads and the settings. */
public final class MainActivity extends Page {
    static final String BROWSER = "com.erkawit.ingunbrowser";
    private static final String RELEASES = "https://github.com/erkawit/ingun-downloader/releases/latest";
    private static final Pattern LINK = Pattern.compile("https?://\\S+");
    private String copied = "";

    @Override
    boolean isQuestion() {
        return false;
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        open();
        if (state == null) {
            take(getIntent());
            ask();
        }
    }

    private void ask() {
        String permission = Build.VERSION.SDK_INT >= 33 ? Manifest.permission.POST_NOTIFICATIONS : Build.VERSION.SDK_INT < 29 ? Manifest.permission.WRITE_EXTERNAL_STORAGE : null;
        if (permission != null && checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{permission}, 1);
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        take(intent);
    }

    /** Every link becomes a question, whoever sent it. */
    private void take(Intent intent) {
        // Opened again from the list of recent apps, it is an old one.
        if ((intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) {
            return;
        }
        if (Intent.ACTION_SEND.equals(intent.getAction())) {
            String text = intent.getStringExtra(Intent.EXTRA_TEXT);
            Matcher link = LINK.matcher(text == null ? "" : text);
            if (link.find()) {
                Engine.add(link.group());
            } else {
                Engine.toast(R.string.no_link);
            }
        } else if (Intent.ACTION_VIEW.equals(intent.getAction()) && intent.getData() != null) {
            Engine.add(intent.getData().toString());
        }
    }

    @Override
    public void onWindowFocusChanged(boolean focus) {
        super.onWindowFocusChanged(focus);
        if (!focus || !Engine.setting("clipboard")) {
            return;
        }
        ClipData clip = getSystemService(ClipboardManager.class).getPrimaryClip();
        CharSequence text = clip == null || clip.getItemCount() == 0 ? null : clip.getItemAt(0).getText();
        String url = text == null ? "" : text.toString().trim();
        if (!url.equals(copied) && url.length() < 4096 && LINK.matcher(url).matches()) {
            copied = url;
            try {
                tell(new JSONObject().put("type", "copied").put("url", url).toString());
            } catch (JSONException e) {
                throw new AssertionError(e);
            }
        }
    }

    @Override
    void act(String command, JSONObject more) {
        JSONObject item = more.has("id") ? Engine.item(more.optLong("id")) : null;
        switch (command) {
            case "open" -> {
                if (item != null && !item.optString("uri").isEmpty()) {
                    Uri uri = Uri.parse(item.optString("uri"));
                    start(new Intent(Intent.ACTION_VIEW).setDataAndType(uri, Engine.mime(item.optString("name"))).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION), R.string.cannot_open);
                }
            }
            case "page" -> {
                if (item != null && LINK.matcher(item.optString("page")).matches()) {
                    start(new Intent(Intent.ACTION_VIEW, Uri.parse(item.optString("page"))), R.string.cannot_open);
                }
            }
            case "copy" -> {
                if (item != null) {
                    copied = item.optString("url");
                    getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText(getString(R.string.app_name), copied));
                }
            }
            // The browser asks the user before it changes anything.
            case "browserDefault" -> start(new Intent("com.ingun.browser.DOWNLOADER").setClassName(BROWSER, BROWSER + ".BrowserActivity"), R.string.no_browser);
            case "releases" -> start(new Intent(Intent.ACTION_VIEW, Uri.parse(RELEASES)), R.string.cannot_open);
            case "install" -> Updater.install(this);
            default -> {
            }
        }
    }

    private void start(Intent intent, int missing) {
        try {
            startActivity(intent);
        } catch (ActivityNotFoundException | SecurityException e) {
            Engine.toast(missing);
        }
    }

    @Override
    void leave() {
        moveTaskToBack(true);
    }
}
