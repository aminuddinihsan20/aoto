package io.github.aminuddinihsan20.aoto;

import static io.github.aminuddinihsan20.aoto.TileLogic.ACTIVE;
import static io.github.aminuddinihsan20.aoto.TileLogic.INACTIVE;

/** The Quick Settings tile's decisions, checked with nothing but a JDK: `sh android/test-java.sh`. */
public final class TileLogicTest {
    private static int failures;

    public static void main(String[] args) {
        Runnable[] tests = {
            TileLogicTest::the_tile_is_lit_while_a_song_plays,
            TileLogicTest::a_paused_song_leaves_it_unlit,
            TileLogicTest::with_no_player_it_is_unlit_whatever_was_last_said,
            TileLogicTest::it_can_always_be_tapped,
            TileLogicTest::the_song_is_named_under_the_apps_name,
            TileLogicTest::with_no_player_no_song_is_named,
            TileLogicTest::a_song_without_a_title_is_not_named,
            TileLogicTest::a_tap_tells_the_player_or_opens_the_app_to_play_as_a_widgets_play_does,
        };
        int failedTests = 0;
        for (Runnable test : tests) {
            int before = failures;
            test.run();
            if (failures > before) {
                failedTests++;
            }
        }
        System.out.println((tests.length - failedTests) + " passed, " + failedTests + " failed");
        if (failedTests > 0) {
            System.exit(1);
        }
    }

    private static void same(String what, Object expected, Object actual) {
        boolean equal = expected == null ? actual == null : expected.equals(actual);
        if (!equal) {
            failures++;
            String caller = new Throwable().getStackTrace()[1].getMethodName();
            System.out.println("FAILED " + caller + " (" + what + "): expected " + expected + ", got " + actual);
        }
    }

    private static void the_tile_is_lit_while_a_song_plays() {
        same("playing", ACTIVE, TileLogic.state(true, true));
    }

    private static void a_paused_song_leaves_it_unlit() {
        same("paused", INACTIVE, TileLogic.state(true, false));
    }

    private static void with_no_player_it_is_unlit_whatever_was_last_said() {
        same("nothing loaded", INACTIVE, TileLogic.state(false, false));
        same("a player that is gone", INACTIVE, TileLogic.state(false, true));
    }

    private static void it_can_always_be_tapped() {
        // Android's "unavailable" (0) greys a tile out and takes no tap; a tap here always
        // has something to do, if only to open the app.
        for (boolean live : new boolean[] {false, true}) {
            for (boolean playing : new boolean[] {false, true}) {
                same("live " + live + ", playing " + playing, true, TileLogic.state(live, playing) != 0);
            }
        }
        same("Tile.STATE_INACTIVE", 1, INACTIVE);
        same("Tile.STATE_ACTIVE", 2, ACTIVE);
    }

    private static void the_song_is_named_under_the_apps_name() {
        same("playing", "Blue in Green", TileLogic.subtitle(true, "Blue in Green"));
    }

    private static void with_no_player_no_song_is_named() {
        same("a player that is gone", null, TileLogic.subtitle(false, "Blue in Green"));
    }

    private static void a_song_without_a_title_is_not_named() {
        same("empty", null, TileLogic.subtitle(true, ""));
        same("none", null, TileLogic.subtitle(true, null));
    }

    private static void a_tap_tells_the_player_or_opens_the_app_to_play_as_a_widgets_play_does() {
        same("a song showing", WidgetLogic.COMMAND, TileLogic.tap(true));
        same("no player", WidgetLogic.OPEN_AND_PLAY, TileLogic.tap(false));
        for (boolean live : new boolean[] {false, true}) {
            same("the widgets' own answer, live " + live, WidgetLogic.tap(WidgetLogic.TOGGLE, live), TileLogic.tap(live));
        }
    }
}
