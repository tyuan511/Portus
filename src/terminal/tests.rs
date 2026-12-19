use std::thread;
use std::time::{Duration, Instant};

use gpui_terminal::{GridSize, PtyCommand, PtyTransport, TerminalBuilder};

use super::TerminalConfig;
use crate::settings::{HostKeyPolicy, Settings};

#[test]
fn terminal_config_carries_connection_settings_for_reconnects() {
    let settings = Settings {
        host_key_policy: HostKeyPolicy::Strict,
        connect_timeout_secs: 45,
        ..Settings::default()
    };
    let config = TerminalConfig::from_settings(&settings);
    assert_eq!(config.host_key_policy, HostKeyPolicy::Strict);
    assert_eq!(config.connect_timeout_secs, 45);
}

#[test]
#[ignore = "release-mode grid throughput benchmark"]
fn benchmark_grid_output_fragments() {
    let payload = b"X\r\n".repeat(8 * 1024 * 1024);
    let sizes = [3, 96, 4 * 1024, 64 * 1024];
    for round in 0..5 {
        for slot in 0..sizes.len() {
            let chunk_size = sizes[(slot + round) % sizes.len()];
            let mut grid = gpui_terminal::Grid::new(GridSize { columns: 120, rows: 40 });
            let started = Instant::now();
            for chunk in payload.chunks(chunk_size) {
                grid.feed(chunk);
            }
            let elapsed = started.elapsed();
            assert_eq!(grid.cursor(), (0, 39));
            assert_eq!(grid.row_text(38), "X");
            assert_eq!(grid.row_text(39), "");
            grid.scroll_display(i32::MAX / 2);
            assert_eq!(grid.display_offset(), 10_000);
            assert_eq!(grid.row_text(0), "X");
            eprintln!("grid_replay chunk={chunk_size} round={round} ms={:.3}", elapsed.as_secs_f64() * 1000.0);
        }
    }
}

#[test]
fn local_pty_passes_input_and_size_and_reaps_the_shell() {
    let command = PtyCommand::new("/bin/sh").arg("-c").arg(
        "stty -echo; printf 'READY\\n'; IFS= read -r line; \
         printf 'INPUT=%s\\nSIZE=' \"$line\"; stty size; exec sleep 30",
    );
    let terminal = TerminalBuilder::new()
        .connect(|sink| PtyTransport::spawn(&command, sink))
        .unwrap();
    let screen = || {
        terminal.with_grid(|grid| {
            (0..grid.size().rows)
                .map(|row| grid.row_text(row))
                .collect::<Vec<_>>()
                .join("\n")
        })
    };

    wait_for(|| screen().contains("READY"));
    terminal
        .resize(GridSize {
            columns: 100,
            rows: 30,
        })
        .unwrap();
    terminal.write(b"local-check\n").unwrap();
    wait_for(|| {
        let screen = screen();
        screen.contains("INPUT=local-check") && screen.contains("SIZE=30 100")
    });

    assert!(terminal.process_id().is_some());
    terminal.terminate().unwrap();
    wait_for(|| terminal.process_id().is_none() && terminal.exit_report().is_some());
}

