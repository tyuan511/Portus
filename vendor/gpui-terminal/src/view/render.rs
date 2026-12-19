//! Drawing the grid directly onto a single GPUI canvas with a per-row
//! [`ShapedLine`] cache, avoiding per-frame `Div` tree construction and
//! flexbox layout across terminal cells.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use gpui_kit::{
    BorderStyle, Bounds, Corners, Context, CursorStyle, DispatchPhase, FontStyle, FontWeight,
    Hsla, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Render, ShapedLine, SharedString, StrikethroughStyle, Styled, TextAlign,
    TextRun, UnderlineStyle, Window, canvas, div, fill, outline, point, px, quad, rgb, rgba, size,
    transparent_black,
};

use super::metrics::{CellMetrics, terminal_font};
use super::{TerminalCursorStyle, TerminalPalette, TerminalView, palette};
use crate::graphics::VisibleImage;
use crate::grid::SearchHighlight;
use crate::{Grid, LinkSpan, SelectionSide, Transport};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CursorRender {
    Hidden,
    SolidBlock,
    HollowBlock,
    Bar,
    Underline,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CursorOverlay {
    HollowBlock,
    Bar,
    Underline,
}

const MAX_SHAPED_POOL_ENTRIES: usize = 160;

#[derive(Default)]
struct CachedRow {
    hash: Option<u64>,
    line: Option<Arc<ShapedLine>>,
}

/// Per-row shaped line cache owned by [`TerminalView`].
///
/// Combines a per-screen-row table (for zero-hash stationary frames) with a
/// content-addressed LRU pool so scrolling or streaming output reuses
/// previously shaped [`ShapedLine`]s in O(1) without calling CoreText again.
#[derive(Default)]
pub(super) struct RowRenderCache {
    revision:     Option<u64>,
    solid_cursor: bool,
    hovered_link: Option<Vec<LinkSpan>>,
    rows:         Vec<CachedRow>,
    pool:         HashMap<u64, (u64, Option<Arc<ShapedLine>>)>,
    pool_tick:    u64,
}

impl RowRenderCache {
    pub(super) fn clear(&mut self) {
        self.rows.clear();
        self.pool.clear();
        self.pool_tick = 0;
        self.revision = None;
    }

    pub(super) fn shrink_empty(&mut self) {
        self.clear();
        self.rows.shrink_to_fit();
        self.pool.shrink_to_fit();
    }

    pub(super) fn line(&self, row: usize) -> Option<&ShapedLine> {
        self.rows.get(row).and_then(|cached| cached.line.as_deref())
    }

    fn get_pooled(&mut self, hash: u64) -> Option<Option<Arc<ShapedLine>>> {
        if let Some((tick, line)) = self.pool.get_mut(&hash) {
            self.pool_tick = self.pool_tick.wrapping_add(1);
            *tick = self.pool_tick;
            return Some(line.clone());
        }
        None
    }

    fn insert_pooled(&mut self, hash: u64, line: Option<Arc<ShapedLine>>) {
        if self.pool.len() >= MAX_SHAPED_POOL_ENTRIES && !self.pool.contains_key(&hash) {
            let cutoff = self.pool_tick.saturating_sub((MAX_SHAPED_POOL_ENTRIES / 2) as u64);
            self.pool.retain(|_, (tick, _)| *tick > cutoff);
            if self.pool.len() >= MAX_SHAPED_POOL_ENTRIES {
                self.pool.clear();
            }
        }
        self.pool_tick = self.pool_tick.wrapping_add(1);
        self.pool.insert(hash, (self.pool_tick, line));
    }
}

struct UnshapedRow {
    row:  usize,
    hash: u64,
    text: String,
    runs: Vec<(RunStyle, usize)>,
}

struct CursorSnapshot {
    kind:     CursorOverlay,
    color:    u32,
    row:      usize,
    col:      usize,
    byte_idx: usize,
    width:    Pixels,
}

struct CursorOverlayPaint {
    kind:  CursorOverlay,
    color: u32,
    row:   usize,
    x:     Pixels,
    width: Pixels,
}

struct ScrollbarPaint {
    history_size:   usize,
    display_offset: usize,
    rows:           usize,
    color:          u32,
}

struct PreparedGrid {
    lines:       Vec<Option<Arc<ShapedLine>>>,
    images:      Vec<VisibleImage>,
    cell_width:  f32,
    line_height: Pixels,
    cursor:      Option<CursorOverlayPaint>,
    scrollbar:   Option<ScrollbarPaint>,
}

impl<T: Transport> Render for TerminalView<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_focus(window, cx);
        let metrics = self.cell_metrics(cx);
        let colors = self.style.palette;
        let cursor_render = if !self.focused {
            match self.style.cursor_style {
                TerminalCursorStyle::Block => CursorRender::HollowBlock,
                TerminalCursorStyle::Bar => CursorRender::Bar,
                TerminalCursorStyle::Underline => CursorRender::Underline,
            }
        }
        else if self.style.cursor_blink && !self.cursor_blink_on {
            CursorRender::Hidden
        }
        else {
            match self.style.cursor_style {
                TerminalCursorStyle::Block => CursorRender::SolidBlock,
                TerminalCursorStyle::Bar => CursorRender::Bar,
                TerminalCursorStyle::Underline => CursorRender::Underline,
            }
        };

        let view = cx.weak_entity();
        let view_for_events = view.clone();
        let grid_canvas = canvas(
            move |bounds, window, cx| {
                let mut prepared = None;
                let _ = view.update(cx, |view, _| {
                    view.fit(bounds);
                    prepared = Some(view.prepare_grid(metrics, cursor_render, window));
                });
                prepared
            },
            move |bounds, prepared, window, cx| {
                let view_move = view_for_events.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let _ = view_move.update(cx, |view, cx| {
                        view.on_window_mouse_move(event, window, cx);
                    });
                });
                let view_up = view_for_events.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let _ = view_up.update(cx, |view, cx| {
                        view.on_window_mouse_up(event, window, cx);
                    });
                });
                let Some(prepared) = prepared else {
                    return;
                };
                let origin = bounds.origin;
                let line_height = prepared.line_height;
                for (row_idx, line) in prepared.lines.iter().enumerate() {
                    let Some(line) = line else {
                        continue;
                    };
                    let row_origin = point(origin.x, origin.y + line_height * row_idx as f32);
                    let _ = line.paint_background(
                        row_origin,
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    let _ = line.paint(
                        row_origin,
                        line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
                for img in &prepared.images {
                    let image_bounds = Bounds::new(
                        point(
                            origin.x + px(img.col as f32 * prepared.cell_width),
                            origin.y + line_height * img.row_offset,
                        ),
                        size(
                            px(img.cols as f32 * prepared.cell_width),
                            line_height * img.rows as f32,
                        ),
                    );
                    let _ = window.paint_image(
                        bounds,
                        image_bounds,
                        Corners::default(),
                        img.image.clone(),
                        0,
                        false,
                    );
                }
                if let Some(cursor) = prepared.cursor {
                    let y = origin.y + line_height * cursor.row as f32;
                    let x = origin.x + cursor.x;
                    let quad = match cursor.kind {
                        CursorOverlay::Bar => fill(
                            Bounds::new(point(x, y), size(px(2.), line_height)),
                            rgb(cursor.color),
                        ),
                        CursorOverlay::Underline => fill(
                            Bounds::new(
                                point(x, y + line_height - px(2.)),
                                size(cursor.width, px(2.)),
                            ),
                            rgb(cursor.color),
                        ),
                        CursorOverlay::HollowBlock => outline(
                            Bounds::new(point(x, y), size(cursor.width, line_height)),
                            rgb(cursor.color),
                            BorderStyle::Solid,
                        ),
                    };
                    window.paint_quad(quad);
                }
                if let Some(sb) = prepared.scrollbar
                    && sb.history_size > 0
                    && sb.display_offset > 0
                    && let Some((thumb_y, thumb_h)) =
                        scrollbar_thumb_metrics(bounds, sb.history_size, sb.display_offset, sb.rows)
                {
                    let thumb_bounds = Bounds::new(
                        point(bounds.right() - px(6.), px(thumb_y)),
                        size(px(4.), px(thumb_h)),
                    );
                    window.paint_quad(quad(
                        thumb_bounds,
                        px(2.),
                        rgba((sb.color << 8) | 0x58),
                        px(0.),
                        transparent_black(),
                        BorderStyle::default(),
                    ));
                }
            },
        )
        .size_full();

        let cursor_style = if self.hovered_link.is_some() {
            CursorStyle::PointingHand
        }
        else if self.mouse_reporting() {
            CursorStyle::Arrow
        }
        else {
            CursorStyle::IBeam
        };

        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(cursor_style)
            .track_focus(&self.focus)
            .bg(rgba(
                (colors.background << 8) | (self.style.background_alpha * 255.).round() as u32,
            ))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_left_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_middle_down))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_middle_up))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_down))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_right_up))
            .on_scroll_wheel(cx.listener(Self::on_scroll))
            .on_key_up(cx.listener(Self::on_key_up))
            .on_drop(cx.listener(Self::on_drop_paths))
            .child(grid_canvas)
    }
}

