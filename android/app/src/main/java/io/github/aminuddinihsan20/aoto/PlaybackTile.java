package io.github.aminuddinihsan20.aoto;

import android.app.PendingIntent;
import android.content.Intent;
import android.os.Build;
import android.service.quicksettings.Tile;
import android.service.quicksettings.TileService;
import android.util.Log;

/**
 * The Quick Settings tile: plays or pauses without opening the app, and is lit while a
 * song plays. It shows what PlaybackService shows and is told from there, as the
 * home-screen widgets are, and a tap is their Play button: with a song showing the
 * player is told, as by a button of the media session; with none, or in a process
 * Android started for the tile alone, the app is opened to play last time's song. What
 * it shows and what a tap does is decided in TileLogic.
 *
 * Everything here runs on the main thread.
 */
public class PlaybackTile extends TileService {
    private static final String TAG = "aoto";

    /** Whether the player service shows a song, and what it last said of it. */
    private static boolean live, playing;
    private static String title = "";
    /** The tile on screen (the panel is open), if it is. */
    private static PlaybackTile listening;

    /** The service: this song is what plays (or is paused) now. */
    static void show(String song, boolean plays) {
        live = true;
        title = song;
        playing = plays;
        redraw();
    }

    /** No song any more, or no player to show one. */
    static void clear() {
        live = false;
        redraw();
    }

    private static void redraw() {
        if (listening != null) {
            listening.draw();
        }
    }

    @Override
    public void onStartListening() {
        listening = this;
        draw();
    }

    @Override
    public void onStopListening() {
        if (listening == this) {
            listening = null;
        }
    }

    @Override
    public void onClick() {
        // A song is only shown by a player that runs, which only does with the app.
        if (TileLogic.tap(live && MainActivity.appRunning()) == WidgetLogic.COMMAND) {
            PlaybackService.command(AutoLogic.TOGGLE, 0);
        } else if (isLocked()) {
            unlockAndRun(this::openToPlay);
        } else {
            openToPlay();
        }
    }

    /** As a widget's Play with no player to tell: the app opens and plays (MainActivity.playIfAsked). */
    private void openToPlay() {
        Intent open = new Intent(this, MainActivity.class).setAction(NowPlayingWidget.ACTION_PLAY).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            // From Android 14 a tile opens an activity through a PendingIntent only; before
            // that, through an Intent only.
            if (Build.VERSION.SDK_INT >= 34) {
                startActivityAndCollapse(PendingIntent.getActivity(this, 1, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));
            } else {
                startActivityAndCollapse(open);
            }
        } catch (RuntimeException e) {
            Log.w(TAG, "the tile could not open the app", e);
        }
    }

    private void draw() {
        Tile tile = getQsTile();
        if (tile == null) {
            return;
        }
        try {
            tile.setState(TileLogic.state(live, playing));
            if (Build.VERSION.SDK_INT >= 29) {
                tile.setSubtitle(TileLogic.subtitle(live, title));
            }
            tile.updateTile();
        } catch (RuntimeException e) {
            // The panel closed meanwhile: it is drawn again when it opens.
            Log.w(TAG, "tile not drawn", e);
        }
    }
}
