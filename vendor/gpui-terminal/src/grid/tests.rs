//! Parsing output into the grid, selection, and the dirty flag.

use super::*;

fn grid(columns: usize, rows: usize) -> Grid {
    Grid::new(GridSize { columns, rows })
}

#[test]
fn feeds_plain_text_into_the_grid() {
    let mut grid = grid(20, 5);
    grid.feed(b"hello");
    assert_eq!(grid.row_text(0), "hello");
}

#[test]
fn alternate_screen_content_and_cursor_are_reflected() {
    let mut grid = grid(20, 5);
    grid.feed(b"primary screen text");
    // Enter the alternate screen buffer (what full-screen TUIs like
    // Claude Code's use), clear it, and draw new content plus move the
    // cursor - both should read from the now-active alt screen, not the
    // primary one still holding "primary screen text".
    grid.feed(b"\x1b[?1049h\x1b[2J\x1b[H");
    grid.feed(b"alt screen line");
    grid.feed(b"\x1b[3;1Hprompt row");
    assert_eq!(grid.row_text(0), "alt screen line");
    assert_eq!(grid.row_text(2), "prompt row");
    assert_eq!(grid.cursor(), (10, 2));

    // Leaving the alt screen restores the primary content untouched.
    grid.feed(b"\x1b[?1049l");
    assert_eq!(grid.row_text(0), "primary screen text");
}

#[test]
fn tracks_cursor_position_after_writes() {
    let mut grid = grid(20, 5);
    grid.feed(b"hi");
    assert_eq!(grid.cursor(), (2, 0));
}

#[test]
fn newline_and_carriage_return_move_to_the_next_line() {
    let mut grid = grid(20, 5);
    grid.feed(b"one\r\ntwo");
    assert_eq!(grid.row_text(0), "one");
    assert_eq!(grid.row_text(1), "two");
}

#[test]
fn resize_updates_reported_size() {
    let mut grid = grid(20, 5);
    grid.resize(GridSize { columns: 40,
                           rows:    10, });
    assert_eq!(grid.size(),
               GridSize { columns: 40,
                          rows:    10, });
}

#[test]
fn title_escape_sequence_produces_a_title_event() {
    let mut grid = grid(20, 5);
    grid.feed(b"\x1b]0;my title\x07");
    let events = grid.drain_events();
    assert!(events.iter().any(|event| matches!(
                             event,
                             Event::Title(title) if title == "my title"
                         )));
}

#[test]
fn sgr_color_codes_set_cell_foreground() {
    use alacritty_terminal::term::cell::Flags;

    let mut grid = grid(20, 5);
    grid.feed(b"\x1b[1mbold");
    let first = grid.row_cells(0).next().expect("a row has cells");
    assert!(first.flags.contains(Flags::BOLD));
}

#[test]
fn no_selection_text_before_selecting() {
    let mut grid = grid(20, 5);
    grid.feed(b"hello world");
    assert_eq!(grid.selection_text(), None);
}

#[test]
fn dragging_a_selection_captures_the_spanned_text() {
    let mut grid = grid(20, 5);
    grid.feed(b"hello world");
    grid.start_selection(0, 0);
    grid.update_selection(4, 0);
    assert_eq!(grid.selection_text(), Some("hello".to_string()));
}

#[test]
fn is_selected_reports_cells_within_the_selection() {
    let mut grid = grid(20, 5);
    grid.feed(b"hello world");
    grid.start_selection(0, 0);
    grid.update_selection(4, 0);
    assert!(grid.is_selected(0, 0));
    assert!(grid.is_selected(4, 0));
    assert!(!grid.is_selected(6, 0));
}

#[test]
fn resolves_wrapped_word_selection_across_scrollback_rows() {
    let mut grid = grid(8, 2);
    grid.feed(b"abcdefghijklmnop\r\nseparate\r\n");
    grid.scroll_display(2);
    grid.start_word_selection(4, 1);

    let selection = grid.selection_range();
    assert_eq!(grid.selected_columns(0, selection), 0..8);
    assert_eq!(grid.selected_columns(1, selection), 0..8);

    grid.scroll_to_bottom();
    assert!(grid.selected_columns(0, grid.selection_range()).is_empty());
}

