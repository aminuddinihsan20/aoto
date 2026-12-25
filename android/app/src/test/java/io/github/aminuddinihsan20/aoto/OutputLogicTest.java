package io.github.aminuddinihsan20.aoto;

import static io.github.aminuddinihsan20.aoto.OutputLogic.BLUETOOTH;
import static io.github.aminuddinihsan20.aoto.OutputLogic.BLUETOOTH_SETTINGS;
import static io.github.aminuddinihsan20.aoto.OutputLogic.EXTERNAL;
import static io.github.aminuddinihsan20.aoto.OutputLogic.HEARING_AID;
import static io.github.aminuddinihsan20.aoto.OutputLogic.OFFER_BLUETOOTH;
import static io.github.aminuddinihsan20.aoto.OutputLogic.OFFER_NOTHING;
import static io.github.aminuddinihsan20.aoto.OutputLogic.OFFER_SWITCHER;
import static io.github.aminuddinihsan20.aoto.OutputLogic.OTHER;
import static io.github.aminuddinihsan20.aoto.OutputLogic.PHONE;
import static io.github.aminuddinihsan20.aoto.OutputLogic.ROUTER;
import static io.github.aminuddinihsan20.aoto.OutputLogic.SETTINGS_PANEL;
import static io.github.aminuddinihsan20.aoto.OutputLogic.SYSTEM_UI;
import static io.github.aminuddinihsan20.aoto.OutputLogic.USB;
import static io.github.aminuddinihsan20.aoto.OutputLogic.WIRED;

import java.util.Arrays;

/**
 * What "Play on" decides, checked with nothing but a JDK: `sh android/test-java.sh`. The
 * device types are AudioDeviceInfo's, by their values.
 */
public final class OutputLogicTest {
    private static final int EARPIECE = 1, SPEAKER = 2, WIRED_HEADSET = 3, WIRED_HEADPHONES = 4, LINE_ANALOG = 5, SCO = 7, A2DP = 8, HDMI = 9,
            USB_DEVICE = 11, DOCK = 13, TELEPHONY = 18, BUS = 21, USB_HEADSET = 22, HEARING_AID_TYPE = 23, REMOTE_SUBMIX = 25, BLE_HEADSET = 26, BLE_SPEAKER = 27,
            BLE_BROADCAST = 30;

    private static int failures;

