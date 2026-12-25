package io.github.aminuddinihsan20.aoto;

/**
 * What the lyrics verification (Turnstile.java) does with each thing its page says, and
 * how long it waits. No Android here, so it is checked with a JDK alone (TurnstileLogicTest).
 */
final class TurnstileLogic {
    private TurnstileLogic() {}

    /**
     * How long an unseen check may take before it is given up, and how long the listener
     * has once the widget asked for them and is shown.
     */
    static final long UNSEEN_GIVE_UP_MS = 45_000, SEEN_GIVE_UP_MS = 120_000;

    /** The widget is this tall (CSS px) or more only when it wants an interaction; unseen, it is 0. */
    static final int SHOWN_FROM_PX = 20;

    static final int IGNORE = 0, TOKEN = 1, FAIL = 2, RESET = 3, SHOW = 4, HIDE = 5;

    /**
     * Runs in the page: passes its messages on, and says when the widget grows from nothing
     * to its real size (it wants an interaction) or shrinks back. The widget's frame is in a
     * closed shadow root, so its container's height is what can be measured: 0 while the
     * check passes by itself, about 65 px when Cloudflare wants the person to act.
     */
    static final String BRIDGE =
            "(function(){if(window.__aoto)return;window.__aoto=true;"
                    + "window.addEventListener('message',function(e){"
                    + "if(e.data&&typeof e.data.type==='string'&&e.data.type.indexOf('turnstile-')===0){"
                    + "Aoto.post(JSON.stringify(e.data));}});"
                    + "var shown=false;setInterval(function(){"
                    + "var c=document.querySelector('.cf-turnstile');if(!c)return;"
                    + "var on=c.getBoundingClientRect().height>=" + SHOWN_FROM_PX + ";"
                    + "if(on!==shown){shown=on;Aoto.post(JSON.stringify({type:on?'turnstile-interactive':'turnstile-quiet'}));}"
                    + "},250);})();";

    /** What to do when the page says `type` (a token came with it or not). */
    static int step(String type, boolean hasToken) {
        if (type == null) {
            return IGNORE;
        }
        switch (type) {
            case "turnstile-token":
                return hasToken ? TOKEN : FAIL;
            case "turnstile-error":
            case "turnstile-timeout":
                return FAIL;
            case "turnstile-expired":
                return RESET;
            case "turnstile-interactive":
                return SHOW;
            case "turnstile-quiet":
                return HIDE;
            default:
                return IGNORE;
        }
    }
}