#[test]
fn clear_selection_removes_it() {
    let mut grid = grid(20, 5);
    grid.feed(b"hello world");
    grid.start_selection(0, 0);
    grid.update_selection(4, 0);
    grid.clear_selection();
    assert_eq!(grid.selection_text(), None);
    assert!(!grid.is_selected(0, 0));
}

#[test]
fn take_dirty_reports_and_clears_changes() {
    let mut grid = grid(20, 5);
    assert!(!grid.take_dirty(), "a fresh grid has nothing to repaint");

    grid.feed(b"hi");
    assert!(grid.take_dirty());
    assert!(!grid.take_dirty(), "dirty flag clears after being read");

    grid.resize(GridSize { columns: 30,
                           rows:    10, });
    assert!(grid.take_dirty());
}

#[test]
fn clearing_a_selection_marks_the_grid_dirty_only_when_there_was_one() {
    let mut grid = grid(20, 5);
    grid.take_dirty();

    grid.clear_selection();
    assert!(!grid.take_dirty(),
            "nothing was selected, so nothing to redraw");

    grid.start_selection(0, 0);
    grid.take_dirty();
    grid.clear_selection();
    assert!(grid.take_dirty());
}

/// 30 numbered lines into a 5-row grid: the screen shows the last five, and
/// the rest went into the scrollback.
fn numbered(rows: usize) -> Grid {
    let mut grid = grid(20, rows);
    for line in 0..30 {
        grid.feed(format!("line {line}\r\n").as_bytes());
    }
    grid
}

#[test]
fn scrolling_back_shows_the_scrollback_and_scrolling_down_returns() {
    let mut grid = numbered(5);
    assert_eq!(grid.row_text(0), "line 26");
    assert_eq!(grid.display_offset(), 0);

    assert!(grid.scroll_display(10), "the view moved");
    assert_eq!(grid.display_offset(), 10);
    assert_eq!(grid.row_text(0), "line 16");
    assert_eq!(grid.row_text(4), "line 20");
    assert_eq!(grid.cursor_in_view(),
               None,
               "the cursor's row is out of sight");

    assert!(grid.scroll_display(-4));
    assert_eq!(grid.row_text(0), "line 20");

    assert!(grid.scroll_to_bottom());
    assert_eq!(grid.row_text(0), "line 26");
    assert_eq!(grid.cursor_in_view(), Some((0, 4)));
    assert!(!grid.scroll_to_bottom(), "already at the bottom");
}

#[test]
fn scrolling_stops_at_either_end() {
    let mut grid = numbered(5);
    assert!(!grid.scroll_display(-3), "nothing below the live screen");
    grid.scroll_display(1_000);
    assert_eq!(grid.row_text(0),
               "line 0",
               "the oldest line, and no further");
    assert!(!grid.scroll_display(1));
}

#[test]
fn a_selection_made_scrolled_back_covers_what_was_shown() {
    let mut grid = numbered(5);
    grid.scroll_display(10);
    grid.start_selection(0, 0);
    grid.update_selection(6, 0);
    assert!(grid.is_selected(3, 0));
    assert_eq!(grid.selection_text().as_deref(), Some("line 16"));

    grid.scroll_to_bottom();
    assert!(!grid.is_selected(3, 0), "the selection stays on its rows");
}

#[test]
fn the_alternate_screen_has_no_scrollback_to_scroll() {
    let mut grid = numbered(5);
    grid.feed(b"\x1b[?1049h\x1b[2J\x1b[Hfull screen");
    assert!(!grid.scroll_display(5));
    assert_eq!(grid.row_text(0), "full screen");
}

