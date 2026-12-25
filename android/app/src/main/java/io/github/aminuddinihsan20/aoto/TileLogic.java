package io.github.aminuddinihsan20.aoto;

/**
 * What the Quick Settings tile decides, apart from Android so it can be checked on a
 * desktop (`sh android/test-java.sh`): whether it is lit, what it says under the app's
 * name, and what a tap does. `live`: the player (the service) shows a song, as for the
 * home-screen widgets (WidgetLogic.tap).
 */
final class TileLogic {
    /** Tile's STATE_ values. The third, unavailable, is never used: a tap always has something to do. */
    static final int INACTIVE = 1, ACTIVE = 2;

    private TileLogic() {
    }

    /** Lit while a song plays; not while one is paused, and not with no player to say. */
    static int state(boolean live, boolean playing) {
        return live && playing ? ACTIVE : INACTIVE;
    }

    /** The line under the app's name: the song the player holds, or none (null). */
    static String subtitle(boolean live, String title) {
        return live && title != null && !title.isEmpty() ? title : null;
    }

    /**
     * What a tap does: what a widget's Play button does. With a song showing the player
     * is told to play or pause; without one the app is opened to play, since music is
     * played by the app, which runs in its activity.
     */
    static int tap(boolean live) {
        return WidgetLogic.tap(WidgetLogic.TOGGLE, live);
    }
}