impl<T: Transport> TerminalView<T> {
    fn prepare_grid(
        &mut self,
        metrics: CellMetrics,
        cursor_render: CursorRender,
        window: &mut Window,
    ) -> PreparedGrid {
        let base_font = terminal_font(&self.style);
        let font_size = self.style.font_size;
        let line_height = px(metrics.height);
        let cell_width = metrics.width;
        let colors = self.style.palette;
        let cache = &mut self.row_cache;

        // Hold the grid lock ONLY to hash visible rows and extract unshaped text
        // runs for cache misses; CoreText `shape_line` runs after releasing the lock
        // so UI text shaping never blocks PTY/SSH reader threads.
        let (to_shape, cursor_snapshot, images, scrollbar_info) = self.terminal.with_grid(|grid| {
            let row_count = grid.size().rows;
            let history_size = grid.history_size();
            let display_offset = grid.display_offset();
            let cursor = grid.cursor_in_view();
            let solid_cursor = cursor_render == CursorRender::SolidBlock;
            let hovered_changed = cache.hovered_link != self.hovered_link;
            // Only a solid block is baked into the shaped text. When the grid
            // is unchanged, blinking can affect at most the current cursor row.
            let rows_to_check = if cache.revision != Some(grid.revision()) || hovered_changed {
                0..row_count
            }
            else if cache.solid_cursor != solid_cursor
                && let Some((_, row)) = cursor
            {
                row..row + 1
            }
            else {
                0..0
            };

            cache.rows.resize_with(row_count, CachedRow::default);
            let mut to_shape = Vec::new();
            if !rows_to_check.is_empty() {
                let selection = grid.selection_range();
                let triggers = &self.style.triggers;
                for row in rows_to_check {
                    let block_cursor_col = cursor.filter(|&(_, r)| solid_cursor && row == r)
                                                 .map(|(col, _)| col);
                    let selected_columns = grid.selected_columns(row, selection);
                    let hovered_cols = self
                        .hovered_link
                        .as_ref()
                        .and_then(|spans| spans.iter().find(|span| span.row == row))
                        .map(|span| &span.columns);
                    let trigger_colors = if triggers.has_colors() {
                        row_trigger_colors(grid, row, triggers)
                    } else {
                        Vec::new()
                    };
                    let hash = hash_row(
                        grid,
                        row,
                        block_cursor_col,
                        &colors,
                        &selected_columns,
                        hovered_cols,
                        &trigger_colors,
                    );
                    if cache.rows[row].hash == Some(hash) {
                        continue;
                    }
                    if let Some(pooled) = cache.get_pooled(hash) {
                        cache.rows[row].line = pooled;
                        cache.rows[row].hash = Some(hash);
                    }
                    else if let Some((text, runs)) = extract_row_runs(
                        grid,
                        row,
                        block_cursor_col,
                        &colors,
                        &selected_columns,
                        hovered_cols,
                        &trigger_colors,
                    ) {
                        to_shape.push(UnshapedRow { row, hash, text, runs });
                    }
                    else {
                        cache.rows[row].line = None;
                        cache.rows[row].hash = Some(hash);
                        cache.insert_pooled(hash, None);
                    }
                }
            }

            let cursor_snapshot = cursor.and_then(|(col, row)| {
                let kind = match cursor_render {
                    CursorRender::HollowBlock => CursorOverlay::HollowBlock,
                    CursorRender::Bar => CursorOverlay::Bar,
                    CursorRender::Underline => CursorOverlay::Underline,
                    CursorRender::SolidBlock | CursorRender::Hidden => return None,
                };
                let mut is_wide = false;
                let mut byte_idx = 0usize;
                for (c_idx, cell) in grid.row_cells(row).enumerate() {
                    if c_idx == col {
                        is_wide = cell.flags.contains(Flags::WIDE_CHAR);
                        break;
                    }
                    if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                        continue;
                    }
                    let ch = if cell.c == '\0' { ' ' } else { cell.c };
                    byte_idx += ch.len_utf8();
                }
                let width = px(if is_wide { cell_width * 2. } else { cell_width });
                Some(CursorSnapshot { kind,
                                      color: colors.cursor.unwrap_or(colors.foreground),
                                      row,
                                      col,
                                      byte_idx,
                                      width })
            });
            let images = grid.visible_images();
            cache.revision = Some(grid.revision());
            cache.solid_cursor = solid_cursor;
            cache.hovered_link = self.hovered_link.clone();
            (to_shape, cursor_snapshot, images, (history_size, display_offset, row_count))
        });