#[test]
fn custom_scrollback_limit_and_live_update() {
    let mut grid = Grid::with_scrollback(GridSize { columns: 20,
                                                    rows:    5, },
                                         20);
    for i in 0..60 {
        grid.feed(format!("line {i}\r\n").as_bytes());
    }
    grid.scroll_display(1_000);
    assert_eq!(grid.display_offset(), 20);

    // Shrinking the scrollback limit trims existing history and clamps offset.
    grid.set_scrollback(8);
    assert_eq!(grid.display_offset(), 8);
    assert!(!grid.scroll_display(5));

    // Growing the limit allows subsequent output to retain more scrollback.
    grid.scroll_to_bottom();
    grid.set_scrollback(40);
    for i in 60..120 {
        grid.feed(format!("line {i}\r\n").as_bytes());
    }
    grid.scroll_display(1_000);
    assert_eq!(grid.display_offset(), 40);
}

#[test]
fn hidden_cursor_is_not_reported_in_view() {
    let mut grid = grid(20, 5);
    assert_eq!(grid.cursor_in_view(), Some((0, 0)));
    grid.feed(b"\x1b[?25l");
    assert_eq!(grid.cursor_in_view(), None);
    grid.feed(b"\x1b[?25h");
    assert_eq!(grid.cursor_in_view(), Some((0, 0)));
}

#[test]
fn word_and_line_selection_capture_expected_text() {
    let mut grid = grid(20, 5);
    grid.feed(b"hello world");
    grid.start_word_selection(7, 0);
    assert_eq!(grid.selection_text().as_deref(), Some("world"));
    grid.start_line_selection(2, 0);
    assert_eq!(grid.selection_text().as_deref(), Some("hello world\n"));
}

#[test]
fn indexes_overlapping_highlights_in_scrollback_and_keeps_the_active_match() {
    let mut grid = grid(20, 3);
    grid.feed(b"one\r\ntwo\r\nthree\r\n");
    assert_eq!(grid.history_size(), 1);

    let active = SearchMatch { line:      0,
                               col_start: 1,
                               col_end:   2, };
    grid.set_search_highlights(vec![SearchMatch { line:      1,
                                                  col_start: 0,
                                                  col_end:   2, },
                                    active,
                                    SearchMatch { line:      -1,
                                                  col_start: 0,
                                                  col_end:   2, },
                                    SearchMatch { line:      0,
                                                  col_start: 0,
                                                  col_end:   1, }],
                               Some(1));
    assert_eq!(grid.search_highlights_for_row(0).advance_to(0),
               SearchHighlight::Match);
    assert_eq!(grid.search_highlights_for_row(0).advance_to(1),
               SearchHighlight::Active);
    assert_eq!(grid.search_highlights_for_row(2).advance_to(1),
               SearchHighlight::None);

    grid.feed(b"four\r\n");
    assert!(grid.scroll_to_line(-2));
    assert_eq!(grid.search_highlights_for_row(0).advance_to(1),
               SearchHighlight::Match);
    assert_eq!(grid.search_highlights_for_row(1).advance_to(1),
               SearchHighlight::Active);
    assert_eq!(grid.search_highlights_for_row(1).advance_to(3),
               SearchHighlight::None);
    grid.clear_search_highlights();
    assert_eq!(grid.search_highlights_for_row(1).advance_to(1),
               SearchHighlight::None);
}

#[test]
fn search_row_advances_through_nested_and_overlapping_matches() {
    use SearchHighlight::{Active, Match, None};

    let mut grid = grid(20, 1);
    let ranges = [(12, 14), (3, 4), (2, 8), (0, 0), (7, 10)];
    let matches = ranges.map(|(col_start, col_end)| SearchMatch { line: 0, col_start, col_end });
    grid.set_search_highlights(matches.to_vec(), Some(1));

    let mut row = grid.search_highlights_for_row(0);
    let columns = [0, 1, 2, 4, 4, 6, 8, 9, 10, 11, 13, 15];
    assert_eq!(columns.map(|column| row.advance_to(column)),
               [Match, None, Match, Active, Active, Match, Match, Match, Match, None, Match, None]);
}

