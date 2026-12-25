//! Output-to-cells parsing, backed by `alacritty_terminal`: feed raw bytes
//! into a VT/ANSI parser, read back the cell grid and the events the running
//! program raised (title changes, clipboard requests, bell, OSC notifications,
//! progress bars, shell integration markers, and replies it expects written back).

use std::ops::Range;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionRange, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags, LineLength};
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::vte::ansi::{Processor, Rgb};

use crate::graphics::{GraphicsState, VisibleImage};
use crate::keys::KeyModes;
use crate::osc::{GraphicsEscape, OscEvent, OscScanner, ShellMark};
use crate::view::TerminalPalette;

mod links;
pub use links::{LinkKind, LinkMatch, LinkSpan};

mod search;
pub use search::{SearchMatch, SearchOptions};
pub(crate) use search::SearchHighlight;
use search::SearchHighlights;

const MAX_PROMPT_MARKS: usize = 512;
const SYNC_UPDATE_TIMEOUT: Duration = Duration::from_millis(80);

/// Which half of a cell a selection anchor or endpoint falls on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelectionSide {
    Left,
    Right,
}

impl SelectionSide {
    fn into_alacritty(self) -> Side {
        match self {
            Self::Left => Side::Left,
            Self::Right => Side::Right,
        }
    }
}

/// A terminal's visible size, in columns and rows. Scrollback beyond `rows`
/// is tracked by the grid; [`Grid::scroll_display`] moves the visible rows
/// into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GridSize {
    pub columns: usize,
    pub rows:    usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

/// Forwards `alacritty_terminal` events to a channel the grid drains after
/// each feed. `EventListener::send_event` takes `&self`, so a channel - not a
/// `Vec` - is the simplest way to record them without a lock.
#[derive(Clone)]
pub(crate) struct EventForwarder(mpsc::Sender<Event>);

impl EventListener for EventForwarder {
    fn send_event(&self, event: Event) {
        // The receiver lives in the same `Grid`, so it outlives every send.
        let _ = self.0.send(event);
    }
}

/// One terminal's parsed state.
pub struct Grid {
    term:              Term<EventForwarder>,
    parser:            Processor,
    events:            mpsc::Receiver<Event>,
    osc_scanner:       OscScanner,
    osc_events:        Vec<OscEvent>,
    /// Recorded OSC 133;A prompt start lines (adjusted as scrollback grows).
    prompt_marks:      Vec<i32>,
    search_highlights: SearchHighlights,
    graphics:          GraphicsState,
    pty_replies:       Vec<String>,
    /// Current theme palette used to answer OSC 10/11/12/4 color queries.
    palette:           TerminalPalette,
    /// Measured cell size in pixels for XTWINOPS text-area size queries.
    cell_size_px:      (u16, u16),
    /// Timestamp when DECSET 2026 synchronized output started, for timeout guard.
    sync_started:      Option<Instant>,
    /// Visible state version, shared by independent view caches and the repaint pump.
    revision:          u64,
    notified_revision: u64,
}

impl Grid {
    pub fn new(size: GridSize) -> Self {
        let config = TermConfig { kitty_keyboard: true,
                                  ..TermConfig::default() };
        Self::with_config(size, config)
    }

    pub fn with_scrollback(size: GridSize, scrolling_history: usize) -> Self {
        let config = TermConfig { scrolling_history,
                                  kitty_keyboard: true,
                                  ..TermConfig::default() };
        Self::with_config(size, config)
    }

    fn with_config(size: GridSize, config: TermConfig) -> Self {
        let (tx, rx) = mpsc::channel();
        let term = Term::new(config, &size, EventForwarder(tx));
        Self { term,
               parser: Processor::new(),
               events: rx,
               osc_scanner: OscScanner::default(),
               osc_events: Vec::new(),
               prompt_marks: Vec::new(),
               search_highlights: SearchHighlights::default(),
               graphics: GraphicsState::default(),
               pty_replies: Vec::new(),
               palette: TerminalPalette::default(),
               cell_size_px: (8, 16),
               sync_started: None,
               revision: 0,
               notified_revision: 0 }
    }

