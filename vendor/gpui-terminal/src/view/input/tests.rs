//! Which keystrokes are the view's clipboard chords, on each platform.

use gpui_kit::{Bounds, Keystroke, point, px, size};

use super::{Clipboard, auto_scroll_delta, clipboard_chord, editing_chord};

fn chord(keys: &str, macos: bool) -> Option<Clipboard> {
    clipboard_chord(&Keystroke::parse(keys).expect("a valid keystroke"), macos)
}

fn edit(keys: &str, macos: bool) -> Option<&'static [u8]> {
    editing_chord(&Keystroke::parse(keys).expect("a valid keystroke"), macos)
}

#[test]
fn the_platform_modifier_copies_pastes_and_selects_all_everywhere() {
    for macos in [true, false] {
        assert_eq!(chord("cmd-c", macos), Some(Clipboard::Copy));
        assert_eq!(chord("cmd-v", macos), Some(Clipboard::Paste));
        assert_eq!(chord("cmd-a", macos), Some(Clipboard::SelectAll));
        assert_eq!(chord("cmd-k", macos), None, "the app's, not the view's");
    }
}

#[test]
fn ctrl_shift_c_v_and_a_work_off_macos() {
    assert_eq!(chord("ctrl-shift-c", false), Some(Clipboard::Copy));
    assert_eq!(chord("ctrl-shift-v", false), Some(Clipboard::Paste));
    assert_eq!(chord("ctrl-shift-a", false), Some(Clipboard::SelectAll));
}

#[test]
fn ctrl_c_and_ctrl_shift_c_on_macos_belong_to_the_program() {
    assert_eq!(chord("ctrl-c", false),
               None,
               "Ctrl-C interrupts the program");
    assert_eq!(chord("ctrl-c", true), None);
    assert_eq!(chord("ctrl-shift-c", true), None, "macOS copies with Cmd");
    assert_eq!(chord("ctrl-alt-shift-c", false), None);
}

#[test]
fn auto_scroll_delta_accelerates_outside_viewport_and_stops_inside() {
    let bounds = Bounds::new(point(px(0.), px(20.)), size(px(400.), px(200.)));
    assert_eq!(auto_scroll_delta(px(20.), bounds, 16.), 0);
    assert_eq!(auto_scroll_delta(px(100.), bounds, 16.), 0);
    assert_eq!(auto_scroll_delta(px(220.), bounds, 16.), 0);

    // Above top scrolls up into scrollback (> 0).
    assert_eq!(auto_scroll_delta(px(15.), bounds, 16.), 1);
    assert_eq!(auto_scroll_delta(px(-20.), bounds, 16.), 3);
    assert_eq!(auto_scroll_delta(px(-200.), bounds, 16.), 5);

    // Below bottom scrolls down toward live screen (< 0).
    assert_eq!(auto_scroll_delta(px(225.), bounds, 16.), -1);
    assert_eq!(auto_scroll_delta(px(260.), bounds, 16.), -3);
    assert_eq!(auto_scroll_delta(px(500.), bounds, 16.), -5);
}

#[test]
fn macos_editing_chords_map_word_and_line_navigation_and_deletion() {
    assert_eq!(edit("alt-left", true), Some(&b"\x1bb"[..]));
    assert_eq!(edit("alt-right", true), Some(&b"\x1bf"[..]));
    assert_eq!(edit("alt-backspace", true), Some(&b"\x1b\x7f"[..]));
    assert_eq!(edit("alt-delete", true), Some(&b"\x1bd"[..]));
    assert_eq!(edit("cmd-left", true), Some(&b"\x01"[..]));
    assert_eq!(edit("cmd-right", true), Some(&b"\x05"[..]));
    assert_eq!(edit("cmd-backspace", true), Some(&b"\x15"[..]));
    assert_eq!(edit("cmd-delete", true), Some(&b"\x0b"[..]));

    assert_eq!(edit("alt-shift-left", true), None);
    assert_eq!(edit("ctrl-alt-left", true), None);
    assert_eq!(edit("cmd-alt-left", true), None);
    assert_eq!(edit("cmd-k", true), None);
    assert_eq!(edit("left", true), None);

    assert_eq!(edit("alt-left", false), None);
    assert_eq!(edit("cmd-left", false), None);
}