#[test]
fn search_highlights_drop_expired_matches_when_history_grows_again() {
    let mut grid = Grid::with_scrollback(GridSize { columns: 20, rows: 2 }, 10);
    grid.feed(b"match oldest\r\nmatch newer\r\ncurrent\r\n");
    let matches = grid.search_all("match");
    assert_eq!(matches.len(), 2);
    grid.set_search_highlights(matches, Some(0));

    grid.set_scrollback(1);
    grid.set_scrollback(10);
    grid.feed(b"new output\r\n");
    assert!(grid.scroll_to_line(-2));
    assert_eq!(grid.row_text(0), "match newer");
    assert_eq!(grid.search_highlights_for_row(0).advance_to(0),
               SearchHighlight::Match);
    assert_eq!(grid.search_highlights_for_row(1).advance_to(0),
               SearchHighlight::None);
    assert_eq!(grid.step_search_match(false), Some((1, 1)));
    assert_eq!(grid.search_highlights_for_row(0).advance_to(0),
               SearchHighlight::Active);
}

#[test]
fn search_navigation_wraps_and_follows_matches_as_history_grows() {
    let mut grid = grid(20, 3);
    grid.feed(b"hit oldest\r\nhit middle\r\nhit newest\r\n");
    assert_eq!(grid.start_search("hit"), Some((3, 3)));
    assert_eq!(grid.search_highlights_for_row(1).advance_to(0),
               SearchHighlight::Active);

    grid.feed(b"output a\r\noutput b\r\noutput c\r\n");
    assert_eq!(grid.step_search_match(false), Some((1, 3)));
    assert_eq!(grid.row_text(0), "hit oldest");
    assert_eq!(grid.search_highlights_for_row(0).advance_to(0),
               SearchHighlight::Active);

    assert_eq!(grid.step_search_match(true), Some((3, 3)));
    assert_eq!(grid.row_text(1), "hit newest");
    assert_eq!(grid.search_highlights_for_row(1).advance_to(0),
               SearchHighlight::Active);

    assert_eq!(grid.start_search("absent"), None);
    assert_eq!(grid.step_search_match(false), None);
    assert_eq!(grid.search_highlights_for_row(1).advance_to(0),
               SearchHighlight::None);
}

#[test]
fn scrollback_search_keeps_case_folding_and_repeated_match_columns() {
    let mut grid = grid(24, 2);
    grid.feed("Aİ Bİ\r\nERROR error\r\nΟΣ οσ".as_bytes());
    assert_eq!(grid.search_all("İ"),
               [SearchMatch { line:      -1,
                              col_start: 1,
                              col_end:   1, },
                SearchMatch { line:      -1,
                              col_start: 4,
                              col_end:   4, }]);
    assert_eq!(grid.search_all("error"),
               [SearchMatch { line:      0,
                              col_start: 0,
                              col_end:   4, },
                SearchMatch { line:      0,
                              col_start: 6,
                              col_end:   10, }]);
    assert_eq!(grid.search_all("ΟΣ"),
               [SearchMatch { line:      1,
                              col_start: 0,
                              col_end:   1, },
                SearchMatch { line:      1,
                              col_start: 3,
                              col_end:   4, }]);
}

#[test]
fn reverse_selection_with_cell_sides_preserves_both_endpoints() {
    let mut grid = grid(20, 5);
    grid.feed(b"hello world");
    // Drag right-to-left from right half of 'o' (col 4) to left half of 'h' (col 0).
    grid.start_selection_at(4, 0, SelectionSide::Right);
    grid.update_selection_at(0, 0, SelectionSide::Left);
    assert_eq!(grid.selection_text().as_deref(), Some("hello"));

    // Two adjacent characters dragged right-to-left ("he").
    grid.start_selection_at(1, 0, SelectionSide::Right);
    grid.update_selection_at(0, 0, SelectionSide::Left);
    assert_eq!(grid.selection_text().as_deref(), Some("he"));
}