        // Shape cache-missed rows outside the grid mutex.
        if !to_shape.is_empty() {
            let text_system = window.text_system();
            let mut text_runs: Vec<TextRun> = Vec::with_capacity(8);
            for item in to_shape {
                text_runs.clear();
                for (style, len) in item.runs {
                    let flags = Flags::from_bits_truncate(style.style_bits);
                    let mut run_font = base_font.clone();
                    if flags.contains(Flags::BOLD) {
                        run_font.weight = FontWeight::BOLD;
                    }
                    if flags.contains(Flags::ITALIC) {
                        run_font.style = FontStyle::Italic;
                    }
                    let fg: Hsla = rgb(style.foreground).into();
                    let underline = flags
                        .intersects(Flags::ALL_UNDERLINES)
                        .then(|| UnderlineStyle {
                            thickness: if flags.contains(Flags::DOUBLE_UNDERLINE) {
                                px(2.)
                            } else {
                                px(1.)
                            },
                            color: Some(rgb(style.underline_color.unwrap_or(style.foreground)).into()),
                            wavy: flags.intersects(
                                Flags::UNDERCURL | Flags::DOTTED_UNDERLINE | Flags::DASHED_UNDERLINE,
                            ),
                        });
                    let strikethrough =
                        flags.contains(Flags::STRIKEOUT).then(|| StrikethroughStyle {
                            thickness: px(1.),
                            color:     Some(fg),
                        });
                    text_runs.push(TextRun { len,
                                             font: run_font,
                                             color: fg,
                                             background_color: style.background.map(|bg| rgb(bg).into()),
                                             underline,
                                             strikethrough });
                }
                let shaped = Arc::new(text_system.shape_line(
                    SharedString::from(item.text),
                    font_size,
                    &text_runs,
                    None,
                ));
                cache.rows[item.row].line = Some(Arc::clone(&shaped));
                cache.rows[item.row].hash = Some(item.hash);
                cache.insert_pooled(item.hash, Some(shaped));
            }
        }

