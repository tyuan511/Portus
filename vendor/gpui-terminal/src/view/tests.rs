//! The view on GPUI's headless test platform: the pump, layout and input.

use std::sync::Arc;

use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext, px};
use parking_lot::Mutex;

use super::*;
use crate::{
    Error, ExitReport, GridSize, Result, TerminalBuilder, TerminalEvent, TerminalSink, Transport,
};

#[derive(Default)]
struct Log {
    written: Vec<u8>,
    sizes:   Vec<GridSize>,
}

pub(super) struct FakeTransport {
    log: Arc<Mutex<Log>>,
}

impl Transport for FakeTransport {
    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.log.lock().written.extend_from_slice(bytes);
        Ok(())
    }

    fn resize(&mut self, size: GridSize) -> Result<()> {
        self.log.lock().sizes.push(size);
        Ok(())
    }

    fn terminate(&mut self) -> Result<()> {
        Ok(())
    }
}

pub(super) struct Harness {
    pub(super) view: Entity<TerminalView<FakeTransport>>,
    sink: TerminalSink,
    log:  Arc<Mutex<Log>>,
}

pub(super) fn harness(cx: &mut TestAppContext) -> (Harness, VisualTestContext) {
    cx.update(gpui_kit::init);
    let log = Arc::new(Mutex::new(Log::default()));
    let mut sink = None;
    let terminal = TerminalBuilder::new().connect(|handed| {
                       sink = Some(handed);
                       Ok::<_, Error>(FakeTransport { log: Arc::clone(&log), })
                   })
                   .expect("a fake transport connects");
    let style = TerminalStyle::new("Menlo", px(13.));
    let window = cx.add_window(|_, cx| TerminalView::new(terminal, style, cx));
    let view = window.root(cx).expect("the window's root is the view");
    let cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    (Harness { view,
               sink: sink.expect("connect hands the transport a sink"),
               log },
     cx)
}

/// Events the view emitted, collected as they arrive.
fn record_events(view: &Entity<TerminalView<FakeTransport>>, cx: &mut VisualTestContext)
                 -> (Arc<Mutex<Vec<TerminalEvent>>>, gpui_kit::Subscription) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&events);
    let subscription =
        cx.update(|_, cx| cx.subscribe(view, move |_, event, _| seen.lock().push(event.clone())));
    (events, subscription)
}

#[gpui_kit::test]
fn the_view_sizes_the_terminal_to_its_bounds(cx: &mut TestAppContext) {
    let (harness, cx) = harness(cx);

    let size = harness.view
                      .read_with(&cx, |view, _| view.terminal().size());

    assert_eq!(harness.log.lock().sizes.last(),
               Some(&size),
               "the transport is told the size the grid now has");
}

#[gpui_kit::test]
fn output_from_the_transport_reaches_the_host_as_events(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    let (events, _subscription) = record_events(&harness.view, &mut cx);

    harness.sink.output(b"\x1b]0;my session\x07");
    harness.sink.exited(ExitReport::new(Some(0)));
    cx.run_until_parked();

    let events = events.lock();
    assert!(events.iter()
                  .any(|event| matches!(event, TerminalEvent::Title(title) if title == "my session")),
            "{events:?}");
    let exits = events.iter()
                      .filter(|event| matches!(event, TerminalEvent::Exited(_)))
                      .count();
    assert_eq!(exits, 1, "{events:?}");
}

#[gpui_kit::test]
fn typing_in_the_focused_view_writes_to_the_transport(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    cx.update(|window, cx| harness.view.focus_handle(cx).focus(window, cx));

    cx.simulate_keystrokes("l s enter");

    assert_eq!(harness.log.lock().written, b"ls\r");
}

#[gpui_kit::test]
fn large_bracketed_paste_precedes_the_next_keystroke(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    harness.sink.output(b"\x1b[?2004h");
    let text = "x".repeat(4096);
    cx.update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.clone())));
    // Deliver both events before giving the executor a chance to run the writer.
    harness.view.update(&mut cx, |view, cx| {
        view.paste_clipboard(cx);
        assert!(view.handle_key(&gpui_kit::Keystroke::parse("enter").unwrap(), cx));
    });
    cx.run_until_parked();
    let expected = format!("\x1b[200~{text}\x1b[201~\r");
    assert_eq!(harness.log.lock().written, expected.as_bytes());
}