#[test]
fn block_selection_and_shift_extend_and_select_all() {
    let mut grid = grid(20, 5);
    grid.feed(b"aa 111 bb\r\ncc 222 dd\r\nee 333 ff");

    // Rectangular block selection covering middle digits column.
    grid.start_block_selection_at(3, 0, SelectionSide::Left);
    grid.update_selection_at(5, 2, SelectionSide::Right);
    assert_eq!(grid.selection_text().as_deref(), Some("111\n222\n333"));

    // Extending an existing simple selection (Shift+Click).
    grid.start_selection_at(0, 0, SelectionSide::Left);
    grid.update_selection_at(1, 0, SelectionSide::Right);
    assert_eq!(grid.selection_text().as_deref(), Some("aa"));
    grid.extend_selection_at(5, 0, SelectionSide::Right);
    assert_eq!(grid.selection_text().as_deref(), Some("aa 111"));

    // Select all captures all non-empty lines without trailing blank rows.
    assert!(grid.select_all());
    assert_eq!(grid.selection_text().as_deref(),
               Some("aa 111 bb\ncc 222 dd\nee 333 ff"));
}

#[test]
fn wide_char_selection_handles_both_directions() {
    let mut grid = grid(20, 5);
    grid.feed("你好world".as_bytes());
    // "你" occupies cols 0..=1, "好" occupies cols 2..=3.
    grid.start_selection_at(0, 0, SelectionSide::Left);
    grid.update_selection_at(3, 0, SelectionSide::Right);
    assert_eq!(grid.selection_text().as_deref(), Some("你好"));

    // Reverse drag across wide characters.
    grid.start_selection_at(3, 0, SelectionSide::Right);
    grid.update_selection_at(0, 0, SelectionSide::Left);
    assert_eq!(grid.selection_text().as_deref(), Some("你好"));
}

#[test]
fn scroll_to_top_and_clear_buffer_preserve_active_row() {
    let mut grid = Grid::with_scrollback(GridSize { columns: 20, rows: 3 }, 50);
    grid.feed(b"one\r\ntwo\r\nthree\r\nfour\r\nprompt> ");
    assert!(grid.history_size() >= 2);

    assert!(grid.scroll_to_top());
    assert_eq!(grid.display_offset(), grid.history_size());
    assert!(!grid.scroll_to_top(), "already at top");

    grid.clear_buffer();
    assert_eq!(grid.history_size(), 0);
    assert_eq!(grid.display_offset(), 0);
    assert_eq!(grid.row_text(0), "prompt>");
    assert_eq!(grid.row_text(1), "");
    assert_eq!(grid.cursor().1, 0);
}

#[test]
fn search_supports_case_sensitivity_regex_wide_chars_and_wrapped_lines() {
    use crate::SearchOptions;

    let mut grid = grid(10, 4);
    grid.feed(b"Foo foo\r\n1234567890abcd\r\n");
    grid.feed("你好token".as_bytes());

    // Case-sensitive skips "foo".
    let cs = SearchOptions { case_sensitive: true,
                             regex:          false, };
    assert_eq!(grid.search_all_with_options("Foo", cs).unwrap(),
               [SearchMatch { line:      0,
                              col_start: 0,
                              col_end:   2, }]);

    // Wrapped line match across WRAPLINE (cols 8..=9 on line 0 + cols 0..=1 on line 1: "90ab").
    let pos = grid.start_search_with_options(r"\d{2}ab",
                                             SearchOptions { case_sensitive: false,
                                                             regex:          true, })
                  .unwrap();
    assert_eq!(pos, Some((1, 1)));

    // Wide CJK match columns cover both spacer and base cell.
    let cjk = grid.search_all("你好").into_iter().next().unwrap();
    assert_eq!((cjk.col_start, cjk.col_end), (0, 3));

    // Invalid regex reports clean error instead of panicking.
    assert!(grid.start_search_with_options("[unclosed",
                                           SearchOptions { case_sensitive: false,
                                                           regex:          true, })
                .is_err());
}

