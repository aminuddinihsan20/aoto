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
            StorageLogicTest::the_lyrics_file_is_the_song_with_lrc_for_its_extension,
            StorageLogicTest::a_lyrics_file_is_read_as_utf8_or_utf16,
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

    static void the_lyrics_file_is_the_song_with_lrc_for_its_extension() {
        check("primary:Music/hi-ress/Dear God.lrc".equals(StorageLogic.lyricsBeside("primary:Music/hi-ress/Dear God.flac")), "a flac");
        check("primary:Music/a.b/01. Song.lrc".equals(StorageLogic.lyricsBeside("primary:Music/a.b/01. Song.mp3")), "dots in the name and the folder");
        check("1A2B-3C4D:song.lrc".equals(StorageLogic.lyricsBeside("1A2B-3C4D:song.m4a")), "at a card's root");
        check(StorageLogic.lyricsBeside("primary:Music/a.b/noextension") == null, "no extension: only the folder has a dot");
        check(StorageLogic.lyricsBeside("primary:Music/.hidden") == null, "a name that is only an extension");
        check(StorageLogic.lyricsBeside("primary:Music/song.") == null && StorageLogic.lyricsBeside(null) == null, "nothing to replace");
    }

    static void a_lyrics_file_is_read_as_utf8_or_utf16() throws RuntimeException {
        String text = "[00:01.00]\u3053\u3093\u306b\u3061\u306f";
        java.nio.charset.Charset utf8 = java.nio.charset.StandardCharsets.UTF_8;
        check(text.equals(StorageLogic.decodeText(text.getBytes(utf8))), "plain UTF-8");
        byte[] marked = ("\ufeff" + text).getBytes(utf8);
        check(text.equals(StorageLogic.decodeText(marked)), "UTF-8 with its mark");
        byte[] le = ("\ufeff" + text).getBytes(java.nio.charset.StandardCharsets.UTF_16LE);
        check(text.equals(StorageLogic.decodeText(le)), "UTF-16, little end first");
        byte[] be = ("\ufeff" + text).getBytes(java.nio.charset.StandardCharsets.UTF_16BE);
        check(text.equals(StorageLogic.decodeText(be)), "UTF-16, big end first");
        check("".equals(StorageLogic.decodeText(new byte[0])), "an empty file");
    }
}
