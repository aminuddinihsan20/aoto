package io.github.aminuddinihsan20.aoto;

/** What the lyrics verification does with its page's messages, checked with nothing but a JDK: `sh android/test-java.sh`. */
public final class TurnstileLogicTest {
    private static int failures;

    public static void main(String[] args) {
        Runnable[] tests = {
            TurnstileLogicTest::the_widget_is_shown_only_when_it_asks_for_the_person,
            TurnstileLogicTest::a_token_ends_it_and_an_empty_one_fails,
            TurnstileLogicTest::errors_fail_and_an_expired_token_is_asked_for_again,
            TurnstileLogicTest::anything_else_the_page_says_is_ignored,
            TurnstileLogicTest::the_page_script_watches_the_widgets_height,
            TurnstileLogicTest::an_unseen_check_is_given_up_sooner_than_one_the_person_is_doing,
        };
        for (Runnable t : tests) {
            t.run();
        }
        System.out.println((tests.length - failures) + " passed, " + failures + " failed");
        if (failures > 0) {
            System.exit(1);
        }
    }

    private static void check(boolean ok, String what) {
        if (!ok) {
            failures++;
            System.out.println("FAILED " + what);
        }
    }

    private static void the_widget_is_shown_only_when_it_asks_for_the_person() {
        check(TurnstileLogic.step("turnstile-interactive", false) == TurnstileLogic.SHOW, "interactive shows it");
        check(TurnstileLogic.step("turnstile-quiet", false) == TurnstileLogic.HIDE, "quiet hides it again");
    }

    private static void a_token_ends_it_and_an_empty_one_fails() {
        check(TurnstileLogic.step("turnstile-token", true) == TurnstileLogic.TOKEN, "a token");
        check(TurnstileLogic.step("turnstile-token", false) == TurnstileLogic.FAIL, "an empty token");
    }

    private static void errors_fail_and_an_expired_token_is_asked_for_again() {
        check(TurnstileLogic.step("turnstile-error", false) == TurnstileLogic.FAIL, "error");
        check(TurnstileLogic.step("turnstile-timeout", false) == TurnstileLogic.FAIL, "timeout");
        check(TurnstileLogic.step("turnstile-expired", false) == TurnstileLogic.RESET, "expired");
    }

    private static void anything_else_the_page_says_is_ignored() {
        check(TurnstileLogic.step("turnstile-something-new", false) == TurnstileLogic.IGNORE, "unknown");
        check(TurnstileLogic.step("", false) == TurnstileLogic.IGNORE, "empty");
        check(TurnstileLogic.step(null, false) == TurnstileLogic.IGNORE, "none");
    }

    private static void the_page_script_watches_the_widgets_height() {
        String js = TurnstileLogic.BRIDGE;
        check(js.contains(".cf-turnstile") && js.contains("getBoundingClientRect().height>=" + TurnstileLogic.SHOWN_FROM_PX), "it measures the widget");
        check(js.contains("turnstile-interactive") && js.contains("turnstile-quiet"), "and says both ways");
        check(js.contains("window.__aoto"), "once per page");
    }

    private static void an_unseen_check_is_given_up_sooner_than_one_the_person_is_doing() {
        check(TurnstileLogic.UNSEEN_GIVE_UP_MS < TurnstileLogic.SEEN_GIVE_UP_MS, "unseen is shorter");
        check(TurnstileLogic.SEEN_GIVE_UP_MS <= 125_000, "the app waits 130 s for the answer");
    }
}