    /// Updates the maximum scrollback history retained by this grid.
    pub fn set_scrollback(&mut self, scrolling_history: usize) {
        let config = TermConfig { scrolling_history,
                                  kitty_keyboard: true,
                                  ..TermConfig::default() };
        self.term.set_options(config);
        self.mark_dirty();
    }

    pub fn set_palette(&mut self, palette: TerminalPalette) {
        self.palette = palette;
    }

    pub fn set_cell_size_px(&mut self, width: u16, height: u16) {
        self.cell_size_px = (width.max(1), height.max(1));
    }

    pub(crate) fn color_for_request(&self, index: usize) -> Rgb {
        crate::view::rgb_for_index(index, &self.palette)
    }

    pub(crate) fn window_size(&self) -> WindowSize {
        WindowSize { num_lines:   self.term.screen_lines().min(u16::MAX as usize) as u16,
                     num_cols:    self.term.columns().min(u16::MAX as usize) as u16,
                     cell_width:  self.cell_size_px.0,
                     cell_height: self.cell_size_px.1, }
    }

    /// Parses `bytes` - raw program output - into the grid.
    pub fn feed(&mut self, bytes: &[u8]) {
        let prev_sync = self.term.mode().contains(TermMode::SYNC_UPDATE);

        let mut new_osc = Vec::new();
        let mut new_graphics = Vec::new();
        self.osc_scanner
            .advance_with_graphics(bytes, &mut new_osc, &mut new_graphics);

        if new_graphics.is_empty() {
            self.advance_parser_slice(bytes);
        }
        else {
            let mut pos = 0usize;
            for escape in new_graphics {
                let end = escape.end_offset().min(bytes.len());
                if end > pos {
                    self.advance_parser_slice(&bytes[pos..end]);
                    pos = end;
                }
                let cursor_point = self.term.grid().cursor.point;
                let cursor = (cursor_point.line.0, cursor_point.column.0);
                let screen_cols = self.term.columns();
                let cell_px = self.cell_size_px;
                let advance_rows = match escape {
                    GraphicsEscape::Kitty { payload, .. } => self.graphics.handle_kitty(
                        &payload,
                        cursor,
                        cell_px,
                        screen_cols,
                        &mut self.pty_replies,
                    ),
                    GraphicsEscape::Sixel { data, .. } => {
                        self.graphics
                            .handle_sixel(&data, cursor, cell_px, screen_cols)
                    }
                };
                if let Some(rows) = advance_rows
                    && rows > 1
                {
                    let newlines = b"\r\n".repeat(rows - 1);
                    self.advance_parser_slice(&newlines);
                }
            }
            if pos < bytes.len() {
                self.advance_parser_slice(&bytes[pos..]);
            }
        }

        for ev in new_osc {
            if matches!(ev, OscEvent::ShellMark(ShellMark::PromptStart)) {
                let line = self.term.grid().cursor.point.line.0;
                if self.prompt_marks.last().copied() != Some(line) {
                    self.prompt_marks.push(line);
                    if self.prompt_marks.len() > MAX_PROMPT_MARKS {
                        let excess = self.prompt_marks.len() - MAX_PROMPT_MARKS;
                        self.prompt_marks.drain(..excess);
                    }
                }
            }
            self.osc_events.push(ev);
        }

        let now_sync = self.term.mode().contains(TermMode::SYNC_UPDATE);
        if now_sync && !prev_sync {
            self.sync_started = Some(Instant::now());
        }
        else if !now_sync {
            self.sync_started = None;
        }

        self.mark_dirty();
    }

    fn advance_parser_slice(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let prev_history = self.term.grid().history_size() as i32;
        self.parser.advance(&mut self.term, bytes);
        let next_history = self.term.grid().history_size() as i32;
        let hist_delta = next_history - prev_history;
        if hist_delta > 0 {
            let min_line = -next_history;
            for mark in &mut self.prompt_marks {
                *mark -= hist_delta;
            }
            self.prompt_marks.retain(|&m| m >= min_line);
            self.search_highlights.shift_lines(hist_delta, min_line);
            self.graphics.shift_lines(hist_delta, min_line);
        }
    }