        let cursor_paint = cursor_snapshot.map(|snap| {
            let x = cache
                .rows
                .get(snap.row)
                .and_then(|r| r.line.as_deref())
                .filter(|shaped| snap.byte_idx <= shaped.len())
                .map(|shaped| shaped.x_for_index(snap.byte_idx))
                .unwrap_or_else(|| px(snap.col as f32 * cell_width));
            CursorOverlayPaint { kind:  snap.kind,
                                 color: snap.color,
                                 row:   snap.row,
                                 x,
                                 width: snap.width }
        });

        let lines = cache.rows.iter().map(|cached| cached.line.clone()).collect();
        let (history_size, display_offset, rows) = scrollbar_info;
        let scrollbar = (history_size > 0 && display_offset > 0).then_some(ScrollbarPaint {
            history_size,
            display_offset,
            rows,
            color: colors.foreground,
        });
        PreparedGrid { lines,
                       images,
                       cell_width,
                       line_height,
                       cursor: cursor_paint,
                       scrollbar }
    }
}

/// Maps a row-local horizontal pixel offset `offset_x` to the grid column and
/// half-cell side, using the shaped line's actual glyph positions when
/// available so CJK/emoji/fallback glyphs align with the mouse pointer.
pub(super) fn column_and_side_for_x(
    grid: &Grid,
    row: usize,
    offset_x: Pixels,
    line: Option<&ShapedLine>,
    cell_width: f32,
) -> (usize, SelectionSide) {
    let columns = grid.size().columns;
    let last_col = columns.saturating_sub(1);
    let x = f32::from(offset_x);
    if x <= 0. || columns == 0 {
        return (0, SelectionSide::Left);
    }
    if let Some(shaped) = line {
        let mut byte_idx = 0usize;
        let mut shaped_end_col = 0usize;
        for (col, cell) in grid.row_cells(row).enumerate() {
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let ch = if cell.c == '\0' { ' ' } else { cell.c };
            let ch_len = ch.len_utf8();
            if byte_idx + ch_len > shaped.len() {
                break;
            }
            let left_x = f32::from(shaped.x_for_index(byte_idx));
            let right_x = f32::from(shaped.x_for_index(byte_idx + ch_len));
            let is_wide = cell.flags.contains(Flags::WIDE_CHAR);
            let next_col = if is_wide {
                (col + 2).min(columns)
            }
            else {
                (col + 1).min(columns)
            };
            if x < right_x {
                let mid_x = (left_x + right_x) * 0.5;
                if is_wide {
                    return if x <= mid_x {
                        (col, SelectionSide::Left)
                    }
                    else {
                        ((col + 1).min(last_col), SelectionSide::Right)
                    };
                }
                return if x <= mid_x {
                    (col, SelectionSide::Left)
                }
                else {
                    (col, SelectionSide::Right)
                };
            }
            byte_idx += ch_len;
            shaped_end_col = next_col;
        }
        if shaped_end_col >= columns {
            return (last_col, SelectionSide::Right);
        }
        let extra_x = (x - f32::from(shaped.width)).max(0.);
        let extra_cols = (extra_x / cell_width) as usize;
        let col = shaped_end_col + extra_cols;
        if col >= columns {
            return (last_col, SelectionSide::Right);
        }
        let frac = extra_x - extra_cols as f32 * cell_width;
        let side = if frac <= cell_width * 0.5 {
            SelectionSide::Left
        }
        else {
            SelectionSide::Right
        };
        return (col, side);
    }

    let grid_width = columns as f32 * cell_width;
    if x >= grid_width {
        return (last_col, SelectionSide::Right);
    }
    let col = (x / cell_width) as usize;
    let frac = x - col as f32 * cell_width;
    let side = if frac <= cell_width * 0.5 {
        SelectionSide::Left
    }
    else {
        SelectionSide::Right
    };
    (col.min(last_col), side)
}

