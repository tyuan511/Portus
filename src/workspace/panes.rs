use std::rc::Rc;

use gpui_kit::{
    AnyElement, Context, CursorStyle, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Styled as _, canvas, div, px, rgb,
};

use super::types::{SplitDragState, TerminalPane};
use super::Workspace;
use crate::pane_tree::{PaneNode, SplitAxis};
use crate::theme::Colors;

impl Workspace {
    pub(super) fn render_pane_node(
        &self,
        tab_id: u64,
        node: &PaneNode<TerminalPane>,
        active_id: u64,
        is_split: bool,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match node {
            PaneNode::Leaf { id, value } => {
                let pane_id = *id;
                let is_focused = pane_id == active_id;
                let term = value.terminal.clone();
                let mut pane_div = div()
                    .id(("term-pane", pane_id as usize))
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            let Some(tab) = this.tabs.get_mut(this.active) else {
                                return;
                            };
                            let Some(pane) = tab.root.as_ref().and_then(|r| r.find(pane_id)) else {
                                return;
                            };
                            pane.terminal.update(cx, |t, cx| {
                                t.clear_attention(cx);
                                t.focus_handle().focus(window, cx);
                            });
                            if tab.active_pane_id != pane_id {
                                tab.active_pane_id = pane_id;
                                this.sync_last_local_cwd(cx);
                                this.sync_file_drawer(window, cx);
                                this.sync_agent_bus(cx);
                                this.save_session(cx);
                                cx.notify();
                            }
                        }),
                    )
                    .child(term);
                if is_split && !is_focused {
                    pane_div = pane_div.opacity(0.85);
                }
                pane_div.into_any_element()
            }
            PaneNode::Split {
                id,
                axis,
                ratio,
                first,
                second,
            } => {
                let split_id = *id;
                let axis = *axis;
                let ratio = *ratio;
                let first_el = self.render_pane_node(tab_id, first, active_id, is_split, colors, cx);
                let second_el = self.render_pane_node(tab_id, second, active_id, is_split, colors, cx);
                let is_dragging = self
                    .split_drag
                    .is_some_and(|d| d.tab_id == tab_id && d.split_id == split_id);
                let split_bounds = Rc::clone(&self.split_bounds);
                let bounds_reader = Rc::clone(&self.split_bounds);

                let bounds_tracker = canvas(
                    move |bounds, _, _| {
                        split_bounds.borrow_mut().insert(split_id, bounds);
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0();

                let first_wrap = div()
                    .flex_basis(px(0.))
                    .flex_grow(ratio)
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .child(first_el);

                let second_wrap = div()
                    .flex_basis(px(0.))
                    .flex_grow(1.0 - ratio)
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .child(second_el);

                let line_color = if is_dragging {
                    rgb(colors.accent).into()
                } else {
                    colors.hairline()
                };

                let mut divider = div()
                    .id(("split-divider", split_id as usize))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if event.click_count >= 2 {
                                if let Some(tab) = this.tabs.iter_mut().find(|t| t.id == tab_id)
                                    && let Some(root) = &mut tab.root
                                {
                                    root.set_ratio(split_id, 0.5);
                                    this.save_session(cx);
                                    cx.notify();
                                }
                                return;
                            }
                            if let Some(bounds) = bounds_reader.borrow().get(&split_id).copied() {
                                let (origin, extent) = match axis {
                                    SplitAxis::Horizontal => (
                                        f32::from(bounds.origin.x),
                                        f32::from(bounds.size.width),
                                    ),
                                    SplitAxis::Vertical => (
                                        f32::from(bounds.origin.y),
                                        f32::from(bounds.size.height),
                                    ),
                                };
                                this.split_drag = Some(SplitDragState {
                                    tab_id,
                                    split_id,
                                    axis,
                                    origin,
                                    extent,
                                });
                                cx.notify();
                            }
                        }),
                    );

                divider = match axis {
                    SplitAxis::Horizontal => divider
                        .w(px(5.))
                        .h_full()
                        .cursor(CursorStyle::ResizeLeftRight)
                        .hover(|s| s.bg(colors.accent_soft()))
                        .child(div().w(px(1.)).h_full().bg(line_color)),
                    SplitAxis::Vertical => divider
                        .h(px(5.))
                        .w_full()
                        .cursor(CursorStyle::ResizeUpDown)
                        .hover(|s| s.bg(colors.accent_soft()))
                        .child(div().h(px(1.)).w_full().bg(line_color)),
                };

                let mut container = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .flex();
                container = match axis {
                    SplitAxis::Horizontal => container.flex_row(),
                    SplitAxis::Vertical => container.flex_col(),
                };
                container
                    .child(bounds_tracker)
                    .child(first_wrap)
                    .child(divider)
                    .child(second_wrap)
                    .into_any_element()
            }
        }
    }
}