#[test]
fn link_at_detects_urls_osc8_and_file_paths_with_cjk_alignment() {
    use crate::{LinkKind, LinkMatch, LinkSpan};

    let mut grid = grid(80, 6);
    grid.feed(b"\x1b]8;;https://example.com\x07ClickMe\x1b]8;;\x07\r\n");
    grid.feed("文件 https://portus.dev/docs?a=1 结束\r\n".as_bytes());
    grid.feed(b"error at src/main.rs:42:10 in handler\r\n");
    grid.feed(b"see /etc/hosts and ./Cargo.toml or foo.rs(12,4)\r\n");
    grid.feed(b"version v0.4.1 ratio 1/2 ip 127.0.0.1 plainword\r\n");

    // Row 0: OSC 8 span cols 0..7
    assert_eq!(
        grid.link_at(3, 0),
        Some(LinkMatch {
            kind: LinkKind::Url("https://example.com".to_owned()),
            spans: vec![LinkSpan { row: 0, columns: 0..7 }],
        })
    );

    // Row 1: "文件 " takes columns 0..5 (2 + 2 + 1), URL starts at col 5
    assert_eq!(
        grid.link_at(6, 1),
        Some(LinkMatch {
            kind: LinkKind::Url("https://portus.dev/docs?a=1".to_owned()),
            spans: vec![LinkSpan { row: 1, columns: 5..32 }],
        })
    );
    assert!(grid.link_at(0, 1).is_none());

    // Row 2: relative path + :line:col
    assert_eq!(
        grid.link_at(12, 2),
        Some(LinkMatch {
            kind: LinkKind::FilePath {
                path: "src/main.rs".to_owned(),
                line: Some(42),
                column: Some(10),
            },
            spans: vec![LinkSpan { row: 2, columns: 9..26 }],
        })
    );

    // Row 3: absolute, dot-relative, and (line,col)
    assert_eq!(
        grid.link_at(5, 3).map(|m| m.kind),
        Some(LinkKind::FilePath {
            path: "/etc/hosts".to_owned(),
            line: None,
            column: None,
        })
    );
    assert_eq!(
        grid.link_at(20, 3).map(|m| m.kind),
        Some(LinkKind::FilePath {
            path: "./Cargo.toml".to_owned(),
            line: None,
            column: None,
        })
    );
    assert_eq!(
        grid.link_at(36, 3).map(|m| m.kind),
        Some(LinkKind::FilePath {
            path: "foo.rs".to_owned(),
            line: Some(12),
            column: Some(4),
        })
    );

    // Row 4: non-paths must not falsely match
    for col in [9, 22, 30, 40] {
        assert!(grid.link_at(col, 4).is_none(), "unexpected match at col {col}");
    }
}

#[test]
fn link_at_follows_soft_wrapped_rows() {
    use crate::{LinkKind, LinkMatch, LinkSpan};

    let mut grid = grid(20, 8);
    grid.feed(b"open https://portus.dev/docs/getting-started/quick-tour now\r\n");
    grid.feed(b"see src/terminal/view/input.rs:120:5 ok\r\n");
    assert_eq!(grid.row_text(0), "open https://portus.");
    assert_eq!(grid.row_text(1), "dev/docs/getting-sta");
    assert_eq!(grid.row_text(2), "rted/quick-tour now");
    assert_eq!(grid.row_text(3), "see src/terminal/vie");
    assert_eq!(grid.row_text(4), "w/input.rs:120:5 ok");

    let url = || {
        Some(LinkMatch {
            kind: LinkKind::Url("https://portus.dev/docs/getting-started/quick-tour".to_owned()),
            spans: vec![LinkSpan { row: 0, columns: 5..20 },
                         LinkSpan { row: 1, columns: 0..20 },
                         LinkSpan { row: 2, columns: 0..15 }],
        })
    };
    // Every row of the wrapped URL resolves to the whole URL, start to end.
    for (col, row) in [(5, 0), (19, 0), (0, 1), (19, 1), (0, 2), (14, 2)] {
        assert_eq!(grid.link_at(col, row), url(), "no whole link at ({col}, {row})");
    }
    // Text before and after it on its rows is not part of the link.
    for (col, row) in [(0, 0), (4, 0), (15, 2), (16, 2), (19, 2)] {
        assert!(grid.link_at(col, row).is_none(), "unexpected match at ({col}, {row})");
    }

    // A file path reference wrapped across rows, with its :line:col.
    assert_eq!(
        grid.link_at(10, 4),
        Some(LinkMatch {
            kind: LinkKind::FilePath {
                path:   "src/terminal/view/input.rs".to_owned(),
                line:   Some(120),
                column: Some(5),
            },
            spans: vec![LinkSpan { row: 3, columns: 4..20 }, LinkSpan { row: 4, columns: 0..16 }],
        })
    );
    assert!(grid.link_at(10, 3).is_some());
    assert!(grid.link_at(15, 4).is_some());
    for (col, row) in [(0, 3), (3, 3), (16, 4), (19, 4)] {
        assert!(grid.link_at(col, row).is_none(), "unexpected match at ({col}, {row})");
    }
}

