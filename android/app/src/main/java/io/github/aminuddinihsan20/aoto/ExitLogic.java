package io.github.aminuddinihsan20.aoto;

/**
 * Why the app stopped, in words: Android's own record of how the process ended, the
 * changes that made it rebuild the screen, and the short journal the app keeps of its
 * own endings. No Android here, so it is checked with a JDK alone (ExitLogicTest).
 */
final class ExitLogic {
    private ExitLogic() {}

    /** How many of its own notes the app keeps. */
    static final int KEEP = 12;

    /** Android's reason for a process ending (ApplicationExitInfo.getReason), in words. */
    static String reason(int code) {
        switch (code) {
            case 1: return "the app ended itself";
            case 2: return "ended by a signal";
            case 3: return "Android needed the memory";
            case 4: return "crashed (Java)";
            case 5: return "crashed (native)";
            case 6: return "stopped responding";
            case 7: return "failed to start";
            case 8: return "a permission changed";
            case 9: return "used too much of the phone";
            case 10: return "closed by the user";
            case 11: return "the user was stopped";
            case 12: return "something it depends on died";
            case 13: return "ended by the system";
            case 14: return "frozen app ended";
            case 15: return "the app's state changed";
            case 16: return "the app was updated";
            default: return "reason " + code;
        }
    }

    private static final int[] CONFIG_BITS = {
        0x1, 0x2, 0x4, 0x8, 0x10, 0x20, 0x40, 0x80, 0x100, 0x200, 0x400, 0x800, 0x1000, 0x2000, 0x4000, 0x8000,
        0x10000000, 0x40000000, 0x80000000,
    };
    private static final String[] CONFIG_NAMES = {
        "mcc", "mnc", "locale", "touchscreen", "keyboard", "keyboardHidden", "navigation", "orientation", "screenLayout",
        "uiMode", "screenSize", "smallestScreenSize", "density", "layoutDirection", "colorMode", "grammaticalGender",
        "fontWeightAdjustment", "fontScale", "assetsPaths",
    };

    /**
     * The changes in `mask` (Activity.getChangingConfigurations) by the names the manifest
     * uses; a bit with no name here is given as a number, so a new kind still shows.
     */
    static String config(int mask) {
        if (mask == 0) {
            return "none";
        }
        StringBuilder out = new StringBuilder();
        int left = mask;
        for (int i = 0; i < CONFIG_BITS.length; i++) {
            if ((mask & CONFIG_BITS[i]) != 0) {
                out.append(out.length() == 0 ? "" : "|").append(CONFIG_NAMES[i]);
                left &= ~CONFIG_BITS[i];
            }
        }
        if (left != 0) {
            out.append(out.length() == 0 ? "" : "|").append("0x").append(Integer.toHexString(left));
        }
        return out.toString();
    }

    /** The journal with `line` put first, the newest KEEP lines kept. One note is one line. */
    static String append(String journal, String line) {
        StringBuilder out = new StringBuilder(line.replace('\n', ' ').replace('\r', ' '));
        int kept = 1;
        if (journal != null) {
            for (String old : journal.split("\n")) {
                if (kept >= KEEP) {
                    break;
                }
                if (!old.isEmpty()) {
                    out.append('\n').append(old);
                    kept++;
                }
            }
        }
        return out.toString();
    }

    /** What an uncaught exception is noted as: its kind, its message, and where it was thrown. */
    static String thrown(String thread, String kind, String message, String[] frames) {
        StringBuilder out = new StringBuilder("uncaught ").append(kind);
        if (message != null && !message.isEmpty()) {
            out.append(": ").append(message.length() > 200 ? message.substring(0, 200) : message);
        }
        out.append(" on ").append(thread);
        for (int i = 0; i < frames.length && i < 4; i++) {
            out.append(" < ").append(frames[i]);
        }
        return out.toString();
    }