    pub(crate) fn visible_images(&self) -> Vec<VisibleImage> {
        self.graphics
            .visible_images(self.display_offset(), self.size().rows)
    }

    /// Whether DEC Mode 2026 synchronized output is currently buffering a frame
    /// (returns `false` if the safety timeout elapsed so a hung app can't freeze UI).
    pub fn sync_update_active(&self) -> bool {
        if !self.term.mode().contains(TermMode::SYNC_UPDATE) {
            return false;
        }
        self.sync_started
            .is_some_and(|started| started.elapsed() < SYNC_UPDATE_TIMEOUT)
    }

    /// Resizes the grid. The transport's own size is the caller's to change;
    /// [`crate::Terminal::resize`] does both.
    pub fn resize(&mut self, size: GridSize) {
        self.term.resize(size);
        self.mark_dirty();
    }

    pub fn size(&self) -> GridSize {
        GridSize { columns: self.term.columns(),
                   rows:    self.term.screen_lines(), }
    }

    pub fn history_size(&self) -> usize {
        self.term.grid().history_size()
    }

    pub fn key_modes(&self) -> KeyModes {
        KeyModes::from_term_mode(*self.term.mode())
    }

    pub fn focus_reporting(&self) -> bool {
        self.term.mode().contains(TermMode::FOCUS_IN_OUT)
    }

    pub fn alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    pub fn alternate_scroll(&self) -> bool {
        self.term.mode().contains(TermMode::ALTERNATE_SCROLL)
    }

    /// Whether button-event drag reporting (`1002`) or any-event motion (`1003`)
    /// is enabled by the running program.
    pub fn mouse_drag_mode(&self) -> bool {
        self.term
            .mode()
            .intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
    }

    /// Whether any-event pointer motion reporting (`1003`) is enabled.
    pub fn mouse_motion_mode(&self) -> bool {
        self.term.mode().contains(TermMode::MOUSE_MOTION)
    }

    /// The cursor's column and row within the screen, 0-indexed - where the
    /// program put it, wherever the view is scrolled.
    pub fn cursor(&self) -> (usize, usize) {
        let point = self.term.grid().cursor.point;
        (point.column.0, point.line.0.max(0) as usize)
    }

    /// The cursor's column and visible row, or `None` while the cursor is
    /// hidden by the program (DECTCEM) or scrolled out of view.
    pub fn cursor_in_view(&self) -> Option<(usize, usize)> {
        if !self.term.mode().contains(TermMode::SHOW_CURSOR) {
            return None;
        }
        let (column, row) = self.cursor();
        let row = row + self.display_offset();
        (row < self.size().rows).then_some((column, row))
    }

    /// Moves the visible rows `lines` back into the scrollback (negative:
    /// forward, toward the live screen), stopping at either end. Whether the
    /// view moved. Nothing to scroll on the alternate screen, which keeps no
    /// scrollback.
    pub fn scroll_display(&mut self, lines: i32) -> bool {
        let before = self.display_offset();
        self.term.scroll_display(Scroll::Delta(lines));
        let moved = self.display_offset() != before;
        if moved {
            self.mark_dirty();
        }
        moved
    }

    /// Returns the view to the live screen. Whether it moved.
    pub fn scroll_to_bottom(&mut self) -> bool {
        let moved = self.display_offset() != 0;
        if moved {
            self.term.scroll_display(Scroll::Bottom);
            self.mark_dirty();
        }
        moved
    }

    /// Scrolls the viewport to the oldest line in scrollback. Whether it moved.
    pub fn scroll_to_top(&mut self) -> bool {
        let history = self.history_size();
        if history == 0 {
            return false;
        }
        let target = history as i32 - self.display_offset() as i32;
        if target <= 0 {
            return false;
        }
        self.scroll_display(target)
    }