#[test]
fn link_at_keeps_hard_wrapped_rows_apart() {
    let mut grid = grid(20, 6);
    grid.feed(b"goto https://portus.dev/docs.\r\n");
    grid.feed(b"https://a.dev\r\n/x\r\n");
    assert_eq!(grid.row_text(0), "goto https://portus.");
    assert_eq!(grid.row_text(1), "dev/docs.");

    // Trailing punctuation is still trimmed off a wrapped URL.
    assert_eq!(
        grid.url_at(2, 1).as_deref(),
        Some("https://portus.dev/docs")
    );
    assert_eq!(grid.url_at(7, 1).as_deref(), Some("https://portus.dev/docs"));
    assert!(grid.url_at(8, 1).is_none());

    // A hard newline ends the logical line: the next row is not a continuation.
    assert_eq!(grid.url_at(3, 2).as_deref(), Some("https://a.dev"));
    assert!(grid.url_at(1, 3).is_none());
}

#[test]
fn link_at_opens_a_long_oauth_url_wrapped_over_four_rows_whole() {
    // A `colab-cli` authorization URL in a 225-column terminal, indented by
    // two columns: it soft-wraps over three full rows and a short fourth, and
    // only the first row carries the `https://` scheme.
    const URL: &str = concat!(
        "https://accounts.google.com/o/oauth2/auth?response_type=code",
        "&client_id=764086051850-6qr4p6gpi6hn506pt8ejug83di341hur.apps.googleusercontent.com",
        "&redirect_uri=https%3A%2F%2Fsdk.cloud.google.com%2Fapplicationdefaultauthcode.html",
        "&scope=openid+https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fuserinfo.profile",
        "+https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fuserinfo.email",
        "+https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcloud-platform",
        "+https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcollaboratory",
        "+https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file",
        "&state=BigdCvvpLC0paY7QhkOtSJruWCqOoK",
        "&code_challenge=kz9ISk-x8V796-D4OtPw0Rzeq24ym6wdPQbQMjdYoI",
        "&code_challenge_method=S256&prompt=consent&token_usage=remote&access_type=offline",
    );
    let mut grid = grid(225, 8);
    grid.feed(format!("  {URL}\r\n").as_bytes());
    assert_eq!(grid.row_text(0), format!("  {}", &URL[..223]));
    assert_eq!(grid.row_text(1), &URL[223..448]);
    assert_eq!(grid.row_text(2), &URL[448..673]);
    assert_eq!(grid.row_text(3), "ote&access_type=offline");

    for (col, row) in [(2, 0), (100, 0), (224, 0), (0, 1), (224, 1), (0, 2), (224, 2), (0, 3), (22, 3)] {
        assert_eq!(
            grid.url_at(col, row).as_deref(),
            Some(URL),
            "no whole link at ({col}, {row})"
        );
    }
    assert!(grid.url_at(0, 0).is_none(), "the indent is not part of the link");
    assert!(grid.url_at(23, 3).is_none(), "past the end of the link");
}

