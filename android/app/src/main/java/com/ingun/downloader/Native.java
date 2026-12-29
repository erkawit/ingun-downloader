package com.ingun.downloader;

/** The core, which is written in Rust. See android/jni. */
final class Native {
    static {
        System.loadLibrary("ingun");
    }

    private Native() {
    }

    static native void start(String data, String downloads);

    static native void send(String command);

    static native long offer(String job, boolean known, long ticket);

    static native void withdraw(long id);

    static native String item(long id);

    static native String updateFile();

    static native boolean busy();

    /** Called from threads of the core. */
    static void say(String message) {
        Engine.MAIN.post(() -> Engine.heard(message));
    }

    /** Called from threads of the core. */
    static void answered(long ticket, String state, String token) {
        Engine.MAIN.post(() -> HandoffActivity.answered(ticket, state, token));
    }
}