/// Scrolls the wheel over the view, `lines` up (negative: down).
fn wheel(cx: &mut VisualTestContext, lines: f32) {
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, point};
    cx.simulate_event(ScrollWheelEvent { position: point(px(40.), px(40.)),
                                         delta: ScrollDelta::Lines(point(0., lines)),
                                         ..Default::default() });
    cx.run_until_parked();
}

fn top_row(harness: &Harness, cx: &mut VisualTestContext) -> String {
    harness.view.read_with(cx, |view, _| {
                    view.terminal().with_grid(|grid| grid.row_text(0))
                })
}

#[gpui_kit::test]
fn the_wheel_scrolls_the_scrollback_and_typing_returns_to_the_live_screen(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    for line in 0..200 {
        harness.sink.output(format!("line {line}\r\n").as_bytes());
    }
    cx.run_until_parked();
    cx.update(|window, cx| harness.view.focus_handle(cx).focus(window, cx));
    let live = top_row(&harness, &mut cx);

    wheel(&mut cx, 3.);
    let scrolled = top_row(&harness, &mut cx);
    assert_ne!(scrolled, live, "the view moved back into the scrollback");
    assert!(harness.log.lock().written.is_empty(),
            "no wheel report to a program that didn't ask for the mouse");

    cx.simulate_keystrokes("a");
    assert_eq!(top_row(&harness, &mut cx),
               live,
               "typing returns to the live screen");
    assert_eq!(harness.log.lock().written, b"a");
}

#[gpui_kit::test]
fn a_mouse_aware_program_gets_the_wheel_instead(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    for line in 0..200 {
        harness.sink.output(format!("line {line}\r\n").as_bytes());
    }
    // SGR mouse reporting on, any-event tracking.
    harness.sink.output(b"\x1b[?1000h\x1b[?1006h");
    cx.run_until_parked();
    let live = top_row(&harness, &mut cx);

    wheel(&mut cx, 3.);
    assert_eq!(top_row(&harness, &mut cx), live, "the view stays put");
    assert!(!harness.log.lock().written.is_empty(),
            "the program got a wheel report");
}

/// Scrolls a trackpad's `pixels` over the view, up (negative: down).
fn swipe(cx: &mut VisualTestContext, pixels: f32) {
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, point};
    cx.simulate_event(ScrollWheelEvent { position: point(px(40.), px(40.)),
                                         delta: ScrollDelta::Pixels(point(px(0.), px(pixels))),
                                         ..Default::default() });
    cx.run_until_parked();
}

fn display_offset(harness: &Harness, cx: &mut VisualTestContext) -> usize {
    harness.view.read_with(cx, |view, _| {
                    view.terminal().with_grid(|grid| grid.display_offset())
                })
}

/// A trackpad's small steps add up: a quarter of a line at a time scrolls
/// one line per four steps, not one per step - and turning back starts
/// from nothing rather than spending what was left going up.
#[gpui_kit::test]
fn trackpad_pixels_add_up_to_whole_lines(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    for line in 0..200 {
        harness.sink.output(format!("line {line}\r\n").as_bytes());
    }
    cx.run_until_parked();
    let quarter = harness.view
                         .read_with(&cx, |view, _| view.metrics.expect("measured").height)
                  / 4.;

    swipe(&mut cx, quarter);
    swipe(&mut cx, quarter);
    swipe(&mut cx, quarter);
    assert_eq!(display_offset(&harness, &mut cx),
               0,
               "three quarters: not a line yet");
    swipe(&mut cx, quarter);
    assert_eq!(display_offset(&harness, &mut cx),
               1,
               "four quarters: one line");
    for _ in 0..8 {
        swipe(&mut cx, quarter);
    }
    assert_eq!(display_offset(&harness, &mut cx),
               3,
               "twelve quarters: three lines");

    swipe(&mut cx, quarter * 3.);
    swipe(&mut cx, -quarter * 3.);
    assert_eq!(display_offset(&harness, &mut cx),
               3,
               "turning back starts afresh: three quarters down is not a line");
    swipe(&mut cx, -quarter);
    assert_eq!(display_offset(&harness, &mut cx), 2);
}