    /**
     * A line of the Rust side's panic file ("seconds, tab, the rest") as its time in ms and
     * its text; null for a line that isn't one.
     */
    static String[] panic(String raw) {
        int tab = raw.indexOf('\t');
        if (tab <= 0) {
            return null;
        }
        try {
            long seconds = Long.parseLong(raw.substring(0, tab));
            return new String[] {Long.toString(seconds * 1000), raw.substring(tab + 1).replace('\t', ' ')};
        } catch (NumberFormatException e) {
            return null;
        }
    }

    /**
     * The threads that can hold the app up: Android's own, which waits for the app's
     * whenever the screen comes or goes, and those the app's thread may wait for.
     */
    private static final java.util.Set<String> STACKS = new java.util.HashSet<>(java.util.Arrays.asList("main", "android_main", "player-background", "audio"));

    /** How much of each stack is kept, from where it stood. */
    static final int FRAMES = 14;

    /**
     * What those threads were doing, from the trace Android keeps of an app that stopped
     * responding (ApplicationExitInfo.getTraceInputStream): the thread and its state, then
     * where it stood, innermost first.
     */
    static java.util.List<String> stacks(Iterable<String> trace) {
        java.util.List<String> out = new java.util.ArrayList<>();
        boolean in = false;
        int kept = 0, more = 0;
        for (String line : trace) {
            boolean head = line.startsWith("\"");
            if (head || line.trim().isEmpty() || line.startsWith("-----")) {
                if (in && more > 0) {
                    out.add("  and " + more + " more");
                }
                in = false;
                kept = 0;
                more = 0;
                int end = head ? line.indexOf('"', 1) : -1;
                if (end > 0 && STACKS.contains(line.substring(1, end))) {
                    in = true;
                    // "name" prio=5 tid=1 Native: the last word is its state, where there is one.
                    String last = line.substring(line.lastIndexOf(' ') + 1);
                    boolean state = end + 1 < line.length() && last.indexOf('=') < 0;
                    out.add(line.substring(1, end) + (state ? ", " + last : ""));
                }
                continue;
            }
            String frame = in ? frame(line.trim()) : null;
            if (frame == null) {
                continue;
            }
            if (kept < FRAMES) {
                out.add("  " + frame);
                kept++;
            } else {
                more++;
            }
        }
        if (in && more > 0) {
            out.add("  and " + more + " more");
        }
        return out;
    }

    /** One line of a stack without what doesn't help: null for one that is no frame. */
    private static String frame(String line) {
        if (line.startsWith("at ")) {
            // The class without its package.
            String call = line.substring(3);
            int args = call.indexOf('(');
            int method = args < 0 ? -1 : call.lastIndexOf('.', args);
            int type = method < 0 ? -1 : call.lastIndexOf('.', method - 1);
            return call.substring(type + 1);
        }
        if (line.startsWith("- ")) {
            return line.substring(2);
        }
        int pc = line.startsWith("native: #") || line.startsWith("#") ? line.indexOf(" pc ") : -1;
        if (pc < 0) {
            return null;
        }
        // "#00 pc 0004c35c  /apex/…/libc.so (syscall+28) (BuildId: …)"
        String[] parts = line.substring(pc + 4).trim().split("\\s+", 2);
        String rest = parts.length > 1 ? parts[1] : "";
        int space = rest.indexOf(' ');
        String file = space < 0 ? rest : rest.substring(0, space);
        file = file.substring(Math.max(file.lastIndexOf('/'), file.lastIndexOf('!')) + 1);
        if (file.equals("libart.so") || file.startsWith("<anonymous")) {
            // How Java runs, not what it runs: the calls themselves follow as "at" lines.
            return null;
        }
        for (String said : rest.split("\\(")) {
            int close = said.indexOf(')');
            String inside = close < 0 ? "" : said.substring(0, close);
            if (inside.indexOf('+') > 0) {
                return file + " " + inside;
            }
        }
        return file + " pc " + parts[0];
    }
}
