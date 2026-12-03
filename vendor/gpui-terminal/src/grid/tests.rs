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
                              col_end:   2, },
                SearchMatch { line:      -1,
                              col_start: 5,
                              col_end:   6, }]);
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
                              col_end:   1, }]);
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