    /// Clears scrollback history and (outside the alternate screen) clears the
    /// viewport while keeping the active cursor row at the top of the screen.
    pub fn clear_buffer(&mut self) {
        let rows = self.size().rows;
        if rows == 0 {
            return;
        }
        if !self.alt_screen() {
            let cursor_row = (self.term.grid().cursor.point.line.0.max(0) as usize).min(rows - 1);
            if cursor_row > 0 {
                let region = Line(0)..Line(rows as i32);
                self.term.grid_mut().scroll_up(&region, cursor_row);
            }
            if rows > 1 {
                self.term.grid_mut().reset_region(Line(1)..);
            }
            self.term.grid_mut().cursor.point.line = Line(0);
        }
        if self.history_size() > 0 {
            self.term.grid_mut().clear_history();
        }
        self.prompt_marks.clear();
        self.search_highlights.clear();
        self.graphics.clear();
        self.clear_selection();
        self.mark_dirty();
    }

    /// Scrolls the viewport so `line` (negative for scrollback, `0..rows` for live
    /// screen) is centered in view when possible.
    pub fn scroll_to_line(&mut self, line: i32) -> bool {
        let rows = self.size().rows as i32;
        let history = self.history_size() as i32;
        if history == 0 {
            return false;
        }
        let target_top = (line - rows / 3).clamp(-history, 0);
        let target_offset = (-target_top) as usize;
        let current = self.display_offset();
        if target_offset == current {
            return false;
        }
        let delta = target_offset as i32 - current as i32;
        self.scroll_display(delta)
    }

    /// Jumps to the previous or next recorded OSC 133 prompt start.
    pub fn jump_to_prompt(&mut self, previous: bool) -> bool {
        if self.prompt_marks.is_empty() {
            return false;
        }
        let top_line = -(self.display_offset() as i32);
        let target = if previous {
            self.prompt_marks
                .iter()
                .rev()
                .copied()
                .find(|&m| m < top_line)
        }
        else {
            self.prompt_marks
                .iter()
                .copied()
                .find(|&m| m > top_line)
        };
        if let Some(line) = target {
            let target_offset = (-line).clamp(0, self.history_size() as i32) as usize;
            let delta = target_offset as i32 - self.display_offset() as i32;
            self.scroll_display(delta)
        }
        else if !previous {
            self.scroll_to_bottom()
        }
        else {
            false
        }
    }

