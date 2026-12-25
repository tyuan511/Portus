use gpui_kit::{
    AnyElement, AppContext as _, ClipboardItem, Context, DragMoveEvent,
    FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, Point, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, anchored,
    deferred, div, prelude::FluentBuilder as _, px, rgb, transparent_black,
};

use super::types::{DraggedTab, RightDrawer, VaultSection};
use super::Workspace;
use crate::icons::Icon;
use crate::pane_tree::SplitAxis;
use crate::platform::drag_window;
use crate::quick_connect::parse_quick_ssh;
use crate::settings::HostProfile;
use crate::ssh::ServerTelemetry;
use gpui_terminal::TerminalProgress;
use crate::terminal::AgentActivity;
use crate::theme::Colors;

impl Workspace {
    pub(super) fn titlebar(
        &self,
        colors: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let language = self.language;
        let is_fullscreen = window.is_fullscreen();
        let mcp_pending_count = self.mcp_monitor.pending_count();
        let attention_count = self.unread_attention_count(cx);
        let has_alerts = attention_count > 0 || mcp_pending_count > 0;

        let in_vault = self.is_active_vault();
        let active_term = (!in_vault).then(|| self.active_terminal()).flatten();
        let active_ssh_connected = active_term
            .as_ref()
            .is_some_and(|t| {
                let r = t.read(cx);
                r.is_ssh() && r.is_connected()
            });

        let bar_bg = if in_vault {
            colors.content_bg(self.opacity)
        } else {
            colors.term_bg_for(self.theme.palette().background, self.opacity)
        };

        let left_inset = if cfg!(target_os = "macos") && !is_fullscreen {
            px(66.)
        } else {
            px(0.)
        };

        let single_tab_mode = self.tabs.len() == 1;

        let center_el = if single_tab_mode {
            let tab = &self.tabs[0];
            let tab_id = tab.id;
            let (title, show_dot, dot_color, tab_progress) = if tab.is_vault {
                (
                    language.text("Hosts", "主机管理").to_owned(),
                    false,
                    colors.muted,
                    TerminalProgress::Hidden,
                )
            } else {
                let leaves = tab.leaves();
                let any_attention = leaves
                    .iter()
                    .any(|(_, p)| p.terminal.read(cx).unread_attention());
                let any_error = leaves
                    .iter()
                    .any(|(_, p)| p.terminal.read(cx).agent_activity() == AgentActivity::Error);
                let active_prog = leaves
                    .iter()
                    .map(|(_, p)| p.terminal.read(cx).progress())
                    .find(|p| p.is_active())
                    .unwrap_or(TerminalProgress::Hidden);
                let term = tab.active_pane().map(|p| p.terminal.read(cx));
                let (is_ssh, connected, has_error, title) = match term {
                    Some(t) => (
                        t.is_ssh(),
                        t.is_connected(),
                        t.has_error(),
                        tab.custom_title
                            .clone()
                            .unwrap_or_else(|| t.title().to_owned()),
                    ),
                    None => (
                        false,
                        false,
                        false,
                        tab.custom_title
                            .clone()
                            .unwrap_or_else(|| "Terminal".into()),
                    ),
                };
                let split_suffix = tab.split_suffix();
                let pin_prefix = if tab.pinned { "📌 " } else { "" };
                let (show_dot, dot) = if any_attention {
                    (true, colors.warning())
                } else if any_error || has_error {
                    (true, colors.danger)
                } else if is_ssh && connected {
                    (true, colors.success)
                } else if is_ssh {
                    (true, colors.warning())
                } else {
                    (false, colors.muted)
                };
                (
                    format!("{pin_prefix}{title}{split_suffix}"),
                    show_dot,
                    dot,
                    active_prog,
                )
            };

            let progress_line = tab_progress.is_active().then(|| {
                let (bar_color, pct) = match tab_progress {
                    TerminalProgress::Normal(p) => (colors.accent, (p as f32).clamp(8.0, 100.0)),
                    TerminalProgress::Error(p) => (colors.danger, p.unwrap_or(100) as f32),
                    TerminalProgress::Indeterminate => (colors.accent, 40.0),
                    TerminalProgress::Paused(p) => (colors.warning(), p.unwrap_or(65) as f32),
                    TerminalProgress::Hidden => (colors.accent, 0.0),
                };
                div()
                    .absolute()
                    .bottom(px(1.))
                    .left(px(12.))
                    .right(px(12.))
                    .h(px(2.))
                    .rounded_full()
                    .bg(rgb(bar_color).alpha(0.18))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(gpui_kit::relative(pct / 100.0))
                            .bg(rgb(bar_color)),
                    )
            });

            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("single-tab-title")
                        .relative()
                        .h(px(28.))
                        .px(px(14.))
                        .rounded_full()
                        .hover(|s| s.bg(colors.glass_capsule_bg()))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                                if event.click_count == 2 {
                                    cx.stop_propagation();
                                    this.open_rename_tab_modal(tab_id, window, cx);
                                }
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_tab_context_menu(tab_id, event.position, cx);
                            }),
                        )
                        .children(show_dot.then(|| {
                            div()
                                .size(px(6.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(rgb(dot_color))
                        }))
                        .child(
                            div()
                                .truncate()
                                .max_w(px(440.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(colors.secondary))
                                .child(title),
                        )
                        .children(progress_line),
                )
                .into_any_element()
        } else {
            let has_tab_drag = cx.has_active_drag();
            let dragging_tab_id = has_tab_drag.then_some(self.dragging_tab_id).flatten();
            let tab_drop_target = has_tab_drag.then_some(self.tab_drop_target).flatten();

            let tabs_row = div()
                .id("session-tabs-strip")
                .flex_1()
                .min_w_0()
                .h(px(28.))
                .p(px(1.5))
                .rounded_full()
                .bg(colors.glass_capsule_bg())
                .border_1()
                .border_color(colors.glass_rim())
                .overflow_x_scroll()
                .track_scroll(&self.tab_scroll)
                .flex()
                .items_center()
                .gap(px(1.))
                .on_drag_move::<DraggedTab>(cx.listener(
                    |this, event: &DragMoveEvent<DraggedTab>, _, cx| {
                        let dragged_id = event.drag(cx).tab_id;
                        let mut changed = false;
                        if this.tab_context_menu.take().is_some() {
                            changed = true;
                        }
                        if this.new_tab_menu_open {
                            this.new_tab_menu_open = false;
                            changed = true;
                        }
                        if this.tools_menu_open {
                            this.tools_menu_open = false;
                            changed = true;
                        }
                        if this.dragging_tab_id != Some(dragged_id) {
                            this.dragging_tab_id = Some(dragged_id);
                            changed = true;
                        }
                        if !event.bounds.contains(&event.event.position)
                            && this.tab_drop_target.is_some()
                        {
                            this.tab_drop_target = None;
                            changed = true;
                        }
                        if changed {
                            cx.notify();
                        }
                    },
                ))
                .on_drop::<DraggedTab>(cx.listener(|this, drag: &DraggedTab, _, cx| {
                    if let Some(target) = this.tab_drop_target {
                        this.reorder_tab(drag.tab_id, target.target_id, target.insert_after, cx);
                    } else {
                        this.dragging_tab_id = None;
                        this.tab_drop_target = None;
                        cx.notify();
                    }
                }))
                .children(self.tabs.iter().enumerate().map(|(idx, tab)| {
                    let tab_id = tab.id;
                    let is_vault_tab = tab.is_vault;
                    let is_active = idx == self.active;
                    let is_dragging = dragging_tab_id == Some(tab_id);
                    let drop_side = tab_drop_target
                        .filter(|t| t.target_id == tab_id)
                        .map(|t| t.insert_after);
                    let (dot_color, show_dot, label, has_attention, tab_progress) = if is_vault_tab {
                        (
                            colors.muted,
                            false,
                            language.text("Hosts", "主机管理").to_owned(),
                            false,
                            TerminalProgress::Hidden,
                        )
                    } else {
                        let leaves = tab.leaves();
                        let any_attention = leaves
                            .iter()
                            .any(|(_, p)| p.terminal.read(cx).unread_attention());
                        let any_running = leaves.iter().any(|(_, p)| {
                            p.terminal.read(cx).agent_activity() == AgentActivity::Running
                        });
                        let any_error = leaves.iter().any(|(_, p)| {
                            p.terminal.read(cx).agent_activity() == AgentActivity::Error
                        });
                        let active_prog = leaves
                            .iter()
                            .map(|(_, p)| p.terminal.read(cx).progress())
                            .find(|p| p.is_active())
                            .unwrap_or(TerminalProgress::Hidden);
                        let term = tab.active_pane().map(|p| p.terminal.read(cx));
                        let (is_ssh, connected, has_error, title) = match term {
                            Some(t) => (
                                t.is_ssh(),
                                t.is_connected(),
                                t.has_error(),
                                tab.custom_title
                                    .clone()
                                    .unwrap_or_else(|| t.title().to_owned()),
                            ),
                            None => (
                                false,
                                false,
                                false,
                                tab.custom_title
                                    .clone()
                                    .unwrap_or_else(|| "Terminal".into()),
                            ),
                        };
                        let (dot, show) = if any_attention {
                            (colors.warning(), true)
                        } else if any_error || has_error {
                            (colors.danger, true)
                        } else if any_running {
                            (colors.accent, true)
                        } else if is_ssh && connected {
                            (colors.success, true)
                        } else if is_ssh {
                            (colors.warning(), true)
                        } else {
                            (colors.muted, false)
                        };
                        let split_suffix = tab.split_suffix();
                        let pin_prefix = if tab.pinned { "📌 " } else { "" };
                        (
                            dot,
                            show,
                            format!("{pin_prefix}{title}{split_suffix}"),
                            any_attention,
                            active_prog,
                        )
                    };

                    let progress_bar = tab_progress.is_active().then(|| {
                        let (bar_color, pct) = match tab_progress {
                            TerminalProgress::Normal(p) => {
                                (colors.accent, (p as f32).clamp(8.0, 100.0))
                            }
                            TerminalProgress::Error(p) => (colors.danger, p.unwrap_or(100) as f32),
                            TerminalProgress::Indeterminate => (colors.accent, 40.0),
                            TerminalProgress::Paused(p) => {
                                (colors.warning(), p.unwrap_or(65) as f32)
                            }
                            TerminalProgress::Hidden => (colors.accent, 0.0),
                        };
                        div()
                            .absolute()
                            .bottom(px(1.))
                            .left(px(12.))
                            .right(px(12.))
                            .h(px(1.5))
                            .rounded_full()
                            .bg(rgb(bar_color).alpha(0.18))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .w(gpui_kit::relative(pct / 100.0))
                                    .bg(rgb(bar_color)),
                            )
                    });

                    let attention_line = (has_attention && !is_active).then(|| {
                        div()
                            .absolute()
                            .bottom(px(1.))
                            .left(px(14.))
                            .right(px(14.))
                            .h(px(1.5))
                            .rounded_full()
                            .bg(rgb(colors.warning()).alpha(0.85))
                    });

                    let drop_indicator = drop_side.map(|insert_after| {
                        let bar = div()
                            .absolute()
                            .top(px(4.))
                            .bottom(px(4.))
                            .w(px(2.))
                            .rounded_full()
                            .bg(rgb(colors.accent));
                        if insert_after {
                            bar.right_0()
                        } else {
                            bar.left_0()
                        }
                    });

                    let drag_payload = DraggedTab {
                        tab_id,
                        label: SharedString::from(label.clone()),
                        dot_color,
                        colors,
                    };

                    let tab_group: SharedString = format!("glass-tab-{tab_id}").into();

                    let tab_el = div()
                        .id(("session-tab", tab_id))
                        .group(tab_group.clone())
                        .relative()
                        .flex_1()
                        .min_w(px(100.))
                        .h_full()
                        .px(px(10.))
                        .rounded_full()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .border_1()
                        .border_color(if is_active {
                            colors.glass_rim_strong()
                        } else {
                            transparent_black().into()
                        })
                        .bg(if is_active {
                            colors.glass_active_pill()
                        } else {
                            transparent_black().into()
                        })
                        .opacity(if is_dragging { 0.45 } else { 1.0 })
                        .hover(move |s| {
                            if is_active {
                                s
                            } else {
                                s.bg(colors.glass_hover_pill())
                            }
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                if event.click_count == 2 && !is_vault_tab {
                                    this.open_rename_tab_modal(tab_id, window, cx);
                                }
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                                if event.click_count == 2 {
                                    cx.stop_propagation();
                                    this.open_rename_tab_modal(tab_id, window, cx);
                                }
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.open_tab_context_menu(tab_id, event.position, cx);
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab_by_id(tab_id, window, cx);
                            }),
                        )
                        .on_drag(drag_payload, |drag, _offset, _, cx| {
                            cx.new(|_| drag.clone())
                        })
                        .on_drag_move::<DraggedTab>(cx.listener(
                            move |this, event: &DragMoveEvent<DraggedTab>, _, cx| {
                                if !event.bounds.contains(&event.event.position) {
                                    return;
                                }
                                let dragged_id = event.drag(cx).tab_id;
                                let insert_after =
                                    event.event.position.x >= event.bounds.center().x;
                                let next_target =
                                    this.tab_drop_target_for(dragged_id, tab_id, insert_after);
                                if this.tab_drop_target != next_target
                                    || this.dragging_tab_id != Some(dragged_id)
                                {
                                    this.dragging_tab_id = Some(dragged_id);
                                    this.tab_drop_target = next_target;
                                    cx.notify();
                                }
                            },
                        ))
                        .on_drop::<DraggedTab>(cx.listener(
                            move |this, drag: &DraggedTab, _, cx| {
                                let insert_after = this
                                    .tab_drop_target
                                    .filter(|t| t.target_id == tab_id)
                                    .map(|t| t.insert_after)
                                    .unwrap_or_else(|| {
                                        let from =
                                            this.tabs.iter().position(|t| t.id == drag.tab_id);
                                        let target =
                                            this.tabs.iter().position(|t| t.id == tab_id);
                                        matches!((from, target), (Some(f), Some(t)) if f < t)
                                    });
                                this.reorder_tab(drag.tab_id, tab_id, insert_after, cx);
                            },
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_tab(idx, window, cx);
                        }))
                        .children((!tab.pinned).then(|| {
                            div()
                                .id(("tab-close", tab_id))
                                .absolute()
                                .left(px(6.))
                                .size(px(16.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(0.0)
                                .group_hover(tab_group, |s| s.opacity(1.0))
                                .hover(|s| s.bg(colors.glass_hover_pill()))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close_tab(idx, window, cx);
                                }))
                                .child(Icon::Close.render(px(9.5), colors.secondary))
                        }))
                        .child(
                            div()
                                .max_w_full()
                                .px(px(16.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(6.))
                                .children(is_vault_tab.then(|| {
                                    Icon::Server.render(
                                        px(11.5),
                                        if is_active {
                                            colors.foreground
                                        } else {
                                            colors.secondary
                                        },
                                    )
                                }))
                                .children(show_dot.then(|| {
                                    div()
                                        .size(px(5.5))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(rgb(dot_color))
                                }))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.5))
                                        .font_weight(if is_active || has_attention {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(rgb(if is_active || has_attention {
                                            colors.foreground
                                        } else {
                                            colors.secondary
                                        }))
                                        .child(label),
                                ),
                        )
                        .children(attention_line)
                        .children(progress_bar)
                        .children(drop_indicator);

                    tab_el
                }));

            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .child(tabs_row)
                .into_any_element()
        };

        let ssh_telemetry_dot = active_ssh_connected.then(|| {
            div()
                .id("titlebar-tele-dot")
                .size(px(24.))
                .rounded_full()
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .bg(if self.telemetry_open {
                    colors.glass_active_pill()
                } else {
                    transparent_black().into()
                })
                .hover(|s| s.bg(colors.glass_hover_pill()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.new_tab_menu_open = false;
                    this.tools_menu_open = false;
                    this.tab_context_menu = None;
                    this.telemetry_open = !this.telemetry_open;
                    cx.notify();
                }))
                .child(
                    div()
                        .size(px(6.))
                        .rounded_full()
                        .bg(rgb(if self.telemetry_open {
                            colors.accent
                        } else {
                            colors.success
                        })),
                )
        });

        let new_tab_btn = div()
            .id("new-tab-dropdown")
            .size(px(24.))
            .flex_shrink_0()
            .rounded_full()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .bg(if self.new_tab_menu_open {
                colors.glass_active_pill()
            } else {
                transparent_black().into()
            })
            .hover(|s| s.bg(colors.glass_hover_pill()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_drag_move::<DraggedTab>(cx.listener(|this, event, _, cx| {
                this.on_tail_tab_drag_move(event, cx);
            }))
            .on_drop::<DraggedTab>(cx.listener(|this, drag, _, cx| {
                this.on_tail_tab_drop(drag, cx);
            }))
            .on_click(cx.listener(|this, event: &gpui_kit::ClickEvent, _, cx| {
                this.tab_context_menu = None;
                this.tools_menu_open = false;
                this.telemetry_open = false;
                this.new_tab_menu_open = !this.new_tab_menu_open;
                this.new_tab_menu_pos = Some(event.position());
                cx.notify();
            }))
            .child(Icon::Plus.render(
                px(12.5),
                if self.new_tab_menu_open {
                    colors.foreground
                } else {
                    colors.secondary
                },
            ));

        let tools_btn = div()
            .id("titlebar-tools-btn")
            .relative()
            .size(px(24.))
            .flex_shrink_0()
            .rounded_full()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .bg(if self.tools_menu_open {
                colors.glass_active_pill()
            } else {
                transparent_black().into()
            })
            .hover(|s| s.bg(colors.glass_hover_pill()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.tab_context_menu = None;
                this.new_tab_menu_open = false;
                this.telemetry_open = false;
                this.tools_menu_open = !this.tools_menu_open;
                cx.notify();
            }))
            .child(Icon::MoreHorizontal.render(
                px(13.5),
                if self.tools_menu_open {
                    colors.foreground
                } else {
                    colors.secondary
                },
            ))
            .children(has_alerts.then(|| {
                div()
                    .absolute()
                    .top(px(3.))
                    .right(px(3.))
                    .size(px(5.5))
                    .rounded_full()
                    .bg(rgb(colors.warning()))
            }));

        let right_controls = div()
            .h(px(28.))
            .flex_shrink_0()
            .px(px(2.))
            .rounded_full()
            .bg(colors.glass_capsule_bg())
            .border_1()
            .border_color(colors.glass_rim())
            .flex()
            .items_center()
            .gap(px(1.))
            .children(ssh_telemetry_dot)
            .child(new_tab_btn)
            .child(tools_btn);

        let left_spacer = div().h_full().w(left_inset).flex_shrink_0();

        div()
            .id("unified-titlebar")
            .h(px(38.))
            .w_full()
            .px(px(8.))
            .bg(bar_bg)
            .flex()
            .items_center()
            .gap(px(5.))
            .on_mouse_down(MouseButton::Left, drag_window)
            .child(left_spacer)
            .child(center_el)
            .child(right_controls)
    }

    pub(super) fn render_tools_menu(
        &self,
        colors: Colors,
        telemetry: Option<&ServerTelemetry>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let language = self.language;
        let in_vault = self.is_active_vault();
        let active_term = (!in_vault).then(|| self.active_terminal()).flatten();
        let can_sftp = self.file_drawer_terminal(cx).is_some();
        let (is_ssh, connected, has_host, is_split, tunnel_count) = match active_term {
            Some(ref term_entity) => {
                let t = term_entity.read(cx);
                let host_opt = t.host_profile();
                let t_count = self
                    .tunnels
                    .as_ref()
                    .and_then(|tunnels| {
                        host_opt.map(|h| tunnels.read(cx).active_count_for_host(h.id, cx))
                    })
                    .unwrap_or(0);
                let split = self
                    .tabs
                    .get(self.active)
                    .is_some_and(|tab| tab.leaf_count() > 1);
                (
                    t.is_ssh(),
                    t.is_connected(),
                    host_opt.is_some(),
                    split,
                    t_count,
                )
            }
            None => (false, false, false, false, 0),
        };
        let docker_count = telemetry
            .map(|t| t.containers.iter().filter(|c| c.running).count())
            .unwrap_or(0);
        let attention_count = self.unread_attention_count(cx);
        let mcp_pending_count = self.mcp_monitor.pending_count();

        let item_row = |id: &'static str,
                        icon: Icon,
                        label: SharedString,
                        shortcut: Option<&'static str>,
                        active: bool| {
            div()
                .id(id)
                .px(px(10.))
                .py(px(6.5))
                .rounded(px(9.))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(8.))
                .bg(if active {
                    colors.glass_active_pill()
                } else {
                    transparent_black().into()
                })
                .hover(|s| s.bg(colors.glass_hover_pill()))
                .child(icon.render(
                    px(13.),
                    if active {
                        colors.foreground
                    } else {
                        colors.secondary
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(rgb(colors.foreground))
                        .child(label),
                )
                .children(shortcut.map(|kbd| {
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(colors.muted))
                        .child(kbd)
                }))
        };

        let divider = || {
            div()
                .h(px(1.))
                .mx(px(6.))
                .my(px(4.))
                .bg(colors.hairline())
        };

        let mut menu = div()
            .id("titlebar-tools-menu")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .top(px(46.))
            .right(px(10.))
            .w(px(272.))
            .rounded(px(16.))
            .bg(colors.popover_bg())
            .border_1()
            .border_color(colors.glass_rim_strong())
            .shadow_2xl()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(1.5));

        if attention_count > 0 {
            menu = menu.child(
                div()
                    .id("tools-menu-attention")
                    .px(px(9.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .bg(colors.warning_soft())
                    .hover(|s| s.bg(rgb(colors.warning()).alpha(0.24)))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tools_menu_open = false;
                        this.jump_next_attention(window, cx);
                    }))
                    .child(
                        div()
                            .size(px(6.5))
                            .rounded_full()
                            .bg(rgb(colors.warning())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(colors.foreground))
                            .child(format!(
                                "{attention_count} {}",
                                language.text("waiting for attention", "项待处理")
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(colors.muted))
                            .child("⇧⌘U"),
                    ),
            );
        }

        if mcp_pending_count > 0 {
            menu = menu.child(
                div()
                    .id("tools-menu-mcp")
                    .px(px(9.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .bg(colors.warning_soft())
                    .hover(|s| s.bg(rgb(colors.warning()).alpha(0.24)))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tools_menu_open = false;
                        this.open_mcp_approvals(window, cx);
                    }))
                    .child(Icon::Mcp.render(px(13.), colors.warning()))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(colors.foreground))
                            .child(format!(
                                "{} ({mcp_pending_count})",
                                language.text("MCP Approvals", "MCP 待审批")
                            )),
                    ),
            );
        }

        if attention_count > 0 || mcp_pending_count > 0 {
            menu = menu.child(divider());
        }

        menu = menu
            .child(
                item_row(
                    "tools-menu-cmdk",
                    Icon::Search,
                    language.text("Command Palette…", "命令面板…").into(),
                    Some("⌘K"),
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    this.toggle_quick_connect(window, cx);
                })),
            )
            .children((!in_vault).then(|| {
                item_row(
                    "tools-menu-split-v",
                    Icon::Split,
                    language.text("Split Vertically", "左右分屏").into(),
                    Some("⌘D"),
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    this.split_active_pane(SplitAxis::Horizontal, None, window, cx);
                }))
            }))
            .children((!in_vault).then(|| {
                item_row(
                    "tools-menu-split-h",
                    Icon::Split,
                    language.text("Split Horizontally", "上下分屏").into(),
                    Some("⇧⌘D"),
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    this.split_active_pane(SplitAxis::Vertical, None, window, cx);
                }))
            }))
            .children((!in_vault && is_split).then(|| {
                let zoomed = self
                    .tabs
                    .get(self.active)
                    .is_some_and(|t| t.zoomed_pane_id.is_some());
                item_row(
                    "tools-menu-zoom",
                    Icon::Monitor,
                    language.text("Toggle Split Zoom", "切换分屏最大化").into(),
                    Some("⇧⌘↩"),
                    zoomed,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    this.toggle_zoom_pane(window, cx);
                }))
            }))
            .children((!in_vault && is_split).then(|| {
                item_row(
                    "tools-menu-equalize",
                    Icon::LayoutGrid,
                    language.text("Equalize Splits", "均分所有窗格").into(),
                    Some("⌃⌘="),
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tools_menu_open = false;
                    this.equalize_panes(cx);
                }))
            }))
            .children((!in_vault && is_split).then(|| {
                let broadcast = self
                    .tabs
                    .get(self.active)
                    .is_some_and(|t| t.broadcast_input);
                item_row(
                    "tools-menu-broadcast",
                    Icon::Keyboard,
                    language.text("Broadcast Input", "同步广播输入").into(),
                    Some("⌥⇧⌘I"),
                    broadcast,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tools_menu_open = false;
                    this.toggle_broadcast_input(cx);
                }))
            }))
            .children((!in_vault).then(|| {
                item_row(
                    "tools-menu-find",
                    Icon::Search,
                    language.text("Find in Terminal", "终端内搜索").into(),
                    Some("⌘F"),
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    if let Some(terminal) = this.active_terminal() {
                        terminal.update(cx, |t, cx| t.toggle_search(window, cx));
                    }
                }))
            }))
            .children((!in_vault).then(|| {
                item_row(
                    "tools-menu-clear",
                    Icon::Trash,
                    language.text("Clear Buffer", "清空缓冲区").into(),
                    Some("⇧⌘K"),
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tools_menu_open = false;
                    if let Some(terminal) = this.active_terminal() {
                        terminal.update(cx, |t, cx| t.clear_buffer(cx));
                    }
                }))
            }))
            .children((!in_vault).then(|| {
                item_row(
                    "tools-menu-copy-last-output",
                    Icon::Copy,
                    language
                        .text("Copy Last Command Output", "复制上一条命令输出")
                        .into(),
                    Some("⇧⌘O"),
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    if let Some(terminal) = this.active_terminal() {
                        terminal.update(cx, |t, cx| t.copy_last_command_output(window, cx));
                    }
                }))
            }))
            .children((!in_vault).then(|| {
                item_row(
                    "tools-menu-export",
                    Icon::Upload,
                    language.text("Export Session Log…", "导出会话日志…").into(),
                    None,
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    if let Some(terminal) = this.active_terminal() {
                        terminal.update(cx, |t, cx| t.export_scrollback(window, cx));
                    }
                }))
            }))
            .child(divider())
            .child(
                item_row(
                    "tools-menu-save-preset",
                    Icon::Plus,
                    language
                        .text("Save Workspace Preset…", "保存当前为工作区预设…")
                        .into(),
                    None,
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    this.open_save_preset_modal(window, cx);
                })),
            );

        let presets: Vec<(u64, String)> = self
            .settings
            .read(cx)
            .current
            .presets
            .iter()
            .map(|p| (p.id, p.name.clone()))
            .collect();
        for (preset_id, preset_name) in presets {
            menu = menu.child(
                div()
                    .id(("tools-menu-preset", preset_id))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(9.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .hover(|s| s.bg(colors.glass_hover_pill()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.tools_menu_open = false;
                        this.apply_workspace_preset(preset_id, window, cx);
                    }))
                    .child(Icon::LayoutGrid.render(px(12.5), colors.secondary))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(colors.foreground))
                            .child(preset_name),
                    )
                    .child(
                        div()
                            .id(("tools-menu-preset-del", preset_id))
                            .p(px(2.))
                            .rounded(px(4.))
                            .hover(|s| s.bg(colors.danger_soft()))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.delete_workspace_preset(preset_id, cx);
                            }))
                            .child(Icon::Close.render(px(10.), colors.muted)),
                    ),
            );
        }

        if !in_vault {
            let docker_label: SharedString = if docker_count > 0 {
                format!("Docker ({docker_count})").into()
            } else {
                "Docker".into()
            };
            let tunnels_label: SharedString = if tunnel_count > 0 {
                format!("{} ({tunnel_count})", language.text("Tunnels", "端口转发")).into()
            } else {
                language.text("Tunnels", "端口转发").into()
            };

            menu = menu
                .child(divider())
                .children(can_sftp.then(|| {
                    item_row(
                        "tools-menu-files",
                        Icon::Folder,
                        language.text("Files", "文件浏览").into(),
                        Some("⇧⌘E"),
                        self.right_drawer == Some(RightDrawer::Files),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tools_menu_open = false;
                        this.toggle_right_drawer(RightDrawer::Files, window, cx);
                    }))
                }))
                .child(
                    item_row(
                        "tools-menu-snippets",
                        Icon::Code,
                        language.text("Snippets", "命令片段").into(),
                        Some("⇧⌘S"),
                        self.right_drawer == Some(RightDrawer::Snippets),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tools_menu_open = false;
                        this.toggle_right_drawer(RightDrawer::Snippets, window, cx);
                    })),
                )
                .child({
                    let herdr_snap = self.herdr.snapshot();
                    let label = if herdr_snap.connected {
                        let attn = herdr_snap.attention_count();
                        if attn > 0 {
                            format!(
                                "{} ({} / {attn}!)",
                                language.text("Herdr Agents", "Herdr 智能体"),
                                herdr_snap.agents.len()
                            )
                        } else {
                            format!(
                                "{} ({})",
                                language.text("Herdr Agents", "Herdr 智能体"),
                                herdr_snap.agents.len()
                            )
                        }
                    } else {
                        language.text("Herdr Agents", "Herdr 智能体").into()
                    };
                    item_row(
                        "tools-menu-herdr",
                        Icon::Terminal,
                        label.into(),
                        Some("⇧⌘A"),
                        self.right_drawer == Some(RightDrawer::Herdr),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tools_menu_open = false;
                        this.toggle_right_drawer(RightDrawer::Herdr, window, cx);
                    }))
                })
                .children(is_ssh.then(|| {
                    item_row(
                        "tools-menu-docker",
                        Icon::HardDrive,
                        docker_label,
                        None,
                        self.right_drawer == Some(RightDrawer::Docker),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tools_menu_open = false;
                        this.toggle_right_drawer(RightDrawer::Docker, window, cx);
                    }))
                }))
                .children(has_host.then(|| {
                    item_row(
                        "tools-menu-tunnels",
                        Icon::Network,
                        tunnels_label,
                        None,
                        self.right_drawer == Some(RightDrawer::Tunnels),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tools_menu_open = false;
                        this.toggle_tunnels_drawer(window, cx);
                    }))
                }))
                .children((is_ssh && connected).then(|| {
                    item_row(
                        "tools-menu-telemetry",
                        Icon::Cpu,
                        language.text("Server Telemetry", "服务器监控").into(),
                        None,
                        self.telemetry_open,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tools_menu_open = false;
                        this.telemetry_open = !this.telemetry_open;
                        cx.notify();
                    }))
                }));
        }

        menu = menu
            .child(divider())
            .child(
                item_row(
                    "tools-menu-vault",
                    Icon::Server,
                    language.text("Hosts", "主机管理").into(),
                    Some("⌘0"),
                    in_vault,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    this.open_vault(VaultSection::Hosts, window, cx);
                })),
            )
            .child(
                item_row(
                    "tools-menu-settings",
                    Icon::Settings,
                    language.text("Settings…", "设置…").into(),
                    Some("⌘,"),
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    this.open_settings(window, cx);
                })),
            );

        div()
            .id("tools-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.tools_menu_open = false;
                    cx.notify();
                }),
            )
            .child(menu)
    }

    pub(super) fn render_new_tab_menu(&self, colors: Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        // Ad-hoc targets typed into Quick Connect earlier, offered before the
        // saved hosts so an occasional server is one click away.
        let (hosts, recents) = {
            let saved = &self.settings.read(cx).current;
            let recents: Vec<(String, HostProfile)> = saved
                .recent_connections
                .iter()
                .take(5)
                .filter_map(|target| parse_quick_ssh(target).map(|host| (target.clone(), host)))
                .collect();
            (saved.hosts.clone(), recents)
        };
        let mono_font: SharedString = if self.font_family.trim().is_empty() {
            if cfg!(target_os = "macos") {
                "Menlo".into()
            } else if cfg!(windows) {
                "Consolas".into()
            } else {
                "DejaVu Sans Mono".into()
            }
        } else {
            self.font_family.trim().to_owned().into()
        };
        let section_label = |label: &'static str| {
            div()
                .px(px(8.))
                .pt(px(5.))
                .pb(px(2.))
                .text_size(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(colors.muted))
                .child(label)
        };
        let has_recents = !recents.is_empty();
        let mut connection_rows: Vec<AnyElement> = Vec::new();
        connection_rows.push(
            div()
                .id("new-tab-menu-connect")
                .flex_shrink_0()
                .px(px(8.))
                .py(px(6.5))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(colors.glass_hover_pill()))
                .flex()
                .items_center()
                .gap(px(8.))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.new_tab_menu_open = false;
                    this.toggle_quick_connect(window, cx);
                }))
                .child(Icon::Play.render(px(13.5), colors.secondary))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.))
                        .line_height(px(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(colors.foreground))
                        .child(language.text("Connect to…", "连接到…")),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .line_height(px(14.))
                        .text_color(rgb(colors.muted))
                        .child("⌘K"),
                )
                .into_any_element(),
        );
        for (ix, (target, host)) in recents.into_iter().enumerate() {
            let icon = host.icon.icon();
            if ix == 0 {
                connection_rows.push(
                    section_label(language.text("RECENT", "最近连接")).into_any_element(),
                );
            }
            connection_rows.push(
                div()
                    .id(("new-tab-menu-recent", ix))
                    .flex_shrink_0()
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(colors.accent_soft()))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.new_tab_menu_open = false;
                        this.connect_host(host.clone(), window, cx);
                    }))
                    .child(icon.render(px(14.), colors.secondary))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .line_height(px(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(colors.foreground))
                            .child(target),
                    )
                    .into_any_element(),
            );
        }
        if !hosts.is_empty() {
            if has_recents {
                connection_rows.push(
                    section_label(language.text("HOSTS", "主机")).into_any_element(),
                );
            }
            connection_rows.extend(hosts.into_iter().enumerate().map(|(ix, host)| {
                let label = host.name.clone();
                let endpoint = host.endpoint();
                let icon = host.icon.icon();
                div()
                    .id(("new-tab-menu-host", ix))
                    .flex_shrink_0()
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(colors.accent_soft()))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.new_tab_menu_open = false;
                        this.connect_host(host.clone(), window, cx);
                    }))
                    .child(icon.render(px(14.), colors.secondary))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .line_height(px(15.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(colors.foreground))
                                    .child(label),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .line_height(px(13.))
                                    .font_family(mono_font.clone())
                                    .text_color(rgb(colors.muted))
                                    .child(endpoint),
                            ),
                    )
                    .into_any_element()
            }));
        }

        let menu = div()
            .id("new-tab-host-menu")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .top(px(46.))
            .right(px(38.))
            .w(px(252.))
            .max_h(px(348.))
            .rounded(px(16.))
            .bg(colors.popover_bg())
            .border_1()
            .border_color(colors.glass_rim_strong())
            .shadow_2xl()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .id("new-tab-menu-local")
                    .flex_shrink_0()
                    .px(px(10.))
                    .py(px(6.5))
                    .rounded(px(9.))
                    .cursor_pointer()
                    .hover(|s| s.bg(colors.glass_hover_pill()))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.new_tab_menu_open = false;
                        this.new_tab(window, cx);
                    }))
                    .child(Icon::Terminal.render(px(13.5), colors.secondary))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .line_height(px(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(colors.foreground))
                            .child(language.text("Local Terminal", "本地终端")),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .line_height(px(14.))
                            .text_color(rgb(colors.muted))
                            .child("⌘T"),
                    ),
            )
            .child(
                div()
                    .id("new-tab-menu-worktree")
                    .flex_shrink_0()
                    .px(px(10.))
                    .py(px(6.5))
                    .rounded(px(9.))
                    .cursor_pointer()
                    .hover(|s| s.bg(colors.glass_hover_pill()))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.new_tab_menu_open = false;
                        this.open_worktree_modal(window, cx);
                    }))
                    .child(Icon::Split.render(px(13.5), colors.secondary))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .line_height(px(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(colors.foreground))
                            .child(language.text("New Git Worktree…", "新建 Git Worktree…")),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .line_height(px(14.))
                            .text_color(rgb(colors.muted))
                            .child("⇧⌘G"),
                    ),
            )
            .child(
                div()
                    .h(px(1.))
                    .flex_shrink_0()
                    .mx(px(4.))
                    .my(px(3.))
                    .bg(colors.hairline()),
            )
            .child(
                div()
                    .id("new-tab-menu-hosts-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(connection_rows),
            );

        div()
            .id("new-tab-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.new_tab_menu_open = false;
                    cx.notify();
                }),
            )
            .child(menu)
    }

    pub(super) fn render_tab_context_menu(
        &self,
        tab_id: u64,
        pos: Point<Pixels>,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return div().into_any_element();
        };
        let language = self.language;
        let tab = &self.tabs[idx];
        let is_vault_tab = tab.is_vault;
        let is_split = !is_vault_tab && tab.leaf_count() > 1;
        let active_term = (!is_vault_tab)
            .then(|| tab.active_pane().map(|p| p.terminal.read(cx)))
            .flatten();
        let is_ssh = active_term.is_some_and(|t| t.is_ssh());
        let cwd = active_term.and_then(|t| t.cwd().map(str::to_owned));
        let is_pinned = tab.pinned;
        let can_reopen = !self.closed_tabs.is_empty();
        let can_close = !is_pinned;
        let can_close_others = self.tabs.iter().any(|t| t.id != tab_id && !t.pinned);
        let can_close_right = self.tabs[idx + 1..].iter().any(|t| !t.pinned);

        let menu_item = |id: &'static str, icon: Icon, label: &'static str, enabled: bool| {
            let text_color = if enabled {
                colors.foreground
            } else {
                colors.muted
            };
            let icon_color = if enabled {
                colors.secondary
            } else {
                colors.muted
            };
            let mut row = div()
                .id(id)
                .h(px(29.))
                .px(px(10.))
                .rounded(px(9.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.5))
                .text_color(rgb(text_color))
                .child(icon.render(px(13.), icon_color))
                .child(label);
            if enabled {
                row = row.cursor_pointer().hover(|s| s.bg(colors.glass_hover_pill()));
            }
            row
        };

        let rename_row = menu_item(
            "tab-ctx-rename",
            Icon::Edit,
            language.text("Rename Tab…", "重命名标签…"),
            !is_vault_tab,
        )
        .when(!is_vault_tab, |el| {
            el.on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                this.open_rename_tab_modal(tab_id, window, cx);
            }))
        });

        let pin_row = menu_item(
            "tab-ctx-pin",
            Icon::Check,
            if is_pinned {
                language.text("Unpin Tab", "取消固定标签")
            } else {
                language.text("Pin Tab", "固定标签")
            },
            true,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.close_tab_context_menu(cx);
            this.toggle_pin_tab(tab_id, cx);
        }));

        let reopen_row = menu_item(
            "tab-ctx-reopen",
            Icon::Refresh,
            language.text("Reopen Closed Tab", "恢复已关闭标签"),
            can_reopen,
        )
        .when(can_reopen, |el| {
            el.on_click(cx.listener(|this, _, window, cx| {
                this.close_tab_context_menu(cx);
                this.reopen_closed_tab(window, cx);
            }))
        });

        let duplicate_row = menu_item(
            "tab-ctx-duplicate",
            Icon::Duplicate,
            language.text("Duplicate Tab", "复制标签"),
            !is_vault_tab,
        )
        .when(!is_vault_tab, |el| {
            el.on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                this.duplicate_tab(tab_id, window, cx);
            }))
        });

        let split_v_row = menu_item(
            "tab-ctx-split-v",
            Icon::Split,
            language.text("Split Vertically", "左右分屏"),
            !is_vault_tab,
        )
        .when(!is_vault_tab, |el| {
            el.on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                this.split_tab(tab_id, SplitAxis::Horizontal, window, cx);
            }))
        });

        let split_h_row = menu_item(
            "tab-ctx-split-h",
            Icon::Split,
            language.text("Split Horizontally", "上下分屏"),
            !is_vault_tab,
        )
        .when(!is_vault_tab, |el| {
            el.on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                this.split_tab(tab_id, SplitAxis::Vertical, window, cx);
            }))
        });

        let equalize_row = is_split.then(|| {
            menu_item(
                "tab-ctx-equalize",
                Icon::LayoutGrid,
                language.text("Equalize Splits", "均分所有窗格"),
                true,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                if let Some(idx) = this.tabs.iter().position(|t| t.id == tab_id) {
                    this.select_tab(idx, window, cx);
                    this.equalize_panes(cx);
                }
            }))
        });

        let reconnect_row = is_ssh.then(|| {
            menu_item(
                "tab-ctx-reconnect",
                Icon::Refresh,
                language.text("Reconnect", "重新连接"),
                true,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                this.reconnect_tab(tab_id, window, cx);
            }))
        });

        let copy_cwd_row = cwd.map(|cwd| {
            menu_item(
                "tab-ctx-copy-cwd",
                Icon::Copy,
                language.text("Copy Working Directory", "复制工作目录"),
                true,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                cx.write_to_clipboard(ClipboardItem::new_string(cwd.clone()));
                crate::notify::info(
                    this.language
                        .text("Working directory copied.", "已复制工作目录。"),
                    window,
                    cx,
                );
            }))
        });

        let mut close_row = menu_item(
            "tab-ctx-close",
            Icon::Close,
            language.text("Close Tab", "关闭标签"),
            can_close,
        );
        if can_close {
            close_row = close_row.on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                this.close_tab_by_id(tab_id, window, cx);
            }));
        }

        let mut close_others_row = menu_item(
            "tab-ctx-close-others",
            Icon::Close,
            language.text("Close Other Tabs", "关闭其他标签"),
            can_close_others,
        );
        if can_close_others {
            close_others_row = close_others_row.on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                this.close_other_tabs(tab_id, window, cx);
            }));
        }

        let mut close_right_row = menu_item(
            "tab-ctx-close-right",
            Icon::Close,
            language.text("Close Tabs to the Right", "关闭右侧标签"),
            can_close_right,
        );
        if can_close_right {
            close_right_row = close_right_row.on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                this.close_tabs_to_right(tab_id, window, cx);
            }));
        }

        let menu_card = div()
            .id("tab-context-menu")
            .min_w(px(210.))
            .p(px(6.))
            .rounded(px(16.))
            .bg(colors.popover_bg())
            .border_1()
            .border_color(colors.glass_rim_strong())
            .shadow_2xl()
            .flex()
            .flex_col()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(rename_row)
            .child(pin_row)
            .child(reopen_row)
            .child(duplicate_row)
            .child(split_v_row)
            .child(split_h_row)
            .children(equalize_row)
            .children(reconnect_row)
            .children(copy_cwd_row)
            .child(div().my(px(4.)).h(px(1.)).bg(colors.hairline()))
            .child(close_row)
            .child(close_others_row)
            .child(close_right_row);

        div()
            .id("tab-context-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_tab_context_menu(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_tab_context_menu(cx);
                }),
            )
            .child(deferred(
                anchored()
                    .position(pos)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu_card),
            ))
            .into_any_element()
    }

}
