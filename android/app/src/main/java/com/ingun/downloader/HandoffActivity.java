package com.ingun.downloader;

import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Bundle;

import org.json.JSONException;
import org.json.JSONObject;

import java.util.HashMap;
import java.util.Map;

/**
 * Takes one download from IngUn Browser and answers it. The rules are in docs/browser-contract.md.
 * It shows the question over the browser, or nothing if the user allowed the browser to start downloads.
 */
public final class HandoffActivity extends Page {
    private static final String ACTION = "com.ingun.downloader.ADD", JOB = "ingun.job", ANSWER = "ingun.answer";
    private static final int LONGEST = 256 << 10;
    private static final Map<Long, HandoffActivity> waiting = new HashMap<>();
    private static long tickets;

    private long ticket, question;
    private boolean known, silent;

    @Override
    boolean isQuestion() {
        return true;
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        String text = getIntent().getStringExtra(JOB);
        // The caller is only known when it waits for an answer. After the system ended the app, the question is lost.
        if (state != null || !MainActivity.BROWSER.equals(getCallingPackage()) || !ACTION.equals(getIntent().getAction()) || text == null || text.length() > LONGEST) {
            finish();
            return;
        }
        // Another app may carry the browser's name where the browser is not installed. It gets no permission of its own.
        known = getPackageManager().checkSignatures(getPackageName(), MainActivity.BROWSER) == PackageManager.SIGNATURE_MATCH;
        JSONObject job;
        try {
            job = new JSONObject(text);
        } catch (JSONException e) {
            finish();
            return;
        }
        if (!known) {
            job.remove("cookie");
            job.remove("token");
        }
        silent = job.optString("kind").equals("state");
        ticket = ++tickets;
        waiting.put(ticket, this);
        question = Native.offer(job.toString(), known, ticket);
        if (!silent) {
            open();
        }
    }

    /** The core knows how it ended. */
    static void answered(long ticket, String state, String token) {
        HandoffActivity activity = waiting.remove(ticket);
        if (activity == null) {
            return;
        }
        JSONObject answer = new JSONObject();
        try {
            answer.put("v", 1).put("state", state);
            if (!token.isEmpty() && activity.known) {
                answer.put("token", token);
            }
        } catch (JSONException e) {
            throw new AssertionError(e);
        }
        if (state.equals("accepted") && !activity.silent) {
            Engine.toast(R.string.started);
        }
        activity.setResult(RESULT_OK, new Intent().putExtra(ANSWER, answer.toString()));
        activity.finish();
    }

    @Override
    void act(String command, JSONObject more) {
        // The question has no such buttons.
    }

    @Override
    void leave() {
        finish();
    }

    @Override
    protected void onDestroy() {
        // Without an answer the browser goes on by itself.
        if (waiting.remove(ticket) != null) {
            Native.withdraw(question);
        }
        super.onDestroy();
    }
}