    /// Returns the text output of the most recently completed command using
    /// recorded OSC 133 prompt markers (joining soft-wrapped lines).
    pub fn last_command_output(&self) -> Option<String> {
        let len = self.prompt_marks.len();
        if len == 0 {
            return None;
        }
        let history = self.history_size() as i32;
        let rows = self.size().rows as i32;
        let cols = self.size().columns;
        let (start_line, end_line) = if len >= 2 {
            (self.prompt_marks[len - 2] + 1, self.prompt_marks[len - 1] - 1)
        } else {
            (self.prompt_marks[0] + 1, self.term.grid().cursor.point.line.0 - 1)
        };
        let start = start_line.clamp(-history, rows - 1);
        let end = end_line.clamp(-history, rows - 1);
        if start > end {
            return None;
        }
        let grid = self.term.grid();
        let mut lines = Vec::new();
        let mut current = String::new();
        for l in start..=end {
            let row = &grid[Line(l)];
            let mut wrapped = false;
            for c in 0..cols {
                let cell = &row[Column(c)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                if c + 1 == cols && cell.flags.contains(Flags::WRAPLINE) {
                    wrapped = true;
                }
                current.push(cell.c);
                if let Some(zero) = cell.zerowidth() {
                    for ch in zero {
                        current.push(*ch);
                    }
                }
            }
            if !wrapped {
                lines.push(current.trim_end().to_owned());
                current.clear();
            }
        }
        if !current.is_empty() {
            lines.push(current.trim_end().to_owned());
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        let out = lines.join("\n");
        (!out.is_empty()).then_some(out)
    }

    /// How many rows back into the scrollback the view is: 0 on the live
    /// screen.
    pub fn display_offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    /// Whether the program has turned on SGR mouse reporting. When it has
    /// not, mouse input drives the grid's own selection instead of being sent
    /// to the program.
    pub fn sgr_mouse_mode(&self) -> bool {
        let mode = self.term.mode();
        mode.contains(TermMode::SGR_MOUSE) && mode.intersects(TermMode::MOUSE_MODE)
    }

    /// Whether the program has turned on bracketed paste, and so wants pasted
    /// text wrapped in markers it can recognise.
    pub fn bracketed_paste_mode(&self) -> bool {
        self.term.mode().contains(TermMode::BRACKETED_PASTE)
    }

    /// Returns an OSC 8 hyperlink URI at visible cell `(column, row)`, if any.
    pub fn hyperlink_at(&self, column: usize, row: usize) -> Option<String> {
        let size = self.size();
        if row >= size.rows || column >= size.columns {
            return None;
        }
        let point = self.point_at(column, row);
        let row_grid = &self.term.grid()[point.line];
        let mut cell = &row_grid[point.column];
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) && column > 0 {
            cell = &row_grid[Column(column - 1)];
        }
        cell.hyperlink().map(|h| h.uri().to_owned())
    }

    /// Returns either an OSC 8 hyperlink, a detected `http(s)://` URL, or a
    /// local file path reference under visible cell `(column, row)`. Detected
    /// links are matched on the whole logical line, so one the terminal
    /// soft-wrapped across rows is returned whole from every row it covers.
    pub fn link_at(&self, column: usize, row: usize) -> Option<LinkMatch> {
        let size = self.size();
        if row >= size.rows || column >= size.columns || size.columns == 0 {
            return None;
        }

        if let Some(uri) = self.hyperlink_at(column, row) {
            let line = self.point_at(column, row).line;
            let row_grid = &self.term.grid()[line];
            let matches_uri = |col: usize| -> bool {
                let c = &row_grid[Column(col)];
                if c.flags.contains(Flags::WIDE_CHAR_SPACER) && col > 0 {
                    row_grid[Column(col - 1)]
                        .hyperlink()
                        .is_some_and(|h| h.uri() == uri)
                }
                else {
                    c.hyperlink().is_some_and(|h| h.uri() == uri)
                }
            };
            let mut start = column;
            while start > 0 && matches_uri(start - 1) {
                start -= 1;
            }
            let mut end = column + 1;
            while end < size.columns && matches_uri(end) {
                end += 1;
            }
            return Some(LinkMatch { kind:  LinkKind::Url(uri),
                                    spans: vec![LinkSpan { row, columns: start..end }] });
        }

        self.detected_link_at(column, row)
    }

    /// Returns either an OSC 8 hyperlink or a detected `http(s)://` URL under `(column, row)`.
    pub fn url_at(&self, column: usize, row: usize) -> Option<String> {
        match self.link_at(column, row)?.kind {
            LinkKind::Url(url) => Some(url),
            LinkKind::FilePath { .. } => None,
        }
    }

    /// Starts a plain text selection at this visible cell, replacing any
    /// other. Cells are where they show, so a selection made scrolled back
    /// covers the scrollback rows it was made over.
    pub fn start_selection(&mut self, column: usize, row: usize) {
        self.start_selection_at(column, row, SelectionSide::Left);
    }

    /// Starts a plain text selection at `(column, row)` on a specific cell side.
    pub fn start_selection_at(&mut self, column: usize, row: usize, side: SelectionSide) {
        let point = self.point_at(column, row);
        self.term.selection = Some(Selection::new(SelectionType::Simple,
                                                  point,
                                                  side.into_alacritty()));
        self.mark_dirty();
    }

    /// Starts a rectangular block selection at `(column, row)` on a specific cell side.
    pub fn start_block_selection_at(&mut self, column: usize, row: usize, side: SelectionSide) {
        let point = self.point_at(column, row);
        self.term.selection = Some(Selection::new(SelectionType::Block,
                                                  point,
                                                  side.into_alacritty()));
        self.mark_dirty();
    }

    /// Starts a word (semantic) selection at this visible cell.
    pub fn start_word_selection(&mut self, column: usize, row: usize) {
        let point = self.point_at(column, row);
        self.term.selection = Some(Selection::new(SelectionType::Semantic, point, Side::Left));
        self.mark_dirty();
    }

    /// Starts a whole-line selection at this visible cell.
    pub fn start_line_selection(&mut self, column: usize, row: usize) {
        let point = self.point_at(column, row);
        self.term.selection = Some(Selection::new(SelectionType::Lines, point, Side::Left));
        self.mark_dirty();
    }

    /// Extends the selection in progress, if any, to this visible cell.
    pub fn update_selection(&mut self, column: usize, row: usize) {
        self.update_selection_at(column, row, SelectionSide::Right);
    }

    /// Extends the selection in progress, if any, to `(column, row)` on a specific side.
    pub fn update_selection_at(&mut self, column: usize, row: usize, side: SelectionSide) {
        let point = self.point_at(column, row);
        if let Some(selection) = &mut self.term.selection {
            selection.update(point, side.into_alacritty());
            self.mark_dirty();
        }
    }

    /// Extends an existing selection to `(column, row, side)` (for Shift+Click),
    /// or starts a new selection there if none is active.
    pub fn extend_selection_at(&mut self, column: usize, row: usize, side: SelectionSide) {
        if self.term.selection.is_some() {
            self.update_selection_at(column, row, side);
        }
        else {
            self.start_selection_at(column, row, side);
        }
    }

    /// Selects all non-empty content across scrollback and the active screen.
    /// Returns `true` if a non-empty selection was created.
    pub fn select_all(&mut self) -> bool {
        let grid = self.term.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let mut first_line = None;
        let mut last_line = None;
        for idx in top..=bottom {
            let line = Line(idx);
            if grid[line].line_length().0 > 0 {
                if first_line.is_none() {
                    first_line = Some(line);
                }
                last_line = Some(line);
            }
        }
        let (Some(start_line), Some(end_line)) = (first_line, last_line)
        else {
            return false;
        };
        let end_col = grid[end_line].line_length().0.saturating_sub(1);
        let mut selection = Selection::new(SelectionType::Simple,
                                           Point::new(start_line, Column(0)),
                                           Side::Left);
        selection.update(Point::new(end_line, Column(end_col)), Side::Right);
        self.term.selection = Some(selection);
        self.mark_dirty();
        true
    }

    /// Whether there is currently a non-empty selection.
    pub fn has_selection(&self) -> bool {
        self.selection_range().is_some()
    }

    pub fn clear_selection(&mut self) {
        if self.term.selection.take().is_some() {
            self.mark_dirty();
        }
    }

    /// The selected text, or `None` for no selection or an empty one.
    pub fn selection_text(&self) -> Option<String> {
        self.term.selection_to_string()
    }

    /// Whether this cell is inside the selection, for drawing a highlight.
    pub fn is_selected(&self, column: usize, row: usize) -> bool {
        self.selection_range()
            .is_some_and(|range| range.contains(self.point_at(column, row)))
    }

    /// Resolves word and wrapped-line boundaries once for a redraw.
    pub(crate) fn selection_range(&self) -> Option<SelectionRange> {
        self.term
            .selection
            .as_ref()
            .and_then(|selection| selection.to_range(&self.term))
    }

    /// Projects a resolved selection onto the visible columns of one row.
    pub(crate) fn selected_columns(
        &self,
        row: usize,
        selection: Option<SelectionRange>,
    ) -> Range<usize> {
        let line = self.point_at(0, row).line;
        let Some(range) = selection.filter(|range| (range.start.line..=range.end.line).contains(&line))
        else {
            return 0..0;
        };
        let first = if range.is_block || line == range.start.line {
            range.start.column.0
        }
        else {
            0
        };
        let end = if range.is_block || line == range.end.line {
            range.end.column.0 + 1
        }
        else {
            self.term.columns()
        };
        first..end
    }

    /// A visible row's text, trailing blanks trimmed - scrolled back, a row of
    /// the scrollback.
    pub fn row_text(&self, row: usize) -> String {
        let mut text: String = self.row_cells(row).map(|cell| cell.c).collect();
        text.truncate(text.trim_end_matches(' ').len());
        text
    }

    /// Exports all text across scrollback history and the active screen,
    /// preserving soft-wrapped lines (`WRAPLINE`) and trimming trailing blank lines.
    pub fn export_text(&self) -> String {
        let grid = self.term.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let cols = self.term.columns();
        if cols == 0 {
            return String::new();
        }
        let mut out = String::new();
        let mut line_buf = String::with_capacity(cols);
        for idx in top..=bottom {
            let row = &grid[Line(idx)];
            let wraps = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            line_buf.clear();
            for cell in row.into_iter() {
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                line_buf.push(if cell.c == '\0' { ' ' } else { cell.c });
            }
            if !wraps {
                let trimmed_len = line_buf.trim_end_matches(' ').len();
                out.push_str(&line_buf[..trimmed_len]);
                out.push('\n');
            }
            else {
                out.push_str(&line_buf);
            }
        }
        while out.ends_with('\n') {
            out.pop();
        }
        out
    }

    /// Exports only the trailing `max_lines` logical lines without scanning
    /// unbounded scrollback history.
    pub fn export_tail_text(&self, max_lines: usize) -> String {
        if max_lines == 0 {
            return String::new();
        }
        let grid = self.term.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let cols = self.term.columns();
        if cols == 0 {
            return String::new();
        }
        // Soft-wrapped logical lines can span multiple grid rows; scan a bounded
        // window above `bottom` so Unlimited (1M) scrollback never causes OOM.
        let window_rows = i32::try_from(max_lines.saturating_mul(4).min(20_000)).unwrap_or(20_000);
        let start = bottom.saturating_sub(window_rows).max(top);
        let mut out = String::new();
        let mut line_buf = String::with_capacity(cols);
        for idx in start..=bottom {
            let row = &grid[Line(idx)];
            let wraps = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            line_buf.clear();
            for cell in row.into_iter() {
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                line_buf.push(if cell.c == '\0' { ' ' } else { cell.c });
            }
            if !wraps {
                let trimmed_len = line_buf.trim_end_matches(' ').len();
                out.push_str(&line_buf[..trimmed_len]);
                out.push('\n');
            } else {
                out.push_str(&line_buf);
            }
        }
        while out.ends_with('\n') {
            out.pop();
        }
        let all: Vec<&str> = out.lines().collect();
        let keep_from = all.len().saturating_sub(max_lines);
        all[keep_from..].join("\n")
    }

    /// A visible row's cells, left to right. Panics like [`Self::row_text`].
    pub(crate) fn row_cells(&self, row: usize) -> impl Iterator<Item = &Cell> {
        self.term.grid()[self.point_at(0, row).line].into_iter()
    }

    fn mark_dirty(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether the grid changed since the last notification.
    pub(crate) fn take_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.notified_revision, self.revision) != self.revision
    }

    /// Every alacritty event raised since the last call.
    pub(crate) fn drain_events(&mut self) -> Vec<Event> {
        let mut events: Vec<Event> = self.events.try_iter().collect();
        events.extend(self.pty_replies.drain(..).map(Event::PtyWrite));
        events
    }

    /// Every sideband OSC event raised since the last call.
    pub(crate) fn drain_osc_events(&mut self) -> Vec<OscEvent> {
        std::mem::take(&mut self.osc_events)
    }
}

impl Grid {
    /// The grid point a visible cell shows: `row` rows down from the top of
    /// the view, which is `display_offset` rows back into the scrollback.
    fn point_at(&self, column: usize, row: usize) -> Point {
        Point::new(Line(row as i32 - self.display_offset() as i32),
                   Column(column))
    }
}

#[cfg(test)]
mod tests;
