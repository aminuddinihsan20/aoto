package io.github.aminuddinihsan20.aoto;

/**
 * What saving a music file's picture decides, with nothing of Android in it (so it is
 * checked with a JDK alone: `sh android/test-java.sh`).
 */
final class StorageLogic {
    private StorageLogic() {}

    /**
     * The file a song's picture is saved as: the same for the same address and size, so a
     * folder looked through again does not save every picture again, and another for a
     * file that changed.
     */
    static String coverName(String uri, String size) {
        // FNV-1a over the address: stable from run to run, unlike Object.hashCode's promise.
        long h = 0xcbf29ce484222325L;
        for (int i = 0; i < uri.length(); i++) {
            h ^= uri.charAt(i);
            h *= 0x100000001b3L;
        }
        String digits = size == null ? "" : size.replaceAll("[^0-9]", "");
        return Long.toHexString(h) + "_" + (digits.isEmpty() ? "0" : digits) + ".jpg";
    }

    /**
     * By how much (a power of two) a picture `width` by `height` is shrunk as it is read,
     * so that its longest side comes out no smaller than `side` and less than twice it. A
     * 3000-pixel scan is not held in memory whole just to be saved small.
     */
    static int sample(int width, int height, int side) {
        int longest = Math.max(width, height);
        int by = 1;
        while (side > 0 && longest / (by * 2) >= side) {
            by *= 2;
        }
        return by;
    }

    /**
     * The document that would hold a music file's lyrics: the same id with `.lrc` in place
     * of its extension. Null for an id with no extension to replace (nothing to look for).
     */
    static String lyricsBeside(String documentId) {
        if (documentId == null) {
            return null;
        }
        int dot = documentId.lastIndexOf('.');
        int slash = Math.max(documentId.lastIndexOf('/'), documentId.lastIndexOf(':'));
        if (dot <= slash + 1 || dot == documentId.length() - 1) {
            return null;
        }
        return documentId.substring(0, dot) + ".lrc";
    }

    /** A text file's bytes as text: UTF-16 when it opens with that mark, else UTF-8. */
    static String decodeText(byte[] bytes) {
        java.nio.charset.Charset charset = java.nio.charset.StandardCharsets.UTF_8;
        int from = 0;
        if (bytes.length >= 2 && (bytes[0] & 0xff) == 0xff && (bytes[1] & 0xff) == 0xfe) {
            charset = java.nio.charset.StandardCharsets.UTF_16LE;
            from = 2;
        } else if (bytes.length >= 2 && (bytes[0] & 0xff) == 0xfe && (bytes[1] & 0xff) == 0xff) {
            charset = java.nio.charset.StandardCharsets.UTF_16BE;
            from = 2;
        } else if (bytes.length >= 3 && (bytes[0] & 0xff) == 0xef && (bytes[1] & 0xff) == 0xbb && (bytes[2] & 0xff) == 0xbf) {
            from = 3;
        }
        return new String(bytes, from, bytes.length - from, charset);
    }
}