#[inline]
fn fnv_mix(mut hash: u64, val: u64) -> u64 {
    hash ^= val;
    hash.wrapping_mul(0x100000001b3)
}

#[inline]
fn style_flags_bits(flags: Flags) -> u16 {
    (flags
        & (Flags::BOLD
            | Flags::ITALIC
            | Flags::DIM
            | Flags::HIDDEN
            | Flags::ALL_UNDERLINES
            | Flags::STRIKEOUT))
        .bits()
}

struct CellAppearance {
    foreground:      u32,
    background:      Option<u32>,
    style_bits:      u16,
    underline_color: Option<u32>,
}

fn row_trigger_colors(
    grid: &Grid,
    row: usize,
    triggers: &crate::TriggerSet,
) -> Vec<Option<u32>> {
    let cols = grid.size().columns;
    let mut row_text = String::with_capacity(cols);
    let mut col_starts = Vec::with_capacity(cols);
    for cell in grid.row_cells(row) {
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            col_starts.push(usize::MAX);
            continue;
        }
        col_starts.push(row_text.len());
        row_text.push(if cell.c == '\0' { ' ' } else { cell.c });
    }
    triggers.row_highlight_colors(&row_text, &col_starts)
}

fn resolve_cell_appearance(
    cell: &alacritty_terminal::term::cell::Cell,
    is_solid_cursor: bool,
    selected: bool,
    hovered_link: bool,
    search_hl: SearchHighlight,
    trigger_color: Option<u32>,
    colors: &TerminalPalette,
) -> CellAppearance {
    let inverse = cell.flags.contains(Flags::INVERSE);
    let has_hyperlink = cell.has_hyperlink();
    let (mut foreground, mut background) = cell_colors(
        palette::resolve(cell.fg, true, colors),
        palette::resolve(cell.bg, false, colors),
        inverse,
        is_solid_cursor,
        selected,
        colors,
    );
    let mut trigger_bg = false;
    if !selected && !is_solid_cursor {
        match search_hl {
            SearchHighlight::Active => {
                foreground = 0x111111;
                background = 0xffd60a;
            }
            SearchHighlight::Match => {
                foreground = 0xffffff;
                background = 0x5e4a18;
            }
            SearchHighlight::None => {
                if let Some(color) = trigger_color {
                    foreground = color;
                    background = blend_rgb(background, color, 0.22);
                    trigger_bg = true;
                } else if cell.flags.contains(Flags::DIM) {
                    foreground = palette::dim_rgb(foreground, background);
                }
            }
        }
    }
    if cell.flags.contains(Flags::HIDDEN) && !selected && !is_solid_cursor {
        foreground = background;
    }
    let draw_background = inverse
        || is_solid_cursor
        || selected
        || search_hl != SearchHighlight::None
        || trigger_bg
        || cell.bg != Color::Named(NamedColor::Background);
    let background = draw_background.then_some(background);
    let mut style_bits = style_flags_bits(cell.flags);
    if trigger_bg {
        style_bits |= Flags::BOLD.bits();
    }
    if has_hyperlink || hovered_link {
        style_bits |= Flags::UNDERLINE.bits();
    }
    let underline_color = cell
        .underline_color()
        .map(|color| palette::resolve(color, true, colors));
    CellAppearance { foreground,
                     background,
                     style_bits,
                     underline_color }
}