#[gpui_kit::test]
fn after_the_program_exits_keys_and_pastes_go_nowhere(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    cx.update(|window, cx| harness.view.focus_handle(cx).focus(window, cx));
    harness.sink.output(b"$ ");
    harness.sink.exited(ExitReport::new(Some(0)));
    cx.run_until_parked();

    cx.simulate_keystrokes("l s enter ctrl-c");
    cx.update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("echo hi".into())));
    harness.view
           .update(&mut cx, |view, cx| view.paste_clipboard(cx));

    assert!(harness.log.lock().written.is_empty(),
            "nothing reached a finished program: {:?}",
            harness.log.lock().written);
    let screen = harness.view.read_with(&cx, |view, _| {
                                 view.terminal().with_grid(|grid| grid.row_text(0))
                             });
    assert_eq!(screen, "$", "the screen stays to read");
}

/// A program that exits with mouse reporting on gets no more mouse input:
/// a click sends nothing (it selects instead), and the wheel scrolls the
/// scrollback rather than reporting to a program that is gone.
#[gpui_kit::test]
fn after_exit_the_mouse_goes_to_the_view_not_the_program(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, point};
    let (harness, mut cx) = harness(cx);
    for line in 0..200 {
        harness.sink.output(format!("line {line}\r\n").as_bytes());
    }
    // SGR mouse reporting on, then the program exits without turning it off.
    harness.sink.output(b"\x1b[?1000h\x1b[?1006h");
    harness.sink.exited(ExitReport::new(Some(0)));
    cx.run_until_parked();
    let live = top_row(&harness, &mut cx);

    cx.simulate_click(point(px(40.), px(40.)), Modifiers::none());
    wheel(&mut cx, 3.);

    assert!(harness.log.lock().written.is_empty(),
            "nothing reached the exited program: {:?}",
            harness.log.lock().written);
    assert_ne!(top_row(&harness, &mut cx),
               live,
               "the wheel scrolled the history instead");
}

gpui_kit::actions!(terminal_view_test, [Hijack, AppChord]);

/// The app's key bindings - bound with no context, so they match anywhere -
/// don't take the program's keys from a focused terminal: Tab and Ctrl-C go
/// to the program. An app chord still reaches the app.
#[gpui_kit::test]
fn a_focused_terminal_takes_its_keys_ahead_of_the_apps_bindings(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    let hijacked = Arc::new(Mutex::new(0usize));
    let chords = Arc::new(Mutex::new(0usize));
    cx.update(|_, cx| {
          cx.bind_keys([gpui_kit::KeyBinding::new("tab", Hijack, None),
                        gpui_kit::KeyBinding::new("shift-tab", Hijack, None),
                        gpui_kit::KeyBinding::new("ctrl-c", Hijack, None),
                        gpui_kit::KeyBinding::new("cmd-k", AppChord, None)]);
          let hijacked = Arc::clone(&hijacked);
          cx.on_action(move |_: &Hijack, _| *hijacked.lock() += 1);
          let chords = Arc::clone(&chords);
          cx.on_action(move |_: &AppChord, _| *chords.lock() += 1);
      });
    cx.update(|window, cx| harness.view.focus_handle(cx).focus(window, cx));

    cx.simulate_keystrokes("tab shift-tab ctrl-c cmd-k");

    assert_eq!(harness.log.lock().written, b"\t\x1b[Z\x03");
    assert_eq!(*hijacked.lock(), 0, "no binding took a program's key");
    assert_eq!(*chords.lock(), 1, "the app's chord reached the app");
}

/// Unfocused, the terminal takes nothing: the app's bindings work as usual.
#[gpui_kit::test]
fn an_unfocused_terminal_leaves_keys_to_the_app(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    let hijacked = Arc::new(Mutex::new(0usize));
    cx.update(|_, cx| {
          cx.bind_keys([gpui_kit::KeyBinding::new("tab", Hijack, None)]);
          let hijacked = Arc::clone(&hijacked);
          cx.on_action(move |_: &Hijack, _| *hijacked.lock() += 1);
      });

    cx.simulate_keystrokes("tab");

    assert!(harness.log.lock().written.is_empty());
    assert_eq!(*hijacked.lock(), 1);
}

