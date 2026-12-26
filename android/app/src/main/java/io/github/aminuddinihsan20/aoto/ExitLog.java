package io.github.aminuddinihsan20.aoto;

import android.app.ActivityManager;
import android.app.ApplicationExitInfo;
import android.content.Context;
import android.content.SharedPreferences;
import android.os.Build;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileReader;
import java.io.IOException;
import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Date;
import java.util.List;
import java.util.Locale;

/**
 * Why the app stopped, kept on the phone so it can be read after the fact: the app's own
 * notes of its endings (made the moment before it ends), Android's record of how each of
 * its processes ended, and the Rust side's panics. Nothing leaves the phone unless the
 * listener shares the report themselves.
 */
final class ExitLog {
    private ExitLog() {}

    private static final String PREFS = "aoto.exits";
    private static final String JOURNAL = "journal";

    private static String at(long millis) {
        return new SimpleDateFormat("MM-dd HH:mm:ss", Locale.US).format(new Date(millis));
    }

    /** Note an ending the app knows of, before it happens: written at once, the process may be gone next. */
    static void note(Context context, String what) {
        try {
            SharedPreferences prefs = context.getApplicationContext().getSharedPreferences(PREFS, Context.MODE_PRIVATE);
            String journal = ExitLogic.append(prefs.getString(JOURNAL, ""), at(System.currentTimeMillis()) + " " + what);
            prefs.edit().putString(JOURNAL, journal).commit();
        } catch (RuntimeException ignored) {
            // A note that can't be written must not be what ends the app.
        }
    }

    /** Note every exception nothing caught, then let Android handle it as it would have. */
    static void watch(Context context) {
        final Context app = context.getApplicationContext();
        final Thread.UncaughtExceptionHandler next = Thread.getDefaultUncaughtExceptionHandler();
        Thread.setDefaultUncaughtExceptionHandler((thread, error) -> {
            StackTraceElement[] trace = error.getStackTrace();
            String[] frames = new String[Math.min(trace.length, 4)];
            for (int i = 0; i < frames.length; i++) {
                frames[i] = trace[i].toString();
            }
            note(app, ExitLogic.thrown(thread.getName(), error.getClass().getName(), error.getMessage(), frames));
            if (next != null) {
                next.uncaughtException(thread, error);
            }
        });
    }

    /** Add what Android kept of where the app stood when it stopped responding, if it did. */
    private static boolean trace(ApplicationExitInfo exit, StringBuilder out) {
        List<String> lines = new ArrayList<>();
        try (java.io.InputStream in = exit.getTraceInputStream()) {
            if (in == null) {
                return false;
            }
            BufferedReader reader = new BufferedReader(new java.io.InputStreamReader(in, java.nio.charset.StandardCharsets.UTF_8));
            for (String line = reader.readLine(); line != null; line = reader.readLine()) {
                lines.add(line);
            }
        } catch (IOException e) {
            // What was read of it still helps.
        }
        List<String> stacks = ExitLogic.stacks(lines);
        for (String line : stacks) {
            out.append("    ").append(line).append('\n');
        }
        return !stacks.isEmpty();
    }

    /** The whole report, newest first in each part. */
    static String report(Context context) {
        StringBuilder out = new StringBuilder();
        String version = "?";
        try {
            version = context.getPackageManager().getPackageInfo(context.getPackageName(), 0).versionName;
        } catch (android.content.pm.PackageManager.NameNotFoundException | RuntimeException ignored) {
            // Stated as unknown.
        }
        out.append("Aoto ").append(version).append(" · Android ").append(Build.VERSION.RELEASE).append(" (").append(Build.VERSION.SDK_INT).append(") · ")
                .append(Build.MANUFACTURER).append(' ').append(Build.MODEL).append('\n');

        out.append("As Android recorded it:\n");
        int listed = 0;
        boolean traced = false;
        if (Build.VERSION.SDK_INT >= 30) {
            try {
                ActivityManager manager = (ActivityManager) context.getSystemService(Context.ACTIVITY_SERVICE);
                List<ApplicationExitInfo> exits = manager == null ? new ArrayList<>() : manager.getHistoricalProcessExitReasons(context.getPackageName(), 0, 24);
                for (ApplicationExitInfo exit : exits) {
                    // The app itself only: the web view's helper processes come and go by design.
                    if (!context.getPackageName().equals(exit.getProcessName())) {
                        continue;
                    }
                    out.append("  ").append(at(exit.getTimestamp())).append(' ').append(ExitLogic.reason(exit.getReason()));
                    if (exit.getStatus() != 0) {
                        out.append(" (status ").append(exit.getStatus()).append(')');
                    }
                    out.append(", importance ").append(exit.getImportance());
                    if (exit.getDescription() != null && !exit.getDescription().trim().isEmpty()) {
                        out.append(": ").append(exit.getDescription().replace('\n', ' '));
                    }
                    out.append('\n');
                    // The newest time it stopped responding: where it stood.
                    if (exit.getReason() == ApplicationExitInfo.REASON_ANR && !traced) {
                        traced = trace(exit, out);
                    }
                    listed++;
                }
            } catch (RuntimeException e) {
                out.append("  couldn't be read: ").append(e).append('\n');
                listed++;
            }
        }
        if (listed == 0) {
            out.append("  nothing\n");
        }

        out.append("As the app noted it:\n");
        String journal = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(JOURNAL, "");
        if (journal.isEmpty()) {
            out.append("  nothing\n");
        } else {
            for (String line : journal.split("\n")) {
                out.append("  ").append(line).append('\n');
            }
        }

        out.append("Panics:\n");
        List<String> panics = new ArrayList<>();
        try (BufferedReader in = new BufferedReader(new FileReader(new File(context.getFilesDir(), "panics.txt")))) {
            for (String raw = in.readLine(); raw != null; raw = in.readLine()) {
                String[] panic = ExitLogic.panic(raw);
                if (panic != null) {
                    String text = panic[1].length() > 300 ? panic[1].substring(0, 300) : panic[1];
                    panics.add("  " + at(Long.parseLong(panic[0])) + " " + text);
                }
            }
        } catch (IOException | RuntimeException ignored) {
            // No file: no panics.
        }
        if (panics.isEmpty()) {
            out.append("  nothing\n");
        }
        for (int i = panics.size() - 1; i >= 0 && i >= panics.size() - 10; i--) {
            out.append(panics.get(i)).append('\n');
        }
        return out.toString();
    }
}
