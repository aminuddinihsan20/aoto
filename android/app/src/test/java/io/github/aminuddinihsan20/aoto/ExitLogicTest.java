package io.github.aminuddinihsan20.aoto;

/** How the app's endings are put in words, checked with nothing but a JDK: `sh android/test-java.sh`. */
public final class ExitLogicTest {
    private static int failures;

    public static void main(String[] args) {
        Runnable[] tests = {
            ExitLogicTest::androids_reasons_are_said_in_words_and_an_unknown_one_by_number,
            ExitLogicTest::config_changes_are_named_as_the_manifest_names_them,
            ExitLogicTest::a_change_with_no_name_still_shows,
            ExitLogicTest::the_journal_keeps_the_newest_notes_first,
            ExitLogicTest::a_note_is_one_line,
            ExitLogicTest::an_uncaught_exception_says_what_and_where,
            ExitLogicTest::a_panic_line_gives_its_time_and_text,
            ExitLogicTest::a_trace_is_cut_to_the_threads_that_can_hold_the_app_up,
            ExitLogicTest::a_long_stack_is_cut_and_says_so,
            ExitLogicTest::a_trace_without_those_threads_says_nothing,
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

    private static void androids_reasons_are_said_in_words_and_an_unknown_one_by_number() {
        check(ExitLogic.reason(3).equals("Android needed the memory"), "low memory");
        check(ExitLogic.reason(5).equals("crashed (native)"), "native crash");
        check(ExitLogic.reason(6).equals("stopped responding"), "ANR");
        check(ExitLogic.reason(10).equals("closed by the user"), "user requested");
        check(ExitLogic.reason(99).equals("reason 99"), "unknown: " + ExitLogic.reason(99));
    }

    private static void config_changes_are_named_as_the_manifest_names_them() {
        check(ExitLogic.config(0).equals("none"), "none");
        check(ExitLogic.config(0x80).equals("orientation"), "orientation");
        check(ExitLogic.config(0x80 | 0x400).equals("orientation|screenSize"), "two: " + ExitLogic.config(0x480));
        check(ExitLogic.config(0x40000000).equals("fontScale"), "fontScale");
        check(ExitLogic.config(0x80000000).equals("assetsPaths"), "assetsPaths: " + ExitLogic.config(0x80000000));
    }

    private static void a_change_with_no_name_still_shows() {
        check(ExitLogic.config(0x20000000).equals("0x20000000"), "alone: " + ExitLogic.config(0x20000000));
        check(ExitLogic.config(0x200 | 0x20000).equals("uiMode|0x20000"), "with a named one: " + ExitLogic.config(0x20200));
    }

    private static void the_journal_keeps_the_newest_notes_first() {
        String journal = null;
        for (int i = 1; i <= ExitLogic.KEEP + 5; i++) {
            journal = ExitLogic.append(journal, "note " + i);
        }
        String[] lines = journal.split("\n");
        check(lines.length == ExitLogic.KEEP, "kept " + lines.length);
        check(lines[0].equals("note " + (ExitLogic.KEEP + 5)), "newest first: " + lines[0]);
        check(lines[lines.length - 1].equals("note 6"), "oldest kept: " + lines[lines.length - 1]);
        check(ExitLogic.append("", "only").equals("only"), "an empty journal");
    }

    private static void a_note_is_one_line() {
        check(ExitLogic.append("old", "two\nlines").equals("two lines\nold"), ExitLogic.append("old", "two\nlines"));
    }

    private static void an_uncaught_exception_says_what_and_where() {
        String note = ExitLogic.thrown("main", "java.lang.IllegalStateException", "boom", new String[] {"A.a(A.java:1)", "B.b(B.java:2)", "C", "D", "E"});
        check(note.equals("uncaught java.lang.IllegalStateException: boom on main < A.a(A.java:1) < B.b(B.java:2) < C < D"), note);
        check(ExitLogic.thrown("t", "X", null, new String[0]).equals("uncaught X on t"), "no message, no frames");
    }

    private static void a_panic_line_gives_its_time_and_text() {
        String[] p = ExitLogic.panic("1765792000\tmain\tindex out of bounds");
        check(p != null && p[0].equals("1765792000000") && p[1].equals("main index out of bounds"), "a panic line");
        check(ExitLogic.panic("not one") == null, "no tab");
        check(ExitLogic.panic("soon\ttext") == null, "no time");
    }

    /** A trace as Android writes one: a header, then a block a thread, a blank line between. */
    private static final String TRACE = "Subject: Input dispatching timed out\n\n----- pid 4738 at 2026-12-26 02:41:56 -----\nCmd line: aoto\n\n"
            + "\"main\" prio=5 tid=1 Native\n  | group=\"main\" sCount=1 ucsCount=0\n  | held mutexes=\n"
            + "  native: #00 pc 0004c35c  /apex/com.android.runtime/lib64/bionic/libc.so (syscall+28) (BuildId: aa)\n"
            + "  native: #01 pc 00051a90  /data/app/~~x==/base.apk!libaoto_android.so (offset 0x1c000) (???) (BuildId: bb)\n"
            + "  native: #02 pc 0037a1b0  /apex/com.android.art/lib64/libart.so (bool art::interpreter::DoCall<false>+2688) (BuildId: cc)\n"
            + "  native: #03 pc 001e37a4  <anonymous:6ea7b54000> (???)\n"
            + "  at com.google.androidgamesdk.GameActivity.onSurfaceDestroyedNative(Native method)\n"
            + "  - waiting on <0x0b> (a java.lang.Object)\n\n"
            + "\"Signal Catcher\" daemon prio=10 tid=6 Runnable\n  native: #00 pc 1  libart.so (x+1)\n\n"
            + "\"android_main\" prio=5 tid=20 Native\n  | sysTid=4760\n  native: #00 pc 2  libc.so (__ioctl+8)\n\n"
            + "\"player-background\" sysTid=4790\n    #00 pc 3  libc.so (nanosleep+8)\n\n----- end 4738 -----\n";

    private static java.util.List<String> stacks(String trace) {
        return ExitLogic.stacks(java.util.Arrays.asList(trace.split("\n", -1)));
    }

    private static void a_trace_is_cut_to_the_threads_that_can_hold_the_app_up() {
        java.util.List<String> got = stacks(TRACE);
        java.util.List<String> want = java.util.Arrays.asList(
                "main, Native",
                "  libc.so syscall+28",
                "  libaoto_android.so pc 00051a90",
                "  GameActivity.onSurfaceDestroyedNative(Native method)",
                "  waiting on <0x0b> (a java.lang.Object)",
                "android_main, Native",
                "  libc.so __ioctl+8",
                "player-background",
                "  libc.so nanosleep+8");
        check(got.equals(want), "stacks: " + got);
    }

    private static void a_long_stack_is_cut_and_says_so() {
        StringBuilder trace = new StringBuilder("\"main\" prio=5 tid=1 Runnable\n");
        for (int i = 0; i < ExitLogic.FRAMES + 3; i++) {
            trace.append("  at a.B.c").append(i).append("(B.java:1)\n");
        }
        java.util.List<String> got = stacks(trace.toString());
        check(got.size() == ExitLogic.FRAMES + 2, "size: " + got.size());
        check(got.get(got.size() - 1).equals("  and 3 more"), "last: " + got.get(got.size() - 1));
    }

    private static void a_trace_without_those_threads_says_nothing() {
        check(stacks("").isEmpty(), "empty");
        check(stacks("\"Signal Catcher\" daemon prio=10 tid=6 Runnable\n  at a.B.c(B.java:1)\n").isEmpty(), "others only");
    }
}