#[gpui_kit::test]
fn copy_on_select_copies_dragged_selection_only_when_enabled(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, point};
    let (harness, mut cx) = harness(cx);
    harness.sink.output(b"hello world");
    cx.run_until_parked();
    let cell = harness.view
                      .read_with(&cx, |view, _| view.metrics.expect("measured"));
    let start = point(px(cell.width * 0.2), px(cell.height * 0.5));
    let end = point(px(cell.width * 4.8), px(cell.height * 0.5));

    // Disabled by default: drag-selecting does not touch the clipboard.
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), None);

    // Enable copy_on_select: dragging now writes selection to clipboard on release
    // and emits SelectionCopied.
    let (events, _sub) = record_events(&harness.view, &mut cx);
    harness.view.update(&mut cx, |view, cx| {
                    let style = view.style().clone().copy_on_select(true);
                    view.set_style(style, cx);
                });
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
               Some("hello"));
    assert!(events.lock()
                  .iter()
                  .any(|e| matches!(e, TerminalEvent::SelectionCopied(5))));
}

#[gpui_kit::test]
fn option_as_meta_controls_alt_key_encoding(cx: &mut TestAppContext) {
    use gpui_kit::{KeyDownEvent, Keystroke, Modifiers};
    let (harness, mut cx) = harness(cx);
    cx.update(|window, cx| harness.view.focus_handle(cx).focus(window, cx));
    cx.run_until_parked();

    let option_b = KeyDownEvent { keystroke:              Keystroke { modifiers: Modifiers { alt: true,
                                                                                             ..Default::default() },
                                                                      key:       "b".into(),
                                                                      key_char:  Some("∫".into()), },
                                  is_held:                false,
                                  prefer_character_input: false, };

    // Default option_as_meta = true -> sends ESC + base key 'b'.
    cx.simulate_event(option_b.clone());
    assert_eq!(harness.log.lock().written, b"\x1bb");

    // Disable option_as_meta -> sends composed character '∫'.
    harness.log.lock().written.clear();
    harness.view.update(&mut cx, |view, cx| {
                    let style = view.style().clone().option_as_meta(false);
                    view.set_style(style, cx);
                });
    cx.simulate_event(option_b);
    assert_eq!(harness.log.lock().written, "∫".as_bytes());
}

#[gpui_kit::test]
fn cursor_style_and_blink_update_live(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    cx.update(|window, cx| harness.view.focus_handle(cx).focus(window, cx));
    cx.run_until_parked();

    for shape in [TerminalCursorStyle::Bar,
                  TerminalCursorStyle::Underline,
                  TerminalCursorStyle::Block]
    {
        harness.view.update(&mut cx, |view, cx| {
                        let style = view.style().clone().cursor_style(shape).cursor_blink(true);
                        view.set_style(style, cx);
                    });
        cx.run_until_parked();
        assert_eq!(harness.view.read_with(&cx, |view, _| view.style().cursor_style),
                   shape);
        assert!(harness.view.read_with(&cx, |view, _| view.style().cursor_blink));
    }

    // Disabling blink stops the blink task and keeps cursor visible.
    harness.view.update(&mut cx, |view, cx| {
                    let style = view.style().clone().cursor_blink(false);
                    view.set_style(style, cx);
                });
    cx.run_until_parked();
    assert!(harness.view.read_with(&cx, |view, _| view.cursor_blink_on));
}

#[gpui_kit::test]
fn reverse_drag_and_out_of_bounds_drag_capture_exact_text(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, point};
    let (harness, mut cx) = harness(cx);
    harness.sink.output(b"hello world");
    cx.run_until_parked();
    harness.view.update(&mut cx, |view, cx| {
                    let style = view.style().clone().copy_on_select(true);
                    view.set_style(style, cx);
                });
    let cell = harness.view
                      .read_with(&cx, |view, _| view.metrics.expect("measured"));

    // Drag right-to-left from right side of 'o' past the left edge (x < 0).
    let start = point(px(cell.width * 4.8), px(cell.height * 0.5));
    let past_left = point(px(-20.), px(cell.height * 0.5));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(past_left, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(past_left, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();

    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
               Some("hello"));
}