fn blend_rgb(base: u32, tint: u32, alpha: f32) -> u32 {
    let inv = 1.0 - alpha;
    let r = ((((base >> 16) & 0xff) as f32) * inv + (((tint >> 16) & 0xff) as f32) * alpha)
        .round()
        .clamp(0.0, 255.0) as u32;
    let g = ((((base >> 8) & 0xff) as f32) * inv + (((tint >> 8) & 0xff) as f32) * alpha)
        .round()
        .clamp(0.0, 255.0) as u32;
    let b = (((base & 0xff) as f32) * inv + ((tint & 0xff) as f32) * alpha)
        .round()
        .clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | b
}

fn hash_row(
    grid: &Grid,
    row: usize,
    block_cursor_col: Option<usize>,
    colors: &TerminalPalette,
    selected_columns: &Range<usize>,
    hovered_cols: Option<&Range<usize>>,
    trigger_colors: &[Option<u32>],
) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut search = grid.search_highlights_for_row(row);
    for (column, cell) in grid.row_cells(row).enumerate() {
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let is_solid_cursor = block_cursor_col == Some(column);
        let selected = selected_columns.contains(&column)
            || (cell.flags.contains(Flags::WIDE_CHAR) && selected_columns.contains(&(column + 1)));
        let hovered = hovered_cols.is_some_and(|cols| cols.contains(&column));
        let search_hl = search.advance_to(column);
        let trig_color = trigger_colors.get(column).copied().flatten();
        let app = resolve_cell_appearance(
            cell,
            is_solid_cursor,
            selected,
            hovered,
            search_hl,
            trig_color,
            colors,
        );
        let bg_tag: u64 = match app.background {
            Some(bg) => 0x1_0000_0000 | u64::from(bg),
            None => 0,
        };
        let ul_tag: u64 = match app.underline_color {
            Some(ul) => 0x1_0000_0000 | u64::from(ul),
            None => 0,
        };
        hash = fnv_mix(hash, u64::from(cell.c as u32) | (u64::from(app.style_bits) << 32));
        hash = fnv_mix(hash, u64::from(app.foreground) | (bg_tag << 24));
        hash = fnv_mix(hash, ul_tag);
    }
    hash
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RunStyle {
    foreground:      u32,
    background:      Option<u32>,
    style_bits:      u16,
    underline_color: Option<u32>,
}