    public static void main(String[] args) {
        Runnable[] tests = {
            OutputLogicTest::the_outputs_delay_is_androids_figure_or_a_usual_one_for_bluetooth,
            OutputLogicTest::what_a_device_takes_is_read_from_what_android_lists_for_it,
            OutputLogicTest::every_device_type_is_one_of_the_kinds_the_app_names,
            OutputLogicTest::bluetooth_wins_over_a_wire_and_a_wire_over_the_speaker,
            OutputLogicTest::a_hearing_aid_wins_over_everything,
            OutputLogicTest::what_is_not_for_music_is_never_picked,
            OutputLogicTest::with_nothing_to_play_through_nothing_is_picked,
            OutputLogicTest::a_device_keeps_its_own_name,
            OutputLogicTest::the_phones_own_model_is_not_a_devices_name,
            OutputLogicTest::android_14_opens_its_output_switcher_itself,
            OutputLogicTest::android_12_and_13_ask_the_system_ui_then_the_settings_panel,
            OutputLogicTest::android_10_and_11_have_the_settings_panel,
            OutputLogicTest::older_androids_only_have_bluetooth_settings,
            OutputLogicTest::every_android_ends_at_bluetooth_settings,
            OutputLogicTest::the_listener_is_told_what_the_button_opens,
            OutputLogicTest::the_volume_is_counted_from_its_least,
            OutputLogicTest::a_fixed_volume_has_no_steps,
            OutputLogicTest::a_volume_asked_for_stays_within_the_streams_range,
            OutputLogicTest::the_report_is_one_line_a_name_cannot_break,
            OutputLogicTest::music_over_bluetooth_is_a2dp_le_audio_or_a_hearing_aid,
            OutputLogicTest::the_link_a_call_uses_and_a_microphone_are_not_music_over_bluetooth,
            OutputLogicTest::a_bluetooth_output_that_connects_is_news,
            OutputLogicTest::a_device_that_is_not_bluetooth_is_no_news,
            OutputLogicTest::the_devices_there_when_the_app_starts_have_not_just_connected,
            OutputLogicTest::a_device_is_news_once_however_often_android_reports_it,
            OutputLogicTest::headphones_that_went_and_came_back_have_connected_anew,
            OutputLogicTest::the_same_headphones_reported_as_two_devices_connect_once,
            OutputLogicTest::music_may_start_by_itself_with_the_player_there_or_the_app_on_screen,
            OutputLogicTest::music_never_starts_by_itself_during_a_call,
            OutputLogicTest::music_never_starts_by_itself_while_another_app_has_the_sound_for_a_moment,
            OutputLogicTest::music_never_starts_by_itself_away_from_the_screen_without_a_player,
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

    private static void every_device_type_is_one_of_the_kinds_the_app_names() {
        same("speaker", PHONE, OutputLogic.kind(SPEAKER));
        same("earpiece", PHONE, OutputLogic.kind(EARPIECE));
        same("a2dp", BLUETOOTH, OutputLogic.kind(A2DP));
        same("le headset", BLUETOOTH, OutputLogic.kind(BLE_HEADSET));
        same("le speaker", BLUETOOTH, OutputLogic.kind(BLE_SPEAKER));
        same("headphones", WIRED, OutputLogic.kind(WIRED_HEADPHONES));
        same("headset", WIRED, OutputLogic.kind(WIRED_HEADSET));
        same("line", WIRED, OutputLogic.kind(LINE_ANALOG));
        same("usb headset", USB, OutputLogic.kind(USB_HEADSET));
        same("usb device", USB, OutputLogic.kind(USB_DEVICE));
        same("hdmi", EXTERNAL, OutputLogic.kind(HDMI));
        same("dock", EXTERNAL, OutputLogic.kind(DOCK));
        same("hearing aid", HEARING_AID, OutputLogic.kind(HEARING_AID_TYPE));
        same("a car's bus", OTHER, OutputLogic.kind(BUS));
        same("a type from a later Android", OTHER, OutputLogic.kind(99));
    }

    private static void bluetooth_wins_over_a_wire_and_a_wire_over_the_speaker() {
        same("speaker alone", 0, OutputLogic.pick(new int[] {SPEAKER}));
        same("headphones plugged in", 2, OutputLogic.pick(new int[] {EARPIECE, SPEAKER, WIRED_HEADPHONES}));
        same("bluetooth and a wire", 3, OutputLogic.pick(new int[] {EARPIECE, SPEAKER, WIRED_HEADPHONES, A2DP}));
        same("bluetooth listed first", 0, OutputLogic.pick(new int[] {A2DP, SPEAKER, USB_HEADSET}));
        same("usb over hdmi", 1, OutputLogic.pick(new int[] {HDMI, USB_HEADSET, SPEAKER}));
    }

    private static void a_hearing_aid_wins_over_everything() {
        same("hearing aid", 1, OutputLogic.pick(new int[] {A2DP, HEARING_AID_TYPE, SPEAKER}));
    }

    private static void what_is_not_for_music_is_never_picked() {
        same("a call's devices", 2, OutputLogic.pick(new int[] {EARPIECE, TELEPHONY, SPEAKER, SCO, REMOTE_SUBMIX}));
    }

    private static void with_nothing_to_play_through_nothing_is_picked() {
        same("none", -1, OutputLogic.pick(new int[] {}));
        same("only a call's", -1, OutputLogic.pick(new int[] {EARPIECE, TELEPHONY}));
    }

    private static void a_device_keeps_its_own_name() {
        same("bluetooth", "Pixel Buds Pro", OutputLogic.name(BLUETOOTH, "Pixel Buds Pro", "Pixel 8"));
        same("usb", "USB-C to 3.5mm Adapter", OutputLogic.name(USB, " USB-C to 3.5mm Adapter ", "Pixel 8"));
    }

    private static void the_phones_own_model_is_not_a_devices_name() {
        // Android names a device that has no name of its own after the phone.
        same("wired", "", OutputLogic.name(WIRED, "Pixel 8", "Pixel 8"));
        same("bluetooth without a name", "", OutputLogic.name(BLUETOOTH, "Pixel 8", "Pixel 8"));
        same("the phone", "", OutputLogic.name(PHONE, "Pixel 8", "Pixel 8"));
        same("the phone under another name", "", OutputLogic.name(PHONE, "speaker", "Pixel 8"));
        same("no name", "", OutputLogic.name(BLUETOOTH, null, "Pixel 8"));
        same("an empty name", "", OutputLogic.name(BLUETOOTH, "  ", "Pixel 8"));
    }

    private static void android_14_opens_its_output_switcher_itself() {
        same("14", new int[] {ROUTER, BLUETOOTH_SETTINGS}, OutputLogic.switchers(34));
        same("16", new int[] {ROUTER, BLUETOOTH_SETTINGS}, OutputLogic.switchers(36));
    }

    private static void android_12_and_13_ask_the_system_ui_then_the_settings_panel() {
        same("12", new int[] {SYSTEM_UI, SETTINGS_PANEL, BLUETOOTH_SETTINGS}, OutputLogic.switchers(31));
        same("13", new int[] {SYSTEM_UI, SETTINGS_PANEL, BLUETOOTH_SETTINGS}, OutputLogic.switchers(33));
    }

    private static void android_10_and_11_have_the_settings_panel() {
        same("10", new int[] {SETTINGS_PANEL, BLUETOOTH_SETTINGS}, OutputLogic.switchers(29));
        same("11", new int[] {SETTINGS_PANEL, BLUETOOTH_SETTINGS}, OutputLogic.switchers(30));
    }

    private static void older_androids_only_have_bluetooth_settings() {
        same("8", new int[] {BLUETOOTH_SETTINGS}, OutputLogic.switchers(26));
        same("9", new int[] {BLUETOOTH_SETTINGS}, OutputLogic.switchers(28));
    }

    private static void every_android_ends_at_bluetooth_settings() {
        for (int sdk = 26; sdk <= 40; sdk++) {
            int[] ways = OutputLogic.switchers(sdk);
            same("sdk " + sdk, BLUETOOTH_SETTINGS, ways[ways.length - 1]);
        }
    }

    private static void the_listener_is_told_what_the_button_opens() {
        same("the router's", OFFER_SWITCHER, OutputLogic.offer(ROUTER));
        same("the system ui's", OFFER_SWITCHER, OutputLogic.offer(SYSTEM_UI));
        same("the panel", OFFER_SWITCHER, OutputLogic.offer(SETTINGS_PANEL));
        same("bluetooth settings", OFFER_BLUETOOTH, OutputLogic.offer(BLUETOOTH_SETTINGS));
        same("nothing opens", OFFER_NOTHING, OutputLogic.offer(0));
    }

    private static void the_volume_is_counted_from_its_least() {
        same("from zero", new int[] {7, 15}, OutputLogic.steps(7, 0, 15, false));
        same("a stream that starts at one", new int[] {4, 14}, OutputLogic.steps(5, 1, 15, false));
        same("below its least", new int[] {0, 14}, OutputLogic.steps(0, 1, 15, false));
    }

    private static void a_fixed_volume_has_no_steps() {
        same("fixed", new int[] {0, 0}, OutputLogic.steps(15, 0, 15, true));
        same("no range", new int[] {0, 0}, OutputLogic.steps(3, 3, 3, false));
    }

    private static void a_volume_asked_for_stays_within_the_streams_range() {
        same("a step", 8, OutputLogic.index(7, 1, 15));
        same("past the top", 15, OutputLogic.index(40, 1, 15));
        same("below zero", 1, OutputLogic.index(-3, 1, 15));
    }

    private static void the_report_is_one_line_a_name_cannot_break() {
        same("bluetooth", "1\u001fPixel Buds Pro\u001f7\u001f15\u001f1\u001f180\u001f48000\u001f44100,48000\u001f16", OutputLogic.line(BLUETOOTH, "Pixel Buds Pro", 7, 15, OFFER_SWITCHER, 180, 48000, "44100,48000", 16));
        same("a name with the separator", "1\u001fa b c\u001f0\u001f0\u001f2\u001f0\u001f0\u001f\u001f0", OutputLogic.line(BLUETOOTH, "a\u001fb\nc", 0, 0, OFFER_BLUETOOTH, 0, -1, "", 0));
    }

    private static void the_outputs_delay_is_androids_figure_or_a_usual_one_for_bluetooth() {
        same("what Android says, to the nearest 10 ms", 240, OutputLogic.delay(237, BLUETOOTH));
        same("on the speaker too", 60, OutputLogic.delay(62, PHONE));
        same("no figure, over Bluetooth: what a link usually takes", 180, OutputLogic.delay(-1, BLUETOOTH));
        same("no figure, a hearing aid is a Bluetooth link too", 180, OutputLogic.delay(0, HEARING_AID));
        same("no figure, a wire or the speaker: nothing to add", 0, OutputLogic.delay(-1, WIRED));
        same("no figure, the speaker", 0, OutputLogic.delay(0, PHONE));
        same("a figure not to believe is no figure", 180, OutputLogic.delay(5000, BLUETOOTH));
        same("nor for the speaker", 0, OutputLogic.delay(5000, PHONE));
    }

    private static void what_a_device_takes_is_read_from_what_android_lists_for_it() {
        same("16-bit only", 16, OutputLogic.bits(new int[] {2}));
        same("the deepest of several", 24, OutputLogic.bits(new int[] {2, 21}));
        same("float counts as 32", 32, OutputLogic.bits(new int[] {2, 4}));
        same("32-bit integers", 32, OutputLogic.bits(new int[] {22}));
        same("none listed", 0, OutputLogic.bits(new int[] {}));
        same("a compressed format is not a depth", 0, OutputLogic.bits(new int[] {5, 14}));
        same("rates, lowest first", "44100,48000,96000", OutputLogic.rates(new int[] {48000, 96000, 44100}));
        same("none listed", "", OutputLogic.rates(new int[] {}));
        same("no rate twice, no nonsense", "48000", OutputLogic.rates(new int[] {48000, 48000, 0, -1}));
    }

    private static void music_over_bluetooth_is_a2dp_le_audio_or_a_hearing_aid() {
        for (int type : new int[] {A2DP, BLE_HEADSET, BLE_SPEAKER, BLE_BROADCAST, HEARING_AID_TYPE}) {
            same("type " + type, true, OutputLogic.bluetoothMusic(type, true));
        }
    }

    private static void the_link_a_call_uses_and_a_microphone_are_not_music_over_bluetooth() {
        same("sco", false, OutputLogic.bluetoothMusic(SCO, true));
        same("a headset's microphone", false, OutputLogic.bluetoothMusic(A2DP, false));
        same("an le headset's microphone", false, OutputLogic.bluetoothMusic(BLE_HEADSET, false));
        for (int type : new int[] {EARPIECE, SPEAKER, WIRED_HEADSET, WIRED_HEADPHONES, LINE_ANALOG, HDMI, USB_DEVICE, DOCK, TELEPHONY, BUS, USB_HEADSET, REMOTE_SUBMIX, 99}) {
            same("type " + type, false, OutputLogic.bluetoothMusic(type, true));
        }
    }

    private static void a_bluetooth_output_that_connects_is_news() {
        OutputLogic.Connections c = new OutputLogic.Connections();
        same("headphones", true, c.added(41, A2DP, true));
        same("an le speaker", true, c.added(42, BLE_SPEAKER, true));
    }

    private static void a_device_that_is_not_bluetooth_is_no_news() {
        OutputLogic.Connections c = new OutputLogic.Connections();
        same("wired headphones", false, c.added(7, WIRED_HEADPHONES, true));
        same("a usb headset", false, c.added(8, USB_HEADSET, true));
        same("hdmi", false, c.added(9, HDMI, true));
        same("the speaker", false, c.added(2, SPEAKER, true));
        same("a bluetooth microphone", false, c.added(10, A2DP, false));
    }

    private static void the_devices_there_when_the_app_starts_have_not_just_connected() {
        OutputLogic.Connections c = new OutputLogic.Connections();
        c.there(2, SPEAKER, true);
        c.there(41, A2DP, true);
        // Android reports every device that is there as added when it is first asked.
        same("the speaker", false, c.added(2, SPEAKER, true));
        same("the headphones worn at start-up", false, c.added(41, A2DP, true));
        same("a speaker switched on later", true, c.added(42, A2DP, true));
    }

    private static void a_device_is_news_once_however_often_android_reports_it() {
        OutputLogic.Connections c = new OutputLogic.Connections();
        same("first", true, c.added(41, A2DP, true));
        same("again", false, c.added(41, A2DP, true));
    }

    private static void headphones_that_went_and_came_back_have_connected_anew() {
        OutputLogic.Connections c = new OutputLogic.Connections();
        c.there(41, A2DP, true);
        c.removed(41);
        same("back", true, c.added(41, A2DP, true));
        c.removed(41);
        c.removed(41);
        same("and again, under another id", true, c.added(57, A2DP, true));
        c.removed(99);
        same("a device never seen going away changes nothing", false, c.added(57, A2DP, true));
    }

    private static void the_same_headphones_reported_as_two_devices_connect_once() {
        // Headphones with a microphone come as two outputs: one for calls, one for music.
        OutputLogic.Connections c = new OutputLogic.Connections();
        same("the call's", false, c.added(40, SCO, true));
        same("the music's", true, c.added(41, A2DP, true));
    }

    private static void music_may_start_by_itself_with_the_player_there_or_the_app_on_screen() {
        same("the player runs, the app away", true, OutputLogic.mayResume(false, false, true, false));
        same("no player yet, the app on screen", true, OutputLogic.mayResume(false, false, false, true));
        same("both", true, OutputLogic.mayResume(false, false, true, true));
    }

    private static void music_never_starts_by_itself_during_a_call() {
        same("the player runs", false, OutputLogic.mayResume(true, false, true, false));
        same("on screen", false, OutputLogic.mayResume(true, false, true, true));
    }

    private static void music_never_starts_by_itself_while_another_app_has_the_sound_for_a_moment() {
        same("the assistant speaks", false, OutputLogic.mayResume(false, true, true, true));
    }

    private static void music_never_starts_by_itself_away_from_the_screen_without_a_player() {
        // Android lets no player (its notification, the CPU kept awake) start from the background.
        same("last time's song, never played, the app away", false, OutputLogic.mayResume(false, false, false, false));
    }

    private static void same(String what, Object expected, Object actual) {
        boolean equal = expected instanceof int[] ? Arrays.equals((int[]) expected, (int[]) actual) : expected.equals(actual);
        if (!equal) {
            failures++;
            String caller = new Throwable().getStackTrace()[1].getMethodName();
            System.out.println("FAILED " + caller + " (" + what + "): expected " + show(expected) + ", got " + show(actual));
        }
    }

    private static String show(Object value) {
        return value instanceof int[] ? Arrays.toString((int[]) value) : String.valueOf(value);
    }
}