#[gpui_kit::test]
fn jitter_click_does_not_overwrite_clipboard_on_copy_on_select(cx: &mut TestAppContext) {
    use gpui_kit::{ClipboardItem, Modifiers, MouseButton, point};
    let (harness, mut cx) = harness(cx);
    harness.sink.output(b"hello world");
    cx.run_until_parked();
    harness.view.update(&mut cx, |view, cx| {
                    let style = view.style().clone().copy_on_select(true);
                    view.set_style(style, cx);
                });
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("keep-me".into())));
    let cell = harness.view
                      .read_with(&cx, |view, _| view.metrics.expect("measured"));

    let p1 = point(px(cell.width * 2.2), px(cell.height * 0.5));
    let p2 = point(px(cell.width * 2.2 + 1.5), px(cell.height * 0.5));
    cx.simulate_mouse_down(p1, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(p2, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(p2, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();

    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
               Some("keep-me"));
    assert!(!harness.view.read_with(&cx, |view, _| view.has_selection()));
}

#[gpui_kit::test]
fn shift_click_extends_selection_and_typing_clears_it(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, point};
    let (harness, mut cx) = harness(cx);
    harness.sink.output(b"hello world");
    cx.run_until_parked();
    let cell = harness.view
                      .read_with(&cx, |view, _| view.metrics.expect("measured"));

    let a = point(px(cell.width * 0.2), px(cell.height * 0.5));
    let b = point(px(cell.width * 4.8), px(cell.height * 0.5));
    let c = point(px(cell.width * 10.8), px(cell.height * 0.5));

    cx.simulate_mouse_down(a, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(b, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(b, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(harness.view.read_with(&cx, |view, _| {
                               view.terminal().with_grid(|g| g.selection_text())
                           })
                           .as_deref(),
               Some("hello"));

    cx.simulate_mouse_down(c, MouseButton::Left, Modifiers::shift());
    cx.simulate_mouse_up(c, MouseButton::Left, Modifiers::shift());
    cx.run_until_parked();
    assert_eq!(harness.view.read_with(&cx, |view, _| {
                               view.terminal().with_grid(|g| g.selection_text())
                           })
                           .as_deref(),
               Some("hello world"));

    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    assert!(!harness.view.read_with(&cx, |view, _| view.has_selection()));
}

#[gpui_kit::test]
fn shift_bypass_drag_in_mouse_reporting_survives_releasing_shift_mid_drag(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, point};
    let (harness, mut cx) = harness(cx);
    harness.sink.output(b"hello world\x1b[?1000h\x1b[?1006h");
    cx.run_until_parked();
    harness.view.update(&mut cx, |view, cx| {
                    let style = view.style().clone().copy_on_select(true);
                    view.set_style(style, cx);
                });
    let cell = harness.view
                      .read_with(&cx, |view, _| view.metrics.expect("measured"));

    let start = point(px(cell.width * 0.2), px(cell.height * 0.5));
    let end = point(px(cell.width * 4.8), px(cell.height * 0.5));
    // Start with Shift held, then release Shift before dragging and releasing mouse.
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::shift());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();

    assert!(harness.log.lock().written.is_empty(),
            "mouse reporting did not steal the bypass drag");
    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
               Some("hello"));
}

#[gpui_kit::test]
fn right_click_requests_context_menu_and_cmd_a_selects_all(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, point};
    let (harness, mut cx) = harness(cx);
    let (events, _sub) = record_events(&harness.view, &mut cx);
    harness.sink.output(b"first line\r\nsecond line");
    cx.run_until_parked();

    let pos = point(px(24.), px(10.));
    cx.simulate_mouse_down(pos, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    assert!(events.lock()
                  .iter()
                  .any(|e| matches!(e, TerminalEvent::ContextMenuRequested(_))));

    cx.simulate_keystrokes("cmd-a cmd-c");
    cx.run_until_parked();
    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
               Some("first line\nsecond line"));
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn macos_word_and_line_editing_shortcuts_send_expected_sequences(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    cx.update(|window, cx| harness.view.focus_handle(cx).focus(window, cx));
    cx.run_until_parked();

    // Even with Kitty keyboard protocol active and option_as_meta toggled off,
    // macOS Option+Arrow/Backspace/Delete and Cmd+Arrow/Backspace/Delete work.
    harness.sink.output(b"\x1b[>1u");
    harness.view.update(&mut cx, |view, cx| {
                    let style = view.style().clone().option_as_meta(false);
                    view.set_style(style, cx);
                });
    cx.run_until_parked();

    cx.simulate_keystrokes("alt-left alt-right alt-backspace alt-delete cmd-left cmd-right cmd-backspace cmd-delete");

    assert_eq!(harness.log.lock().written,
               b"\x1bb\x1bf\x1b\x7f\x1bd\x01\x05\x15\x0b");
}