fn extract_row_runs(
    grid: &Grid,
    row: usize,
    block_cursor_col: Option<usize>,
    colors: &TerminalPalette,
    selected_columns: &Range<usize>,
    hovered_cols: Option<&Range<usize>>,
    trigger_colors: &[Option<u32>],
) -> Option<(String, Vec<(RunStyle, usize)>)> {
    let cols = grid.size().columns;
    let mut search = grid.search_highlights_for_row(row);
    let mut text = String::with_capacity(cols);
    let mut runs: Vec<(RunStyle, usize)> = Vec::with_capacity(8);
    let mut last_visible_byte = 0usize;

    for (column, cell) in grid.row_cells(row).enumerate() {
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let is_solid_cursor = block_cursor_col == Some(column);
        let selected = selected_columns.contains(&column)
            || (cell.flags.contains(Flags::WIDE_CHAR) && selected_columns.contains(&(column + 1)));
        let hovered = hovered_cols.is_some_and(|cols| cols.contains(&column));
        let search_hl = search.advance_to(column);
        let trig_color = trigger_colors.get(column).copied().flatten();
        let has_hyperlink = cell.has_hyperlink();
        let app = resolve_cell_appearance(
            cell,
            is_solid_cursor,
            selected,
            hovered,
            search_hl,
            trig_color,
            colors,
        );
        let style = RunStyle { foreground:      app.foreground,
                               background:      app.background,
                               style_bits:      app.style_bits,
                               underline_color: app.underline_color, };

        let ch = if cell.c == '\0' { ' ' } else { cell.c };
        let ch_len = ch.len_utf8();
        text.push(ch);

        let is_blank_cell = ch == ' '
            && app.background.is_none()
            && !cell.flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
            && !has_hyperlink
            && !hovered;
        if !is_blank_cell {
            last_visible_byte = text.len();
        }

        match runs.last_mut() {
            Some((last_style, len)) if *last_style == style => *len += ch_len,
            _ => runs.push((style, ch_len)),
        }
    }

    if last_visible_byte == 0 {
        return None;
    }

    if last_visible_byte < text.len() {
        text.truncate(last_visible_byte);
        let mut remaining = last_visible_byte;
        let mut kept = 0usize;
        for (_, len) in &mut runs {
            if remaining == 0 {
                break;
            }
            if *len > remaining {
                *len = remaining;
            }
            remaining -= *len;
            kept += 1;
        }
        runs.truncate(kept);
    }

    Some((text, runs))
}

/// A cell's foreground and background: its own, inverted when it asks to
/// be; then the cursor's and the selection's - the palette's colour behind
/// the cell when it sets one, else the cell's colours swapped.
pub(super) fn cell_colors(
    foreground: u32,
    background: u32,
    inverse: bool,
    cursor: bool,
    selected: bool,
    colors: &TerminalPalette,
) -> (u32, u32) {
    let (mut foreground, mut background) = if inverse {
        (background, foreground)
    }
    else {
        (foreground, background)
    };
    let mut mark = |active: bool, color: Option<u32>| {
        if !active {
            return;
        }
        match color {
            Some(color) => background = color,
            None => std::mem::swap(&mut foreground, &mut background),
        }
    };
    mark(selected, colors.selection);
    mark(cursor, colors.cursor);
    (foreground, background)
}

pub(super) fn scrollbar_thumb_metrics(
    bounds: Bounds<Pixels>,
    history_size: usize,
    display_offset: usize,
    rows: usize,
) -> Option<(f32, f32)> {
    if history_size == 0 || rows == 0 {
        return None;
    }
    let pad = 4.0f32;
    let total_h = f32::from(bounds.size.height);
    let track_h = (total_h - pad * 2.0).max(1.0);
    let total_lines = (rows + history_size) as f32;
    let thumb_h = ((rows as f32 / total_lines) * track_h).clamp(24.0, track_h);
    let scrollable = (track_h - thumb_h).max(0.0);
    let frac = ((history_size.saturating_sub(display_offset)) as f32 / history_size as f32)
        .clamp(0.0, 1.0);
    let thumb_y = f32::from(bounds.origin.y) + pad + frac * scrollable;
    Some((thumb_y, thumb_h))
}

#[cfg(test)]
mod tests;
