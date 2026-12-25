package io.github.aminuddinihsan20.aoto;

import android.app.Activity;
import android.graphics.Color;
import android.os.Handler;
import android.os.Looper;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.JavascriptInterface;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;

import org.json.JSONObject;

/**
 * The Better Lyrics API's Cloudflare Turnstile challenge in a WebView: the API's own
 * challenge page runs, and its widget reports the token. The view is 1 px and unseen
 * while the widget passes by itself. It is shown, in the middle of the screen, only when
 * the widget itself asks for the person (it grows from nothing to its real size, see
 * TurnstileLogic.BRIDGE), never because time passed: shown on a timer, a check that was
 * merely slow put an empty white box over the app. Nothing here solves or forges the
 * challenge.
 */
final class Turnstile {
    private static final String CHALLENGE = "https://lyrics.api.dacubeking.com/challenge";
    private static final String BRIDGE = TurnstileLogic.BRIDGE;

    private final Activity activity;
    private final Storage.Done done;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private WebView web;
    /** What holds the WebView: 1 px and unseen, or a white card round the widget. */
    private FrameLayout card;
    private boolean finished;
    private boolean seen;
    private final Runnable giveUp = () -> finish(false, "timed out waiting for verification");

    private Turnstile(Activity activity, Storage.Done done) {
        this.activity = activity;
        this.done = done;
    }

    /** Run the challenge; `done` gets the token, or why not. Call on the main thread. */
    static void run(Activity activity, Storage.Done done) {
        new Turnstile(activity, done).start();
    }

    private void start() {
        web = new WebView(activity);
        web.setBackgroundColor(Color.TRANSPARENT);
        WebSettings settings = web.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        web.addJavascriptInterface(new Object() {
            @JavascriptInterface
            public void post(final String json) {
                handler.post(() -> message(json));
            }
        }, "Aoto");
        web.setWebViewClient(new WebViewClient() {
            @Override
            public void onPageStarted(WebView view, String url, android.graphics.Bitmap favicon) {
                view.evaluateJavascript(BRIDGE, null);
            }

            @Override
            public void onPageFinished(WebView view, String url) {
                view.evaluateJavascript(BRIDGE, null);
            }

            @Override
            public void onReceivedError(WebView view, android.webkit.WebResourceRequest request, android.webkit.WebResourceError error) {
                // The page itself didn't load (offline, the API down): nothing will come of waiting.
                if (request.isForMainFrame()) {
                    handler.post(() -> finish(false, "couldn't load the verification page"));
                }
            }
        });
        // Attached (a detached WebView doesn't run its page reliably), but out of sight.
        card = new FrameLayout(activity);
        card.addView(web, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        activity.addContentView(card, new FrameLayout.LayoutParams(1, 1, Gravity.TOP | Gravity.START));
        card.setAlpha(0f);
        String page = devPage();
        if (page != null) {
            web.loadDataWithBaseURL("https://localhost/", page, "text/html", "utf-8", null);
        } else {
            web.loadUrl(CHALLENGE);
        }
        handler.postDelayed(giveUp, TurnstileLogic.UNSEEN_GIVE_UP_MS);
    }

    /**
     * A build made for testing only: a page of its own in place of the API's, from
     * `turnstile.html` in the app's folder on the shared storage (Cloudflare's test keys
     * can make the widget ask for the person, which the real one can't be made to do).
     */
    private String devPage() {
        if ((activity.getApplicationInfo().flags & android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) == 0) {
            return null;
        }
        java.io.File file = new java.io.File(activity.getExternalFilesDir(null), "turnstile.html");
        try (java.io.FileInputStream in = new java.io.FileInputStream(file)) {
            java.io.ByteArrayOutputStream out = new java.io.ByteArrayOutputStream();
            byte[] buffer = new byte[8192];
            for (int n = in.read(buffer); n > 0; n = in.read(buffer)) {
                out.write(buffer, 0, n);
            }
            return out.toString("UTF-8");
        } catch (java.io.IOException | RuntimeException e) {
            return null;
        }
    }

    /** Cloudflare wants an interaction: let the person see the widget, and give them time. */
    private void show() {
        if (finished || web == null || seen) {
            return;
        }
        seen = true;
        // The widget is 300 by 65, light or dark as the phone is: a card of its colour just round it.
        boolean night = (activity.getResources().getConfiguration().uiMode & android.content.res.Configuration.UI_MODE_NIGHT_MASK) == android.content.res.Configuration.UI_MODE_NIGHT_YES;
        android.graphics.drawable.GradientDrawable sheet = new android.graphics.drawable.GradientDrawable();
        sheet.setColor(night ? 0xFF232323 : Color.WHITE);
        sheet.setCornerRadius(dp(16));
        card.setBackground(sheet);
        card.setElevation(dp(8));
        card.setLayoutParams(new FrameLayout.LayoutParams(dp(324), dp(92), Gravity.CENTER));
        web.setLayoutParams(new FrameLayout.LayoutParams(dp(300), dp(68), Gravity.CENTER));
        card.setAlpha(1f);
        handler.removeCallbacks(giveUp);
        handler.postDelayed(giveUp, TurnstileLogic.SEEN_GIVE_UP_MS);
    }

    /** The widget is done with the person: out of sight again while the token comes. */
    private void hide() {
        if (finished || web == null || !seen) {
            return;
        }
        seen = false;
        card.setAlpha(0f);
        card.setElevation(0f);
        card.setBackground(null);
        web.setLayoutParams(new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        card.setLayoutParams(new FrameLayout.LayoutParams(1, 1, Gravity.TOP | Gravity.START));
    }

    private int dp(int v) {
        return (int) TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v, activity.getResources().getDisplayMetrics());
    }

    private void message(String json) {
        if (finished) {
            return;
        }
        try {
            JSONObject o = new JSONObject(json);
            String type = o.optString("type");
            String token = o.optString("token");
            // What happened, never the token itself.
            android.util.Log.i("aoto", "lyrics verification: " + type);
            switch (TurnstileLogic.step(type, !token.isEmpty())) {
                case TurnstileLogic.TOKEN:
                    finish(true, token);
                    break;
                case TurnstileLogic.FAIL:
                    finish(false, "turnstile-token".equals(type) ? "empty token" : "challenge " + type.substring("turnstile-".length()) + " " + o.optString("error"));
                    break;
                case TurnstileLogic.RESET:
                    // Expired before use: ask the widget for a fresh one.
                    if (web != null) {
                        web.evaluateJavascript("turnstile.reset()", null);
                    }
                    break;
                case TurnstileLogic.SHOW:
                    show();
                    break;
                case TurnstileLogic.HIDE:
                    hide();
                    break;
                default:
                    break;
            }
        } catch (Exception e) {
            finish(false, "unreadable challenge message");
        }
    }

    private void finish(boolean ok, String text) {
        if (finished) {
            return;
        }
        finished = true;
        handler.removeCallbacksAndMessages(null);
        if (web != null) {
            ViewGroup parent = card == null ? null : (ViewGroup) card.getParent();
            if (parent != null) {
                parent.removeView(card);
            }
            if (card != null) {
                card.removeView(web);
                card = null;
            }
            web.setVisibility(View.GONE);
            web.destroy();
            web = null;
        }
        done.finish(ok, text);
    }
}
