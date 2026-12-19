use super::*;

fn scan_chunks(chunks: &[&[u8]]) -> Vec<OscEvent> {
    let mut scanner = OscScanner::default();
    let mut events = Vec::new();
    for chunk in chunks {
        scanner.advance(chunk, &mut events);
    }
    events
}

#[test]
fn parses_osc7_cwd_with_percent_encoding_across_chunks() {
    let events = scan_chunks(&[b"\x1b]7;file://macbook.local/Users/dev/my",
                               b"%20repo/portus\x07"]);
    assert_eq!(events,
               vec![OscEvent::Cwd("/Users/dev/my repo/portus".into())]);
}

#[test]
fn parses_osc9_notifications_and_osc9_4_progress() {
    let events = scan_chunks(&[b"\x1b]9;Claude needs permission\x07",
                               b"\x1b]9;4;1;65\x1b\\",
                               b"\x1b]9;4;3\x07",
                               b"\x1b]9;4;2;100\x07",
                               b"\x1b]9;4;0\x07"]);
    assert_eq!(events,
               vec![OscEvent::Notification { title: None,
                                             body:  "Claude needs permission".into(), },
                    OscEvent::Progress(TerminalProgress::Normal(65)),
                    OscEvent::Progress(TerminalProgress::Indeterminate),
                    OscEvent::Progress(TerminalProgress::Error(Some(100))),
                    OscEvent::Progress(TerminalProgress::Hidden),]);
}

#[test]
fn parses_osc99_multipart_kitty_notifications() {
    let events = scan_chunks(&[b"\x1b]99;i=job1:d=0:p=title;Claude Code\x1b\\",
                               b"\x1b]99;i=job1:d=1:p=body;Approve bash command?\x1b\\"]);
    assert_eq!(events,
               vec![OscEvent::Notification { title: Some("Claude Code".into()),
                                             body:  "Approve bash command?".into(), }]);
}

#[test]
fn parses_osc777_and_osc133_markers() {
    let events = scan_chunks(&[b"\x1b]777;notify;Codex;Tests passed\x07",
                               b"\x1b]133;A\x07\x1b]133;B\x07\x1b]133;C\x07\x1b]133;D;0\x07",
                               b"\x1b]133;D;127\x1b\\"]);
    assert_eq!(events,
               vec![OscEvent::Notification { title: Some("Codex".into()),
                                             body:  "Tests passed".into(), },
                    OscEvent::ShellMark(ShellMark::PromptStart),
                    OscEvent::ShellMark(ShellMark::PromptEnd),
                    OscEvent::ShellMark(ShellMark::CommandStart),
                    OscEvent::ShellMark(ShellMark::CommandFinished(Some(0))),
                    OscEvent::ShellMark(ShellMark::CommandFinished(Some(127))),]);
}

#[test]
fn unwraps_tmux_dcs_passthrough() {
    let events = scan_chunks(&[b"\x1bPtmux;\x1b\x1b]9;Remote agent finished\x07\x1b\\"]);
    assert_eq!(events,
               vec![OscEvent::Notification { title: None,
                                             body:  "Remote agent finished".into(), }]);
}

#[test]
fn finds_control_strings_after_long_text_at_any_chunk_boundary() {
    let mut payload = vec![b'a'; 128];
    payload.extend_from_slice(b"\x1b[31mlog\x1b[0m\x1b]7;file://localhost/tmp/a\x1b\\");
    payload.extend(std::iter::repeat_n(b'b', 128));
    payload.extend_from_slice(b"\x9d9;4;1;65\x9c\x90tmux;");
    payload.extend(std::iter::repeat_n(b'c', 128));
    payload.extend_from_slice(b"\x90ignored\x1b\x1b]133;C\x07\x9c");

    let expected = [
        OscEvent::Cwd("/tmp/a".into()),
        OscEvent::Progress(TerminalProgress::Normal(65)),
        OscEvent::ShellMark(ShellMark::CommandStart),
    ];
    for split in 0..=payload.len() {
        let (first, last) = payload.split_at(split);
        assert_eq!(scan_chunks(&[first, last]), expected, "split at {split}");
    }
}

#[test]
fn detects_kitty_apc_and_sixel_dcs_across_chunks() {
    let mut scanner = OscScanner::default();
    let mut osc = Vec::new();
    let mut gfx = Vec::new();
    scanner.advance_with_graphics(b"\x1b_Ga=q,i=1;", &mut osc, &mut gfx);
    assert!(gfx.is_empty());
    scanner.advance_with_graphics(b"AAAA\x1b\\\x1bP0;1q#0~\x1b\\", &mut osc, &mut gfx);
    assert_eq!(gfx.len(), 2);
    assert!(matches!(&gfx[0], GraphicsEscape::Kitty { payload, .. } if payload == b"a=q,i=1;AAAA"));
    assert!(matches!(&gfx[1], GraphicsEscape::Sixel { data, .. } if data == b"0;1q#0~"));
}