#[gpui_kit::test]
fn sgr_mouse_drag_mode_reports_deduplicated_motion_and_release(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, point};
    let (harness, mut cx) = harness(cx);
    harness.sink.output(b"\x1b[?1002h\x1b[?1006h");
    cx.run_until_parked();

    let cell = harness.view
                      .read_with(&cx, |view, _| view.metrics.expect("measured"));
    let start = point(px(cell.width * 0.5), px(cell.height * 0.5));
    let same_cell = point(px(cell.width * 0.8), px(cell.height * 0.5));
    let next_cell = point(px(cell.width * 2.5), px(cell.height * 1.5));

    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(same_cell, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_move(next_cell, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(next_cell, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();

    assert_eq!(String::from_utf8_lossy(&harness.log.lock().written),
               "\x1b[<0;1;1M\x1b[<32;3;2M\x1b[<0;3;2m");
}

#[gpui_kit::test]
fn keyboard_scrollback_chords_scroll_non_alt_screen(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    cx.update(|window, cx| harness.view.focus_handle(cx).focus(window, cx));
    for i in 0..200 {
        harness.sink.output(format!("line {i}\r\n").as_bytes());
    }
    cx.run_until_parked();

    assert_eq!(harness.view.read_with(&cx, |v, _| v.terminal.with_grid(|g| g.display_offset())), 0);
    cx.simulate_keystrokes("shift-pageup");
    cx.run_until_parked();
    assert!(harness.view.read_with(&cx, |v, _| v.terminal.with_grid(|g| g.display_offset())) > 0);

    cx.simulate_keystrokes("shift-pagedown");
    cx.run_until_parked();
    assert_eq!(harness.view.read_with(&cx, |v, _| v.terminal.with_grid(|g| g.display_offset())), 0);
}

#[gpui_kit::test]
fn multiline_paste_requests_confirmation_when_enabled(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    let (events, _subscription) = record_events(&harness.view, &mut cx);
    cx.update(|_, cx| {
          cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("echo one\necho two".into()));
      });

    harness.view
           .update(&mut cx, |view, cx| view.paste_clipboard(cx));
    cx.run_until_parked();

    assert!(harness.log.lock().written.is_empty(), "multiline paste should wait for confirmation");
    let confirmed_text = events.lock()
                               .iter()
                               .find_map(|ev| match ev {
                                   TerminalEvent::PasteConfirmationRequested(text) => Some(text.clone()),
                                   _ => None,
                               })
                               .expect("PasteConfirmationRequested event");
    assert_eq!(confirmed_text, "echo one\necho two");

    harness.view
           .update(&mut cx, |view, cx| view.paste_text_confirmed(&confirmed_text, cx));
    cx.run_until_parked();
    assert_eq!(String::from_utf8_lossy(&harness.log.lock().written),
               "echo one\recho two");
}

#[gpui_kit::test]
fn kitty_mode_reports_repeat_release_and_bypasses_legacy_alt_editing_chord(cx: &mut TestAppContext) {
    let (harness, mut cx) = harness(cx);
    harness.sink.output(b"\x1b[>3u");
    cx.run_until_parked();

    let alt_left = gpui_kit::Keystroke::parse("alt-left").unwrap();
    harness.view.update_in(&mut cx, |view, window, cx| {
        assert!(view.handle_key(&alt_left, cx));
        assert!(view.handle_key(&alt_left, cx));
        view.on_key_up(&gpui_kit::KeyUpEvent { keystroke: alt_left.clone() }, window, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        String::from_utf8_lossy(&harness.log.lock().written),
        "\x1b[1;3D\x1b[1;3:2D\x1b[1;3:3D"
    );
}
