package io.github.aminuddinihsan20.aoto;

/** What saving a music file's picture decides, checked with nothing but a JDK: `sh android/test-java.sh`. */
public final class StorageLogicTest {
    private static int failures;

    public static void main(String[] args) {
        Runnable[] tests = {
            StorageLogicTest::the_same_file_keeps_the_same_picture_file,
            StorageLogicTest::another_file_or_a_changed_one_gets_another,
            StorageLogicTest::the_name_is_a_plain_file_name,
            StorageLogicTest::a_large_picture_is_read_smaller_but_never_below_the_side_wanted,
        };
        for (Runnable t : tests) {
            t.run();
        }
        if (failures > 0) {
            System.out.println(failures + " FAILED");
            System.exit(1);
        }
        System.out.println(tests.length + " passed");
    }

    private static void check(boolean ok, String what) {
        if (!ok) {
            failures++;
            System.out.println("FAILED: " + what);
        }
    }

    static void the_same_file_keeps_the_same_picture_file() {
        String a = StorageLogic.coverName("content://tree/primary%3AMusic/document/primary%3AMusic%2Fa.flac", "49000000");
        check(a.equals(StorageLogic.coverName("content://tree/primary%3AMusic/document/primary%3AMusic%2Fa.flac", "49000000")), "the same name again");
    }

    static void another_file_or_a_changed_one_gets_another() {
        String a = StorageLogic.coverName("content://t/a.flac", "100");
        check(!a.equals(StorageLogic.coverName("content://t/b.flac", "100")), "another file");
        check(!a.equals(StorageLogic.coverName("content://t/a.flac", "101")), "the file changed");
    }

    static void the_name_is_a_plain_file_name() {
        for (String size : new String[] {"123", "", null, "../../x", "12 34"}) {
            String name = StorageLogic.coverName("content://t/../../etc/passwd", size);
            check(name.matches("[0-9a-f]+_[0-9]+\\.jpg"), "not a plain name: " + name);
        }
    }

    static void a_large_picture_is_read_smaller_but_never_below_the_side_wanted() {
        check(StorageLogic.sample(600, 600, 600) == 1, "already the size");
        check(StorageLogic.sample(500, 300, 600) == 1, "a small one is left");
        check(StorageLogic.sample(1200, 1200, 600) == 2, "twice the size");
        check(StorageLogic.sample(3000, 3000, 600) == 4, "3000 comes out 750");
        check(StorageLogic.sample(1199, 800, 600) == 1, "just under twice stays whole");
        check(StorageLogic.sample(0, 0, 600) == 1, "unknown bounds");
        for (int w = 1; w <= 8000; w += 137) {
            int by = StorageLogic.sample(w, w / 2, 600);
            check(by >= 1 && (by == 1 || w / by >= 600), w + " shrunk by " + by + " is below the side");
        }
    }
}