fn wait_for(mut observed: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !observed() {
        assert!(Instant::now() < deadline, "timed out waiting for the PTY");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn grid_handles_sync_output_osc_search_prompts_and_hyperlinks() {
    use gpui_terminal::{Grid, KeyInput, KeyModes, TerminalProgress, key_to_bytes_with_modes};

    let mut grid = Grid::with_scrollback(GridSize { columns: 80, rows: 5 }, 100);

    // DEC Mode 2026 synchronized output toggles active state cleanly.
    grid.feed(b"\x1b[?2026h");
    assert!(grid.sync_update_active());
    grid.feed(b"\x1b[?2026l");
    assert!(!grid.sync_update_active());

    // OSC 133 prompt marks + scrollback search across history lines.
    grid.feed(b"\x1b]133;A\x07prompt-1\r\n");
    for i in 0..10 {
        grid.feed(format!("log line {i} needle-token\r\n").as_bytes());
    }
    grid.feed(b"\x1b]133;A\x07prompt-2\r\n");

    let matches = grid.search_all("needle-token");
    assert_eq!(matches.len(), 10);
    assert!(matches[0].line < 0, "oldest match should be in scrollback");
    assert!(grid.scroll_to_line(matches[0].line));
    assert!(grid.display_offset() > 0);
    assert!(grid.scroll_to_bottom());
    assert!(grid.jump_to_prompt(true));
    assert!(grid.display_offset() > 0);

    // OSC 8 hyperlink detection.
    let mut link_grid = Grid::new(GridSize { columns: 80, rows: 5 });
    link_grid.feed(b"\x1b]8;;https://portus.dev/docs\x07PortusDocs\x1b]8;;\x07");
    assert_eq!(
        link_grid.url_at(2, 0).as_deref(),
        Some("https://portus.dev/docs")
    );

    // Kitty keyboard protocol & legacy Shift+Enter encoding.
    let mut kitty_grid = Grid::new(GridSize { columns: 80, rows: 5 });
    kitty_grid.feed(b"\x1b[>1u");
    let modes = kitty_grid.key_modes();
    assert!(modes.disambiguate_esc);
    let shift_enter = KeyInput {
        key: "enter",
        key_char: None,
        control: false,
        alt: false,
        shift: true,
        option_as_meta: true,
    };
    assert_eq!(
        key_to_bytes_with_modes(shift_enter, modes),
        Some(b"\x1b[13;2u".to_vec())
    );
    let legacy_modes = KeyModes {
        shift_enter_newline: true,
        ..KeyModes::default()
    };
    assert_eq!(
        key_to_bytes_with_modes(shift_enter, legacy_modes),
        Some(b"\x1b\r".to_vec())
    );

    // OSC 9;4 progress parsing sanity via TerminalProgress.
    assert!(TerminalProgress::Normal(50).is_active());
    assert!(!TerminalProgress::Hidden.is_active());
}

#[test]
fn closes_tabs_only_for_expected_exit_conditions() {
    use super::should_close_protocol_on_exit;
    use crate::settings::HostProtocol;

    // Local shells close on exit.
    assert!(should_close_protocol_on_exit(None, false, false, Some(0)));
    assert!(should_close_protocol_on_exit(None, false, false, Some(1)));

    // SSH closes only on clean remote exit without error.
    assert!(should_close_protocol_on_exit(
        Some(HostProtocol::Ssh),
        false,
        true,
        Some(0),
    ));
    assert!(should_close_protocol_on_exit(
        Some(HostProtocol::Ssh),
        false,
        true,
        Some(1),
    ));
    assert!(!should_close_protocol_on_exit(
        Some(HostProtocol::Ssh),
        true,
        true,
        None,
    ));
    assert!(!should_close_protocol_on_exit(
        Some(HostProtocol::Ssh),
        false,
        false,
        None,
    ));

    // Mosh closes on clean exit; Telnet/Serial stay open.
    assert!(should_close_protocol_on_exit(
        Some(HostProtocol::Mosh),
        false,
        false,
        Some(0),
    ));
    assert!(!should_close_protocol_on_exit(
        Some(HostProtocol::Mosh),
        false,
        false,
        Some(255),
    ));
    assert!(!should_close_protocol_on_exit(
        Some(HostProtocol::Telnet),
        false,
        false,
        Some(0),
    ));
    assert!(!should_close_protocol_on_exit(
        Some(HostProtocol::Serial),
        false,
        false,
        Some(0),
    ));
}

#[test]
fn reconnect_backoff_and_policy_follow_expected_rules() {
    use crate::settings::HostProtocol;

    assert_eq!(super::reconnect_backoff_secs(0), 2);
    assert_eq!(super::reconnect_backoff_secs(1), 4);
    assert_eq!(super::reconnect_backoff_secs(2), 8);
    assert_eq!(super::reconnect_backoff_secs(3), 15);
    assert_eq!(super::reconnect_backoff_secs(4), 30);
    assert_eq!(super::reconnect_backoff_secs(10), 30);

    assert!(super::should_auto_reconnect(
        Some(HostProtocol::Ssh),
        true,
        true,
        false,
        None,
        0,
    ));
    assert!(super::should_auto_reconnect(
        Some(HostProtocol::Ssh),
        true,
        false,
        false,
        Some(255),
        4,
    ));
    assert!(!super::should_auto_reconnect(
        Some(HostProtocol::Ssh),
        true,
        true,
        false,
        None,
        5,
    ));
    assert!(!super::should_auto_reconnect(
        Some(HostProtocol::Ssh),
        true,
        false,
        true,
        Some(0),
        0,
    ));
    assert!(!super::should_auto_reconnect(
        Some(HostProtocol::Ssh),
        false,
        true,
        false,
        None,
        0,
    ));
    assert!(!super::should_auto_reconnect(
        None,
        true,
        true,
        false,
        None,
        0,
    ));
}
