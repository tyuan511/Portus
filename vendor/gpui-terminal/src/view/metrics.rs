//! The size of one cell, and the arithmetic between pixels and cells.

use gpui_kit::{App, Font, FontFallbacks, FontFeatures, Pixels, Point, Size, font};

use super::TerminalStyle;
use crate::consts::FALLBACK_CELL_WIDTH;
use crate::{GridSize, SelectionSide};

/// One cell's size in pixels, measured from the font rather than guessed.
///
/// An overestimate reports more rows than fit, so whatever the program draws
/// at what it thinks is the bottom - an input box, a status line - lands
/// below the pane and never shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CellMetrics {
    pub(crate) width:  f32,
    pub(crate) height: f32,
}

pub(crate) fn terminal_font(style: &TerminalStyle) -> Font {
    let mut base = font(style.font_family.clone());
    if !style.ligatures {
        base.features = FontFeatures::disable_ligatures();
    }
    if !style.font_fallbacks.is_empty() {
        base.fallbacks = Some(FontFallbacks::from_fonts(style.font_fallbacks.clone()));
    }
    base
}

impl CellMetrics {
    pub(crate) fn measure(style: &TerminalStyle, cx: &App) -> Self {
        let text_system = cx.text_system();
        let font_id = text_system.resolve_font(&terminal_font(style));
        let width = text_system.em_advance(font_id, style.font_size)
                               .map_or(FALLBACK_CELL_WIDTH, f32::from);
        let base_height = line_height(f32::from(text_system.ascent(font_id, style.font_size)),
                                      f32::from(text_system.descent(font_id, style.font_size)));
        let height = match style.line_height {
            Some(factor) if factor.is_finite() && factor > 0. => {
                (f32::from(style.font_size) * factor).ceil()
                                                     .max(base_height)
            }
            _ => base_height,
        };
        Self { width: width.max(1.),
               height }
    }

    /// How many whole cells fit in `bounds` - at least one each way, so a
    /// pane collapsed to nothing still leaves the program a terminal.
    pub(crate) fn grid_size(self, bounds: Size<Pixels>) -> GridSize {
        GridSize { columns: cells_in(f32::from(bounds.width), self.width).max(1),
                   rows:    cells_in(f32::from(bounds.height), self.height).max(1), }
    }

    /// The cell under `offset` (relative to the grid's top-left corner),
    /// clamped into a grid of `size`.
    #[cfg(test)]
    pub(crate) fn cell_at(self, offset: Point<Pixels>, size: GridSize) -> (usize, usize) {
        let column = cells_in(f32::from(offset.x), self.width);
        let row = cells_in(f32::from(offset.y), self.height);
        (column.min(size.columns.saturating_sub(1)), row.min(size.rows.saturating_sub(1)))
    }

    /// The cell and half-cell side (`Left`/`Right`) under `offset` (relative to
    /// the grid's top-left corner), clamped into a grid of `size`.
    pub(crate) fn cell_with_side(
        self,
        offset: Point<Pixels>,
        size: GridSize,
    ) -> (usize, usize, SelectionSide) {
        let x = f32::from(offset.x);
        let y = f32::from(offset.y);
        let row = cells_in(y, self.height).min(size.rows.saturating_sub(1));
        let last_col = size.columns.saturating_sub(1);
        if x <= 0. || size.columns == 0 {
            return (0, row, SelectionSide::Left);
        }
        let grid_width = size.columns as f32 * self.width;
        if x >= grid_width {
            return (last_col, row, SelectionSide::Right);
        }
        let column = cells_in(x, self.width).min(last_col);
        let frac = x - column as f32 * self.width;
        let side = if frac <= self.width * 0.5 {
            SelectionSide::Left
        }
        else {
            SelectionSide::Right
        };
        (column, row, side)
    }

    pub(crate) fn pixels_to_lines(self, pixels: Pixels) -> f32 {
        f32::from(pixels) / self.height
    }
}

/// A row's height: the font's ascent and descent together, rounded up to a
/// whole pixel, so a glyph's descender can't reach into the row below and
/// rows don't drift apart over a tall grid.
///
/// The descent is taken by size. Platforms disagree on its sign: macOS's
/// text system reports it negative (below the baseline), so adding it as
/// given made every row shorter than its glyphs - lines overlapping, as if
/// squashed together.
pub(crate) fn line_height(ascent: f32, descent: f32) -> f32 {
    (ascent + descent.abs()).ceil().max(1.)
}

/// How many whole cells fit in `length`; a negative length (a point left of
/// or above the grid) fits none.
fn cells_in(length: f32, cell: f32) -> usize {
    (length.max(0.) / cell) as usize
}

#[cfg(test)]
mod tests;
