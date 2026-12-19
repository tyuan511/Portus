//! The view entity: its state, its pump, and what a host can ask of it.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, Pixels, Point, Size, Subscription,
    Task, Window, px, size,
};

use super::TerminalStyle;
use super::metrics::CellMetrics;
use super::render::RowRenderCache;
use crate::{GridSize, MouseButton, Result, SelectionSide, Terminal, TerminalEvent, Transport};

const CURSOR_BLINK_INTERVAL: Duration = Duration::from_millis(530);
const SYNC_UPDATE_SAFETY_TIMER: Duration = Duration::from_millis(64);

/// Tracks what an active left-button mouse drag is doing so mid-drag modifier
/// releases (for example releasing Shift halfway through a drag in a
/// mouse-reporting TUI) never interrupt or corrupt the interaction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum MouseDragMode {
    #[default]
    None,
    Selecting,
    Reporting,
    Scrollbar,
}

enum TransportInput {
    Write(Vec<u8>),
    Resize(GridSize),
}

/// Draws a [`Terminal`] and routes input to it.
pub struct TerminalView<T> {
    pub(super) terminal:          Terminal<T>,
    input:                        async_channel::Sender<TransportInput>,
    _input_task:                  Task<()>,
    pub(super) focus:             FocusHandle,
    pub(super) style:             TerminalStyle,
    pub(super) metrics:           Option<CellMetrics>,
    pub(super) origin:            Point<Pixels>,
    pub(super) bounds:            Bounds<Pixels>,
    pub(super) scroll_remainder:  f32,
    pub(super) drag_mode:         MouseDragMode,
    pub(super) drag_anchor_pos:   Option<Point<Pixels>>,
    pub(super) drag_pointer_pos:  Option<Point<Pixels>>,
    pub(super) last_drag_cell:     Option<(usize, usize, SelectionSide)>,
    pub(super) last_hover_cell:    Option<(usize, usize)>,
    pub(super) last_reported_cell: Option<(usize, usize)>,
    pub(super) reporting_button:   Option<MouseButton>,
    pub(super) selection_dragged:  bool,
    pub(super) mirror_input:       bool,
    pub(super) held_keys:          std::collections::HashSet<String>,
    pub(super) hovered_link:       Option<(usize, Range<usize>)>,
    pub(super) focused:            bool,
    pub(super) cursor_blink_on:   bool,
    pub(super) row_cache:         RowRenderCache,
    blink_epoch:                  u64,
    blink_deadline:               Option<Instant>,
    _blink_task:                  Option<Task<()>>,
    pub(super) _auto_scroll_task: Option<Task<()>>,
    _sync_fallback:               Option<Task<()>>,
    focus_subs:                   Option<(Subscription, Subscription)>,
    exit_reported:                bool,
    _pump:                        Task<()>,
    _keys:                        Subscription,
}

