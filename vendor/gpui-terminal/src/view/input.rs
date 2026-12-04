//! Keys, mouse, scroll, copy and paste: each translates a GPUI event into
//! transport input or a grid change, and does nothing else.

use std::time::Duration;

use gpui_kit::{
    Bounds, ClipboardItem, Context, ExternalPaths, Keystroke, MouseButton as GpuiMouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollWheelEvent,
    Window,
};

use super::TerminalView;
use super::entity::MouseDragMode;
use super::render::column_and_side_for_x;
use crate::{
    KeyInput, MouseButton, MouseInput, SelectionSide, TerminalEvent, Transport,
    key_to_bytes_with_modes, mouse_to_bytes, paste_payload,
};

const DRAG_THRESHOLD_PX: f32 = 3.0;
const AUTO_SCROLL_INTERVAL: Duration = Duration::from_millis(45);

impl<T: Transport> TerminalView<T> {
    /// Copies the selection to the system clipboard, trailing whitespace
    /// trimmed from each line - the padding a grid row carries is not text
    /// the user selected. Returns `true` when non-empty text was copied.
    pub fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(text) = self.terminal.with_grid(|grid| grid.selection_text())
        else {
            return false;
        };
        let text = normalize_copied_text(&text);
        if text.is_empty() {
            return false;
        }
        let char_count = text.chars().count();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        cx.emit(TerminalEvent::SelectionCopied(char_count));
        true
    }

    /// Selects all non-empty content in the terminal buffer (including scrollback).
    pub fn select_all(&mut self, cx: &mut Context<Self>) -> bool {
        let selected = self.terminal.with_grid_mut(|grid| grid.select_all());
        if selected {
            cx.notify();
        }
        selected
    }

    /// Clears the active text selection, if any.
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        let had = self.terminal.with_grid_mut(|grid| {
                      let had = grid.has_selection();
                      grid.clear_selection();
                      had
                  });
        if had {
            cx.notify();
        }
    }

    /// Whether there is currently a non-empty text selection.
    pub fn has_selection(&self) -> bool {
        self.terminal.with_grid(|grid| grid.has_selection())
    }

    /// Writes the system clipboard's text to the terminal, bracketed when the
    /// program asked for bracketed paste. If the clipboard holds no text (for
    /// example, a screenshot), emits [`TerminalEvent::ImagePasteRequested`] so
    /// the host can paste a local or SFTP-uploaded image path.
    pub fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if self.exited() {
            return;
        }
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        let Some(text) = text.filter(|t| !t.is_empty())
        else {
            cx.emit(TerminalEvent::ImagePasteRequested);
            return;
        };
        let bracketed = self.terminal.with_grid(|grid| grid.bracketed_paste_mode());
        if let Some(payload) = paste_payload(&text, bracketed) {
            self.clear_selection(cx);
            self.return_to_live_screen(cx);
            self.reset_cursor_blink(cx);
            // Offload large pastes (> 2 KiB) so a blocked local PTY or slow
            // serial link can never freeze the GPUI UI thread.
            if payload.len() > 2048 {
                let terminal = self.terminal.clone();
                let bytes = payload.into_bytes();
                cx.spawn(async move |view, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { terminal.write(&bytes) })
                        .await;
                    let _ = view.update(cx, |this, cx| this.report(result, cx));
                })
                .detach();
            }
            else {
                let written = self.terminal.write(payload.as_bytes());
                self.report(written, cx);
            }
        }
    }

    /// Handles a keystroke typed while the view has focus.
    pub(super) fn handle_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        match clipboard_chord(keystroke, cfg!(target_os = "macos")) {
            Some(Clipboard::Copy) => {
                self.copy_selection(cx);
                return true;
            }
            Some(Clipboard::Paste) => {
                self.paste_clipboard(cx);
                return true;
            }
            Some(Clipboard::SelectAll) => {
                self.select_all(cx);
                return true;
            }
            None => {}
        }
        if keystroke.modifiers.platform || self.exited() {
            return false;
        }
        let input = KeyInput { key:            &keystroke.key,
                               key_char:       keystroke.key_char.as_deref(),
                               control:        keystroke.modifiers.control,
                               alt:            keystroke.modifiers.alt,
                               shift:          keystroke.modifiers.shift,
                               option_as_meta: self.style.option_as_meta, };
        let modes = self.terminal.with_grid(|grid| grid.key_modes());
        let Some(bytes) = key_to_bytes_with_modes(input, modes)
        else {
            return false;
        };
        self.clear_selection(cx);
        self.return_to_live_screen(cx);
        self.reset_cursor_blink(cx);
        let written = self.terminal.write(&bytes);
        self.report(written, cx);
        true
    }

    /// Scrolls back to the live screen before input goes to the program, as
    /// terminals do: what is typed shows where it lands.
    fn return_to_live_screen(&mut self, cx: &mut Context<Self>) {
        if self.terminal.with_grid_mut(|grid| grid.scroll_to_bottom()) {
            cx.notify();
        }
    }

    pub(super) fn on_left_down(&mut self, event: &MouseDownEvent, window: &mut Window,
                               cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.reset_cursor_blink(cx);
        self.stop_auto_scroll();

        let Some((column, row, side)) = self.cell_with_side_at(event.position)
        else {
            return;
        };
        // Cmd+Click opens OSC 8 hyperlinks or detected URLs.
        if event.modifiers.platform
           && !event.modifiers.shift
           && event.click_count == 1
           && let Some(uri) = self.terminal.with_grid(|grid| grid.url_at(column, row))
        {
            cx.emit(TerminalEvent::OpenUrl(uri));
            return;
        }
        // Holding Shift bypasses SGR mouse reporting so users can always select
        // and copy text inside full-screen mouse-aware AI TUIs / tmux.
        let mouse_reporting = self.mouse_reporting();
        let bypass_mouse = event.modifiers.shift;
        if mouse_reporting && !bypass_mouse {
            self.clear_selection(cx);
            self.drag_mode = MouseDragMode::Reporting;
            self.drag_anchor_pos = None;
            self.drag_pointer_pos = None;
            self.selection_dragged = false;
            self.mouse_button(event.position, MouseButton::Left, true, cx);
            return;
        }

        self.drag_mode = MouseDragMode::Selecting;
        self.drag_anchor_pos = Some(event.position);
        self.drag_pointer_pos = Some(event.position);
        self.last_drag_cell = Some((column, row, side));

        let extend_existing = !mouse_reporting
                              && event.modifiers.shift
                              && event.click_count == 1
                              && self.has_selection();

        self.terminal.with_grid_mut(|grid| {
                         if extend_existing {
                             grid.extend_selection_at(column, row, side);
                         }
                         else if event.click_count == 2 {
                             grid.start_word_selection(column, row);
                         }
                         else if event.click_count >= 3 {
                             grid.start_line_selection(column, row);
                         }
                         else if event.modifiers.alt {
                             grid.start_block_selection_at(column, row, side);
                         }
                         else {
                             grid.start_selection_at(column, row, side);
                         }
                     });
        self.selection_dragged = extend_existing || event.click_count >= 2;
        cx.notify();
    }

    pub(super) fn on_right_down(&mut self, event: &MouseDownEvent, window: &mut Window,
                                cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.reset_cursor_blink(cx);
        if self.mouse_reporting() && !event.modifiers.shift {
            self.mouse_button(event.position, MouseButton::Right, true, cx);
            return;
        }
        cx.emit(TerminalEvent::ContextMenuRequested(event.position));
        cx.stop_propagation();
    }

    pub(super) fn on_right_up(&mut self, event: &MouseUpEvent, _window: &mut Window,
                              cx: &mut Context<Self>) {
        if self.mouse_reporting() && !event.modifiers.shift {
            self.mouse_button(event.position, MouseButton::Right, false, cx);
        }
    }

    /// Window-level mouse move listener registered during paint so drags
    /// remain smooth even when the pointer leaves the terminal pane (e.g.
    /// padding margins, sidebar, or above/below the viewport for auto-scroll).
    pub(super) fn on_window_mouse_move(&mut self, event: &MouseMoveEvent, _window: &mut Window,
                                       cx: &mut Context<Self>) {
        match self.drag_mode {
            MouseDragMode::Selecting => {
                // If the left button was released outside the window and no
                // MouseUpEvent arrived, finalize cleanly instead of sticking.
                if event.pressed_button != Some(GpuiMouseButton::Left) {
                    self.finish_selection_drag(cx);
                    return;
                }
                self.drag_pointer_pos = Some(event.position);
                if !self.selection_dragged {
                    let moved_enough = self.drag_anchor_pos
                                           .is_none_or(|anchor| {
                                               let dx = f32::from(event.position.x - anchor.x);
                                               let dy = f32::from(event.position.y - anchor.y);
                                               (dx * dx + dy * dy).sqrt() >= DRAG_THRESHOLD_PX
                                           });
                    if !moved_enough {
                        return;
                    }
                    self.selection_dragged = true;
                }
                self.update_selection_for_point(event.position, cx);
                self.sync_auto_scroll(event.position, cx);
            }
            MouseDragMode::Reporting => {
                if event.pressed_button != Some(GpuiMouseButton::Left) {
                    self.drag_mode = MouseDragMode::None;
                }
            }
            MouseDragMode::None => {
                self.update_url_hover(event, cx);
            }
        }
    }

    /// Window-level mouse up listener paired with [`Self::on_window_mouse_move`].
    pub(super) fn on_window_mouse_up(&mut self, event: &MouseUpEvent, _window: &mut Window,
                                     cx: &mut Context<Self>) {
        if event.button != GpuiMouseButton::Left {
            return;
        }
        match self.drag_mode {
            MouseDragMode::Reporting => {
                self.drag_mode = MouseDragMode::None;
                self.mouse_button(event.position, MouseButton::Left, false, cx);
            }
            MouseDragMode::Selecting => {
                self.finish_selection_drag(cx);
            }
            MouseDragMode::None => {}
        }
    }

    fn finish_selection_drag(&mut self, cx: &mut Context<Self>) {
        self.stop_auto_scroll();
        self.drag_mode = MouseDragMode::None;
        self.drag_anchor_pos = None;
        self.drag_pointer_pos = None;
        self.last_drag_cell = None;
        if self.selection_dragged {
            self.selection_dragged = false;
            if self.style.copy_on_select {
                self.copy_selection(cx);
            }
        }
        else {
            self.clear_selection(cx);
        }
    }

    fn update_selection_for_point(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((column, row, side)) = self.cell_with_side_at(position)
        else {
            return;
        };
        let target = Some((column, row, side));
        if self.last_drag_cell == target {
            return;
        }
        self.last_drag_cell = target;
        self.terminal
            .with_grid_mut(|grid| grid.update_selection_at(column, row, side));
        cx.notify();
    }

    fn sync_auto_scroll(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(metrics) = self.metrics
        else {
            return;
        };
        let delta = auto_scroll_delta(position.y, self.bounds, metrics.height);
        if delta == 0 {
            self.stop_auto_scroll();
            return;
        }
        if self._auto_scroll_task.is_some() {
            return;
        }
        self._auto_scroll_task = Some(cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(AUTO_SCROLL_INTERVAL).await;
                let keep_going = view.update(cx, |this, cx| {
                    if this.drag_mode != MouseDragMode::Selecting {
                        this._auto_scroll_task = None;
                        return false;
                    }
                    let (Some(pos), Some(metrics)) = (this.drag_pointer_pos, this.metrics)
                    else {
                        this._auto_scroll_task = None;
                        return false;
                    };
                    let step = auto_scroll_delta(pos.y, this.bounds, metrics.height);
                    if step == 0 {
                        this._auto_scroll_task = None;
                        return false;
                    }
                    this.terminal.with_grid_mut(|grid| {
                        grid.scroll_display(step);
                    });
                    // Scrolling changes the grid content under the same viewport
                    // cell, so force selection update for the current pointer.
                    this.last_drag_cell = None;
                    this.update_selection_for_point(pos, cx);
                    true
                })
                .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    fn stop_auto_scroll(&mut self) {
        self._auto_scroll_task = None;
    }

    fn update_url_hover(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !event.modifiers.platform
           || event.modifiers.shift
           || !self.bounds.contains(&event.position)
        {
            self.last_hover_cell = None;
            if self.hover_url {
                self.hover_url = false;
                cx.notify();
            }
            return;
        }
        let cell = self.cell_at(event.position);
        if cell == self.last_hover_cell {
            return;
        }
        self.last_hover_cell = cell;
        let hovered = cell
            .is_some_and(|(col, row)| self.terminal.with_grid(|grid| grid.url_at(col, row).is_some()));
        if self.hover_url != hovered {
            self.hover_url = hovered;
            cx.notify();
        }
    }

    /// Handles files dragged from Finder onto the terminal surface.
    pub(super) fn on_drop_paths(&mut self, paths: &ExternalPaths, _window: &mut Window,
                                cx: &mut Context<Self>) {
        let files = paths.paths().to_vec();
        if !files.is_empty() {
            cx.emit(TerminalEvent::FilesDropped(files));
        }
    }

    /// A mouse-aware program gets one wheel report per scroll event, in the
    /// direction scrolled. On the alternate screen with ALTERNATE_SCROLL enabled
    /// and mouse reporting off, wheel ticks translate into Up/Down arrow keys.
    /// Otherwise the wheel scrolls the view through the scrollback.
    pub(super) fn on_scroll(&mut self, event: &ScrollWheelEvent, _window: &mut Window,
                            cx: &mut Context<Self>) {
        let Some(metrics) = self.metrics
        else {
            return;
        };
        let lines = match event.delta {
            ScrollDelta::Lines(delta) => delta.y,
            ScrollDelta::Pixels(delta) => metrics.pixels_to_lines(delta.y),
        };
        if lines == 0. {
            return;
        }
        if self.mouse_reporting() {
            let button = if lines > 0. {
                MouseButton::WheelUp
            }
            else {
                MouseButton::WheelDown
            };
            self.mouse_button(event.position, button, true, cx);
            return;
        }

        let rows = self.whole_lines(lines);
        if rows == 0 {
            return;
        }

        let (alt_screen, alt_scroll, app_cursor) = self.terminal.with_grid(|grid| {
                                                       (grid.alt_screen(),
                                                        grid.alternate_scroll(),
                                                        grid.key_modes().app_cursor)
                                                   });
        if alt_screen && alt_scroll && !self.exited() {
            let seq: &[u8] = if rows > 0 {
                if app_cursor { b"\x1bOA" } else { b"\x1b[A" }
            }
            else if app_cursor {
                b"\x1bOB"
            }
            else {
                b"\x1b[B"
            };
            let count = rows.unsigned_abs().min(8) as usize;
            let mut payload = Vec::with_capacity(seq.len() * count);
            for _ in 0..count {
                payload.extend_from_slice(seq);
            }
            let written = self.terminal.write(&payload);
            self.report(written, cx);
            return;
        }

        if self.terminal
               .with_grid_mut(|grid| grid.scroll_display(rows))
        {
            if self.drag_mode == MouseDragMode::Selecting
               && let Some(pos) = self.drag_pointer_pos
            {
                self.selection_dragged = true;
                self.last_drag_cell = None;
                self.update_selection_for_point(pos, cx);
            }
            else {
                cx.notify();
            }
        }
    }

    fn whole_lines(&mut self, lines: f32) -> i32 {
        if self.scroll_remainder != 0. && self.scroll_remainder.signum() != lines.signum() {
            self.scroll_remainder = 0.;
        }
        self.scroll_remainder += lines;
        let whole = self.scroll_remainder.trunc();
        self.scroll_remainder -= whole;
        whole as i32
    }

    fn mouse_button(&mut self, position: Point<Pixels>, button: MouseButton, pressed: bool,
                    cx: &mut Context<Self>) {
        let Some((column, row)) = self.cell_at(position)
        else {
            return;
        };
        let sgr = self.mouse_reporting();
        if !sgr {
            return;
        }
        let input = MouseInput { row,
                                 column,
                                 button,
                                 pressed };
        if let Some(bytes) = mouse_to_bytes(input, sgr) {
            let written = self.terminal.write(&bytes);
            self.report(written, cx);
        }
    }

    pub(super) fn mouse_reporting(&self) -> bool {
        self.terminal.with_grid(|grid| grid.sgr_mouse_mode()) && !self.exited()
    }

    fn exited(&self) -> bool {
        self.terminal.exit_report().is_some()
    }

    fn cell_at(&self, position: Point<Pixels>) -> Option<(usize, usize)> {
        let (col, row, _) = self.cell_with_side_at(position)?;
        Some((col, row))
    }

    fn cell_with_side_at(&self, position: Point<Pixels>) -> Option<(usize, usize, SelectionSide)> {
        let metrics = self.metrics?;
        let offset = position - self.origin;
        let size = self.terminal.size();
        if size.columns == 0 || size.rows == 0 {
            return None;
        }
        let (_, row, _) = metrics.cell_with_side(offset, size);
        let shaped = self.row_cache.line(row);
        let (col, side) = self.terminal
                              .with_grid(|grid| {
                                  column_and_side_for_x(grid, row, offset.x, shaped, metrics.width)
                              });
        Some((col, row, side))
    }
}

fn normalize_copied_text(raw: &str) -> String {
    raw.lines()
       .map(str::trim_end)
       .collect::<Vec<_>>()
       .join("\n")
}

/// Computes the number of lines to auto-scroll per tick when dragging above or
/// below the terminal viewport (`> 0` scrolls up into scrollback, `< 0` scrolls
/// down toward the live screen).
pub(super) fn auto_scroll_delta(pointer_y: Pixels, bounds: Bounds<Pixels>, cell_height: f32) -> i32 {
    if f32::from(bounds.size.height) <= 0. || cell_height <= 0. {
        return 0;
    }
    if pointer_y < bounds.top() {
        let dist = f32::from(bounds.top() - pointer_y);
        ((dist / cell_height).ceil() as i32).clamp(1, 5)
    }
    else if pointer_y > bounds.bottom() {
        let dist = f32::from(pointer_y - bounds.bottom());
        -((dist / cell_height).ceil() as i32).clamp(1, 5)
    }
    else {
        0
    }
}

/// A clipboard chord the view handles itself rather than sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Clipboard {
    Copy,
    Paste,
    SelectAll,
}

pub(super) fn clipboard_chord(keystroke: &Keystroke, macos: bool) -> Option<Clipboard> {
    let modifiers = &keystroke.modifiers;
    let chord =
        modifiers.platform || (!macos && modifiers.control && modifiers.shift && !modifiers.alt);
    if !chord {
        return None;
    }
    match keystroke.key.to_ascii_lowercase().as_str() {
        "c" => Some(Clipboard::Copy),
        "v" => Some(Clipboard::Paste),
        "a" => Some(Clipboard::SelectAll),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
