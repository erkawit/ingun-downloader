package com.erkawit.ingunbrowser;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.util.Base64;
import android.util.Log;
import android.widget.TextView;

import java.nio.charset.StandardCharsets;

/** Hands over a job as IngUn Browser does, and writes the answer to the log. */
public final class BrowserActivity extends Activity {
    private static final String TAG = "standin";

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        TextView text = new TextView(this);
        text.setText("Page");
        setContentView(text);
        if (state == null) {
            take(getIntent());
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        take(intent);
    }

    private void take(Intent intent) {
        String job = intent.getStringExtra("job");
        if (job == null) {
            Log.i(TAG, "action " + intent.getAction());
            return;
        }
        Intent add = new Intent("com.ingun.downloader.ADD").setClassName("com.ingun.downloader", "com.ingun.downloader.HandoffActivity");
        add.putExtra("ingun.job", new String(Base64.decode(job, Base64.DEFAULT), StandardCharsets.UTF_8));
        startActivityForResult(add, 1);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        Log.i(TAG, "answer " + (result == RESULT_OK && data != null ? data.getStringExtra("ingun.answer") : "none"));
    }
}