impl<T: Transport> TerminalView<T> {
    pub fn new(terminal: Terminal<T>, style: TerminalStyle, cx: &mut Context<Self>) -> Self {
        terminal.set_palette(style.palette);
        let wake = terminal.wake();
        let pump = cx.spawn(async move |view, cx| {
                         while wake.recv().await.is_ok() {
                             if view.update(cx, |view, cx| view.pump(cx)).is_err() {
                                 break;
                             }
                         }
                     });
        let (input, input_rx) = async_channel::unbounded();
        let input_terminal = terminal.clone();
        // Enqueue on the UI thread, before spawning any work. The next input
        // cannot overtake a slow paste or wait on the transport lock in the UI.
        let input_task = cx.spawn(async move |view, cx| {
            while let Ok(command) = input_rx.recv().await {
                let terminal = input_terminal.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        if terminal.exit_report().is_some() {
                            return Ok(());
                        }
                        match command {
                            TransportInput::Write(bytes) => terminal.write(&bytes),
                            TransportInput::Resize(size) => terminal.resize_transport(size),
                        }
                    })
                    .await;
                if result.is_err() && view.update(cx, |this, cx| this.report(result, cx)).is_err() {
                    break;
                }
            }
        });
        let focus = cx.focus_handle();
        let keys = Self::take_keys(focus.clone(), cx);
        Self { terminal,
               input,
               _input_task: input_task,
               focus,
               style,
               metrics: None,
               origin: Point::default(),
               bounds: Bounds::default(),
               scroll_remainder: 0.,
               drag_mode: MouseDragMode::None,
               drag_anchor_pos: None,
               drag_pointer_pos: None,
               last_drag_cell: None,
               last_hover_cell: None,
               last_reported_cell: None,
               reporting_button: None,
               selection_dragged: false,
               mirror_input: false,
               held_keys: std::collections::HashSet::new(),
               hovered_link: None,
               focused: false,
               cursor_blink_on: true,
               row_cache: RowRenderCache::default(),
               blink_epoch: 0,
               blink_deadline: None,
               _blink_task: None,
               _auto_scroll_task: None,
               _sync_fallback: None,
               focus_subs: None,
               exit_reported: false,
               _pump: pump,
               _keys: keys }
    }

    fn take_keys(focus: FocusHandle, cx: &mut Context<Self>) -> Subscription {
        let view = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
              if !focus.is_focused(window) {
                  return;
              }
              let taken = view.update(cx, |view, cx| view.handle_key(&event.keystroke, cx))
                              .unwrap_or(false);
              if taken {
                  cx.stop_propagation();
              }
          })
    }

    pub fn terminal(&self) -> &Terminal<T> {
        &self.terminal
    }

    /// Enables or disables mirroring user keyboard/paste input via [`TerminalEvent::UserInput`].
    pub fn set_mirror_input(&mut self, enabled: bool) {
        self.mirror_input = enabled;
    }

    /// Enqueues bytes in the same order as keyboard, mouse and paste input.
    pub fn send_input(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() && self.terminal.exit_report().is_none() {
            let _ = self.input.try_send(TransportInput::Write(bytes));
        }
    }

    pub fn style(&self) -> &TerminalStyle {
        &self.style
    }

    /// Releases cached shaped rows (and their CoreText line buffers) for
    /// background or hidden tabs; rows will be lazily re-shaped on next paint.
    pub fn trim_render_cache(&mut self) {
        self.row_cache.shrink_empty();
    }

    /// Measured size of one terminal cell in pixels.
    pub fn cell_size(&self, cx: &App) -> Size<Pixels> {
        let metrics = self.metrics
                          .unwrap_or_else(|| CellMetrics::measure(&self.style, cx));
        size(px(metrics.width), px(metrics.height))
    }

    /// Changes the style, re-measuring and refitting on the next frame when
    /// typography metrics changed. A no-op when `style` is already in use.
    pub fn set_style(&mut self, style: TerminalStyle, cx: &mut Context<Self>) {
        if self.style != style {
            let metrics_changed = self.style.font_family != style.font_family
                                  || self.style.font_size != style.font_size
                                  || self.style.line_height != style.line_height
                                  || self.style.ligatures != style.ligatures
                                  || self.style.font_fallbacks != style.font_fallbacks;
            let blink_changed = self.style.cursor_blink != style.cursor_blink
                                || self.style.cursor_style != style.cursor_style;
            self.terminal.set_palette(style.palette);
            self.style = style;
            self.row_cache.clear();
            if metrics_changed {
                self.metrics = None;
            }
            if blink_changed {
                if self.focused && self.style.cursor_blink {
                    self.reset_cursor_blink(cx);
                }
                else {
                    self.stop_cursor_blink();
                }
            }
            cx.notify();
        }
    }

    /// Ensures focus/blur listeners are registered and focus state is synced.
    pub(super) fn sync_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_subs.is_none() {
            let focus_handle = self.focus.clone();
            let on_focus = cx.on_focus(&focus_handle, window, |this, _, cx| {
                                 this.focused = true;
                                 this.reset_cursor_blink(cx);
                                 this.send_focus_event(true);
                                 cx.notify();
                             });
            let on_blur = cx.on_blur(&focus_handle, window, |this, _, cx| {
                                this.focused = false;
                                this.held_keys.clear();
                                this.stop_cursor_blink();
                                this.send_focus_event(false);
                                cx.notify();
                            });
            self.focus_subs = Some((on_focus, on_blur));
        }
        let is_focused = self.focus.is_focused(window);
        if self.focused != is_focused {
            self.focused = is_focused;
            if is_focused && self.style.cursor_blink {
                self.reset_cursor_blink(cx);
            }
            else {
                self.held_keys.clear();
                self.stop_cursor_blink();
            }
            self.send_focus_event(is_focused);
        }
    }

    fn send_focus_event(&self, focused: bool) {
        if self.terminal.with_grid(|grid| grid.focus_reporting()) {
            let seq = if focused { b"\x1b[I" } else { b"\x1b[O" };
            self.send_input(seq.to_vec());
        }
    }

    /// Resets the cursor to visible and (re)starts the blink timer if focused
    /// and blinking is enabled. Reuses the running timer task when already active
    /// to avoid spawning a new async task on every keystroke.
    pub(super) fn reset_cursor_blink(&mut self, cx: &mut Context<Self>) {
        self.cursor_blink_on = true;
        if !self.focused || !self.style.cursor_blink {
            self.blink_epoch = self.blink_epoch.wrapping_add(1);
            self.blink_deadline = None;
            self._blink_task = None;
            return;
        }
        let next_deadline = Instant::now() + CURSOR_BLINK_INTERVAL;
        self.blink_deadline = Some(next_deadline);
        if self._blink_task.is_some() {
            return;
        }
        self.blink_epoch = self.blink_epoch.wrapping_add(1);
        let epoch = self.blink_epoch;
        self._blink_task = Some(cx.spawn(async move |view, cx| {
                                    let mut sleep_for = CURSOR_BLINK_INTERVAL;
                                    loop {
                                        cx.background_executor().timer(sleep_for).await;
                                        let next_sleep =
                                            view.update(cx, |this, cx| {
                                                    if this.blink_epoch != epoch
                                                       || !this.focused
                                                       || !this.style.cursor_blink
                                                    {
                                                        this._blink_task = None;
                                                        return None;
                                                    }
                                                    let now = Instant::now();
                                                    if let Some(deadline) = this.blink_deadline
                                                       && now < deadline
                                                    {
                                                        return Some(deadline - now);
                                                    }
                                                    this.blink_deadline = Some(now + CURSOR_BLINK_INTERVAL);
                                                    // Skip toggling & repainting when cursor is hidden
                                                    // (DECTCEM) or scrolled out of view.
                                                    let cursor_visible = this.terminal.with_grid(|g| g.cursor_in_view().is_some());
                                                    if cursor_visible {
                                                        this.cursor_blink_on = !this.cursor_blink_on;
                                                        cx.notify();
                                                    }
                                                    else if !this.cursor_blink_on {
                                                        this.cursor_blink_on = true;
                                                    }
                                                    Some(CURSOR_BLINK_INTERVAL)
                                                })
                                                .ok()
                                                .flatten();
                                        match next_sleep {
                                            Some(d) => sleep_for = d,
                                            None => break,
                                        }
                                    }
                                }));
    }

    pub(super) fn stop_cursor_blink(&mut self) {
        self.cursor_blink_on = true;
        self.blink_epoch = self.blink_epoch.wrapping_add(1);
        self.blink_deadline = None;
        self._blink_task = None;
    }

    /// Hands what the transport delivered to the frame: a repaint if the grid
    /// changed (deferred while DECSET 2026 synchronized output is active), the
    /// program's requests as events, and the exit, once.
    fn pump(&mut self, cx: &mut Context<Self>) {
        let (events, replies, sync_active, dirty) = self.terminal.pump_step();
        for reply in replies {
            self.send_input(reply.into_bytes());
        }
        for event in events {
            cx.emit(event);
        }
        if !self.exit_reported
           && let Some(report) = self.terminal.exit_report()
        {
            self.exit_reported = true;
            cx.emit(TerminalEvent::Exited(report));
        }

        if sync_active {
            if self._sync_fallback.is_none() {
                self._sync_fallback = Some(cx.spawn(async move |view, cx| {
                                               cx.background_executor()
                                                 .timer(SYNC_UPDATE_SAFETY_TIMER)
                                                 .await;
                                               let _ = view.update(cx, |this, cx| {
                                                               this._sync_fallback = None;
                                                               this.pump(cx);
                                                           });
                                           }));
            }
            return;
        }

        self._sync_fallback = None;
        if dirty {
            if self.focused && self.style.cursor_blink {
                if self._blink_task.is_some() {
                    self.cursor_blink_on = true;
                    self.blink_deadline = Some(Instant::now() + CURSOR_BLINK_INTERVAL);
                }
                else {
                    self.reset_cursor_blink(cx);
                }
            }
            cx.notify();
        }
    }

    pub(super) fn cell_metrics(&mut self, cx: &App) -> CellMetrics {
        if let Some(metrics) = self.metrics {
            return metrics;
        }
        let metrics = CellMetrics::measure(&self.style, cx);
        self.metrics = Some(metrics);
        self.terminal
            .set_cell_size_px(metrics.width.round().max(1.0) as u16,
                              metrics.height.round().max(1.0) as u16);
        metrics
    }

    /// Sizes the terminal to `bounds`, the space its grid was laid out in.
    pub(super) fn fit(&mut self, bounds: Bounds<Pixels>) {
        self.origin = bounds.origin;
        self.bounds = bounds;
        let Some(metrics) = self.metrics
        else {
            return;
        };
        let size = metrics.grid_size(bounds.size);
        if size != self.terminal.size() {
            self.terminal.resize_grid(size);
            let _ = self.input.try_send(TransportInput::Resize(size));
        }
    }

    /// Hands a failed transport call to the host.
    pub(super) fn report(&self, result: Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            cx.emit(TerminalEvent::TransportFailed(Arc::new(error)));
        }
    }
}

impl<T: Transport> EventEmitter<TerminalEvent> for TerminalView<T> {}

impl<T: Transport> Focusable for TerminalView<T> {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}