#[test]
fn link_at_across_wraps_keeps_wide_chars_whole() {
    // "你" spans cols 1..3 of the wrapped row; clicking either half is on it.
    let mut wide = grid(13, 4);
    wide.feed("https://a.dev/你好 ok\r\n".as_bytes());
    assert_eq!(wide.row_text(0), "https://a.dev");
    for (col, row) in [(0, 0), (12, 0), (0, 1), (1, 1), (2, 1), (3, 1), (4, 1)] {
        assert_eq!(
            wide.url_at(col, row).as_deref(),
            Some("https://a.dev/你好"),
            "no whole link at ({col}, {row})"
        );
    }
    assert!(wide.url_at(5, 1).is_none());
    assert!(wide.url_at(7, 1).is_none());

    // A wide char that does not fit at the row's end is pushed to the next
    // row behind a blank placeholder, which is not part of the text.
    let mut pushed = grid(14, 4);
    pushed.feed("https://a.dev你 ok\r\n".as_bytes());
    assert_eq!(pushed.row_text(0), "https://a.dev");
    assert_eq!(pushed.url_at(12, 0).as_deref(), Some("https://a.dev你"));
    assert_eq!(pushed.url_at(1, 1).as_deref(), Some("https://a.dev你"));
    assert!(pushed.url_at(2, 1).is_none());

    // Combining marks ride on the cell before them and stay in the URL.
    let mut combining = grid(30, 2);
    combining.feed("https://a.dev/cafe\u{301} ok\r\n".as_bytes());
    assert_eq!(
        combining.url_at(10, 0).as_deref(),
        Some("https://a.dev/cafe\u{301}")
    );
}

#[test]
fn export_text_joins_wrapped_lines_and_handles_wide_chars() {
    let mut grid = Grid::with_scrollback(GridSize { columns: 10, rows: 3 }, 50);
    grid.feed(b"first line\r\n1234567890abc\r\n");
    grid.feed("你好世界".as_bytes());
    let exported = grid.export_text();
    assert_eq!(exported, "first line\n1234567890abc\n你好世界");
}

#[test]
fn grid_feeds_kitty_and_sixel_graphics_emits_replies_and_clears() {
    let mut grid = Grid::new(GridSize { columns: 20, rows: 6 });
    grid.set_cell_size_px(10, 20);
    // 10x40 RGBA solid red -> 1 col x 2 rows
    let raw = vec![0xffu8, 0x00, 0x00, 0xff].repeat(10 * 40);
    let b64 = {
        let mut s = String::new();
        const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        for chunk in raw.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = *chunk.get(1).unwrap_or(&0) as u32;
            let b2 = *chunk.get(2).unwrap_or(&0) as u32;
            let triple = (b0 << 16) | (b1 << 8) | b2;
            s.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
            s.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
            s.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 0x3f) as usize] as char } else { '=' });
            s.push(if chunk.len() > 2 { TABLE[(triple & 0x3f) as usize] as char } else { '=' });
        }
        s
    };
    grid.feed(format!("\x1b_Ga=T,f=32,s=10,v=40,i=5;{b64}\x1b\\next").as_bytes());
    assert_eq!(grid.visible_images().len(), 1);
    assert!(grid.cursor().1 >= 1, "cursor advances below 2-row image");
    let replies: Vec<_> = grid
        .drain_events()
        .into_iter()
        .filter_map(|e| match e {
            alacritty_terminal::event::Event::PtyWrite(r) => Some(r),
            _ => None,
        })
        .collect();
    assert_eq!(replies, ["\x1b_Gi=5;OK\x1b\\"]);

    grid.clear_buffer();
    assert!(grid.visible_images().is_empty());
}

#[test]
fn last_command_output_extracts_text_between_osc133_prompts() {
    let mut grid = Grid::new(GridSize { columns: 40, rows: 10 });
    grid.feed(b"\x1b]133;A\x07");
    grid.feed(b"$ ls\r\n");
    grid.feed(b"alpha\r\nbeta\r\n");
    grid.feed(b"\x1b]133;A\x07");
    grid.feed(b"$ ");
    assert_eq!(grid.last_command_output().as_deref(), Some("alpha\nbeta"));
}
