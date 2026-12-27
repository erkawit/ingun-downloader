package com.ingun.downloader;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.graphics.Color;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.webkit.JavascriptInterface;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.window.OnBackInvokedDispatcher;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.IOException;
import java.util.Locale;
import java.util.Map;

/** A window with the interface, which is the same as on the desktop. */
abstract class Page extends Activity {
    private static final String HOME = "https://ui.ingun.invalid/";
    private static final String POLICY = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'";

    private FrameLayout root;
    private WebView view;
    private boolean ready, front;

    /** Whether only the question shows. */
    abstract boolean isQuestion();

    /** A command that the core leaves to the window. */
    abstract void act(String command, JSONObject more);

    abstract void leave();

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Engine.start(this);
        if (Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::back);
        }
    }

    @SuppressLint({"SetJavaScriptEnabled", "JavascriptInterface"})
    final void open() {
        WebView.setWebContentsDebuggingEnabled(BuildConfig.DEBUG);
        root = new FrameLayout(this);
        view = new WebView(this);
        view.setBackgroundColor(Color.TRANSPARENT);
        view.getSettings().setJavaScriptEnabled(true);
        view.getSettings().setAllowFileAccess(false);
        view.getSettings().setAllowContentAccess(false);
        view.getSettings().setTextZoom(Math.round(100 * getResources().getConfiguration().fontScale));
        view.setWebViewClient(new Client());
        view.addJavascriptInterface(new Host(), "ingunHost");
        root.addView(view);
        if (Build.VERSION.SDK_INT >= 30) {
            getWindow().setDecorFitsSystemWindows(false);
            root.setOnApplyWindowInsetsListener((v, insets) -> {
                android.graphics.Insets i = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(i.left, i.top, i.right, i.bottom);
                return WindowInsets.CONSUMED;
            });
        } else {
            root.setFitsSystemWindows(true);
        }
        setContentView(root);
        color();
        view.loadUrl(HOME + "index.html");
        Engine.attach(this);
    }

    /** The space around the page follows the theme that was chosen in the app. */
    @SuppressWarnings("deprecation")
    final void color() {
        if (root == null || isQuestion()) {
            return;
        }
        boolean dark = Engine.isDark();
        root.setBackgroundColor(dark ? 0xFF0B0E22 : 0xFFF2F1FD);
        if (Build.VERSION.SDK_INT >= 30) {
            int light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            WindowInsetsController bars = getWindow().getInsetsController();
            if (bars != null) {
                bars.setSystemBarsAppearance(dark ? 0 : light, light);
            }
        } else {
            getWindow().getDecorView().setSystemUiVisibility(dark ? 0 : View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR);
        }
    }

    final void tell(String message) {
        if (ready) {
            // JSON may hold two line breaks that a script may not, but only before ES2019.
            view.evaluateJavascript("receive(" + message + ")", null);
        }
    }

    final boolean isInFront() {
        return front;
    }

    private void back() {
        if (view == null) {
            leave();
            return;
        }
        view.evaluateJavascript("back()", done -> {
            if (!"true".equals(done)) {
                leave();
            }
        });
    }

    @Override
    @SuppressWarnings({"deprecation", "MissingSuperCall"})
    @SuppressLint("GestureBackNavigation")
    public void onBackPressed() {
        back();
    }

    @Override
    protected void onResume() {
        super.onResume();
        front = true;
    }

    @Override
    protected void onPause() {
        front = false;
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        Engine.detach(this);
        if (view != null) {
            ready = false;
            root.removeAllViews();
            view.destroy();
            view = null;
        }
        super.onDestroy();
    }

    private final class Host {
        @JavascriptInterface
        public void post(String text) {
            Engine.MAIN.post(() -> heard(text));
        }
    }

    private void heard(String text) {
        if (view == null) {
            return;
        }
        try {
            JSONObject m = new JSONObject(text);
            String command = m.optString("c");
            switch (command) {
                case "ready" -> {
                    ready = true;
                    String lang = Locale.getDefault().getLanguage().equals("th") ? "th" : "en";
                    tell(new JSONObject().put("type", "system").put("os", "android").put("lang", lang).put("only", isQuestion()).toString());
                    Native.send(text);
                }
                case "open", "page", "copy", "browserDefault", "releases", "install" -> act(command, m);
                default -> Native.send(text);
            }
        } catch (JSONException e) {
            throw new AssertionError(e);
        }
    }

    /** Serves the interface out of the app and nothing else. */
    private final class Client extends WebViewClient {
        @Override
        public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest request) {
            return true;
        }

        @Override
        public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest request) {
            String url = request.getUrl().toString();
            String name = url.startsWith(HOME) ? url.substring(HOME.length()) : "";
            String type = switch (name.substring(name.lastIndexOf('.') + 1)) {
                case "html" -> "text/html";
                case "css" -> "text/css";
                case "js" -> "text/javascript";
                case "png" -> "image/png";
                case "woff2" -> "font/woff2";
                default -> "text/plain";
            };
            try {
                return new WebResourceResponse(type, "utf-8", 200, "OK", Map.of("Content-Security-Policy", POLICY), getAssets().open("ui/" + name));
            } catch (IOException e) {
                return new WebResourceResponse("text/plain", "utf-8", 404, "Not Found", Map.of(), null);
            }
        }
    }
}
