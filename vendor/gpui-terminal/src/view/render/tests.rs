//! A cell's colours: inverse, the cursor and the selection.

use super::cell_colors;
use crate::TerminalPalette;

const FG: u32 = 0x111111;
const BG: u32 = 0xEEEEEE;

fn swapping() -> TerminalPalette {
    TerminalPalette::default()
}

fn coloured() -> TerminalPalette {
    TerminalPalette { cursor: Some(0x00FF00),
                      selection: Some(0x0000FF),
                      ..TerminalPalette::default() }
}

#[test]
fn a_plain_cell_keeps_its_colours() {
    assert_eq!(cell_colors(FG, BG, false, false, false, &coloured()),
               (FG, BG));
}

#[test]
fn without_palette_colours_the_cursor_and_selection_swap_the_cell() {
    assert_eq!(cell_colors(FG, BG, false, true, false, &swapping()),
               (BG, FG));
    assert_eq!(cell_colors(FG, BG, false, false, true, &swapping()),
               (BG, FG));
    assert_eq!(cell_colors(FG, BG, true, false, false, &swapping()),
               (BG, FG),
               "inverse");
}

#[test]
fn palette_colours_go_behind_the_cursor_and_selection() {
    assert_eq!(cell_colors(FG, BG, false, true, false, &coloured()),
               (FG, 0x00FF00));
    assert_eq!(cell_colors(FG, BG, false, false, true, &coloured()),
               (FG, 0x0000FF));
    assert_eq!(cell_colors(FG, BG, false, true, true, &coloured()),
               (FG, 0x00FF00),
               "the cursor shows over a selection");
}

#[gpui_kit::test]
fn cached_frames_follow_cursor_grid_and_style_changes(cx: &mut gpui_kit::TestAppContext) {
    use super::{CursorRender, hash_row};
    use crate::view::tests::{FakeTransport, harness};
    use crate::{GridSize, TerminalView};

    let (harness, mut vis) = harness(cx);
    vis.update(|window, cx| harness.view.update(cx, |view, cx| {
        let metrics = view.cell_metrics(cx);
        let mut check = |view: &mut TerminalView<FakeTransport>, mode| {
            let prepared = view.prepare_grid(metrics, mode, window);
            view.terminal.with_grid(|grid| {
                let cursor = grid.cursor_in_view().filter(|_| mode == CursorRender::SolidBlock);
                assert_eq!(prepared.lines.len(), grid.size().rows);
                for (row, cached) in view.row_cache.rows.iter().enumerate() {
                    let block = cursor.filter(|&(_, r)| r == row).map(|(col, _)| col);
                    let selected = grid.selected_columns(row, grid.selection_range());
                    assert_eq!(cached.hash,
                               Some(hash_row(grid, row, block, &view.style.palette, &selected)),
                               "stale render cache on row {row}");
                }
            });
        };
        view.terminal.resize(GridSize { columns: 20, rows: 3 }).unwrap();
        view.terminal.with_grid_mut(|g| g.feed(b"alpha\r\nbeta\r\nalpha\r\ngamma"));
        check(view, CursorRender::SolidBlock);
        check(view, CursorRender::Hidden);
        check(view, CursorRender::Bar);
        check(view, CursorRender::SolidBlock);

        view.terminal.with_grid_mut(|g| g.feed(b"!"));
        view.terminal.take_dirty();
        check(view, CursorRender::SolidBlock);
        view.terminal.start_search("alpha");
        check(view, CursorRender::Hidden);
        view.terminal.with_grid_mut(|g| g.start_line_selection(0, 1));
        check(view, CursorRender::Hidden);
        assert!(view.terminal.with_grid_mut(|g| g.scroll_display(1)));
        check(view, CursorRender::Hidden);
        view.terminal.resize(GridSize { columns: 24, rows: 4 }).unwrap();
        check(view, CursorRender::Hidden);

        let palette = TerminalPalette { foreground: 0xabcdef, ..view.style.palette };
        view.set_style(view.style.clone().palette(palette), cx);
        check(view, CursorRender::Hidden);
    }));
}
