use std::time::Duration;

use gpui_kit::{
    AppContext as _, ClipboardItem, Context, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _,
    Pixels, Point, StatefulInteractiveElement as _, Styled as _, Window, anchored,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    deferred, div, px, rgb,
};
use gpui_terminal::SearchOptions;

use super::{TerminalSession, TerminalStatus};
use crate::icons::Icon;
use crate::settings::Language;
use crate::theme::Colors;

impl TerminalSession {
    pub(super) fn open_context_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.context_menu = Some(position);
        cx.notify();
    }

    fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn render_context_menu(
        &self,
        pos: Point<Pixels>,
        colors: Colors,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let language = self.config.language;
        let has_selection = self
            .terminal
            .as_ref()
            .is_some_and(|view| view.read(cx).has_selection());
        let is_macos = cfg!(target_os = "macos");
        let copy_shortcut = if is_macos { "⌘C" } else { "Ctrl+Shift+C" };
        let paste_shortcut = if is_macos { "⌘V" } else { "Ctrl+Shift+V" };
        let select_all_shortcut = if is_macos { "⌘A" } else { "Ctrl+Shift+A" };
        let find_shortcut = if is_macos { "⌘F" } else { "Ctrl+F" };
        let clear_shortcut = if is_macos { "⇧⌘K" } else { "Ctrl+Shift+K" };

        let menu_item = |id: &'static str,
                         icon: Icon,
                         label: &'static str,
                         shortcut: Option<&'static str>,
                         enabled: bool| {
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
                .h(px(28.))
                .px(px(9.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(14.))
                .text_size(px(12.5))
                .text_color(rgb(text_color))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(icon.render(px(13.), icon_color))
                        .child(label),
                );
            if let Some(shortcut) = shortcut {
                row = row.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(colors.muted))
                        .child(shortcut),
                );
            }
            if enabled {
                row = row.cursor_pointer().hover(|s| s.bg(colors.accent_soft()));
            }
            row
        };

        let mut copy_row = menu_item(
            "term-ctx-copy",
            Icon::Copy,
            language.text("Copy", "复制"),
            Some(copy_shortcut),
            has_selection,
        );
        if has_selection {
            copy_row = copy_row.on_click(cx.listener(|this, _, window, cx| {
                this.close_context_menu(cx);
                if let Some(view) = &this.terminal {
                    view.update(cx, |view, cx| {
                        view.copy_selection(cx);
                    });
                }
                this.focus.focus(window, cx);
            }));
        }

        let paste_row = menu_item(
            "term-ctx-paste",
            Icon::Duplicate,
            language.text("Paste", "粘贴"),
            Some(paste_shortcut),
            true,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_context_menu(cx);
            if let Some(view) = &this.terminal {
                view.update(cx, |view, cx| view.paste_clipboard(cx));
            }
            this.focus.focus(window, cx);
        }));

        let select_all_row = menu_item(
            "term-ctx-select-all",
            Icon::List,
            language.text("Select All", "全选"),
            Some(select_all_shortcut),
            true,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_context_menu(cx);
            if let Some(view) = &this.terminal {
                view.update(cx, |view, cx| {
                    view.select_all(cx);
                });
            }
            this.focus.focus(window, cx);
        }));

        let find_row = menu_item(
            "term-ctx-find",
            Icon::Search,
            language.text("Find…", "搜索…"),
            Some(find_shortcut),
            true,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_context_menu(cx);
            if !this.search_open {
                this.toggle_search(window, cx);
            } else if let Some(input) = &this.search_input {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
        }));

        let clear_row = menu_item(
            "term-ctx-clear",
            Icon::Trash,
            language.text("Clear Buffer", "清空缓冲区"),
            Some(clear_shortcut),
            true,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_context_menu(cx);
            this.clear_buffer(cx);
            this.focus.focus(window, cx);
        }));

        let copy_last_output_row = menu_item(
            "term-ctx-copy-last-output",
            Icon::Copy,
            language.text("Copy Last Command Output", "复制上一条命令输出"),
            Some("⇧⌘O"),
            true,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_context_menu(cx);
            this.copy_last_command_output(window, cx);
            this.focus.focus(window, cx);
        }));

        let export_row = menu_item(
            "term-ctx-export",
            Icon::Upload,
            language.text("Export Session Log…", "导出会话日志…"),
            None,
            true,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_context_menu(cx);
            this.export_scrollback(window, cx);
            this.focus.focus(window, cx);
        }));

        let mut menu_card = div()
            .id("terminal-context-menu")
            .min_w(px(196.))
            .p(px(5.))
            .rounded(px(10.))
            .bg(colors.popover_bg())
            .border_1()
            .border_color(colors.hairline_strong())
            .shadow_xl()
            .flex()
            .flex_col()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(copy_row)
            .child(paste_row)
            .child(select_all_row)
            .child(div().my(px(4.)).h(px(1.)).bg(colors.hairline()))
            .child(find_row)
            .child(clear_row)
            .child(copy_last_output_row)
            .child(export_row);

        if has_selection {
            menu_card = menu_card.child(
                menu_item(
                    "term-ctx-clear-selection",
                    Icon::Close,
                    language.text("Clear Selection", "清除选区"),
                    None,
                    true,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_context_menu(cx);
                    if let Some(view) = &this.terminal {
                        view.update(cx, |view, cx| view.clear_selection(cx));
                    }
                    this.focus.focus(window, cx);
                })),
            );
        }

        div()
            .id("terminal-context-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_context_menu(cx);
                    this.focus.focus(window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &gpui_kit::MouseDownEvent, _, cx| {
                    this.open_context_menu(event.position, cx);
                }),
            )
            .child(deferred(
                anchored()
                    .position(pos)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu_card),
            ))
    }

    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_open {
            self.close_search(window, cx);
            return;
        }
        let selected = self.single_line_selection(cx);
        self.search_open = true;
        if self.search_input.is_none() {
            let placeholder = self
                .config
                .language
                .text("Find in terminal…", "在终端中搜索…");
            let state = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            let sub = cx.subscribe(&state, |this, _, event, cx| match event {
                InputEvent::Change => this.refresh_search(cx),
                InputEvent::PressEnter { shift, .. } => this.step_search(*shift, cx),
                _ => {}
            });
            self.search_input = Some(state);
            self._search_sub = Some(sub);
        }
        if let Some(input) = &self.search_input {
            if let Some(text) = selected {
                input.update(cx, |s, cx| {
                    s.set_value(text, window, cx);
                    s.focus(window, cx);
                });
            } else {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
        }
        self.refresh_search(cx);
    }

    pub fn use_selection_for_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.single_line_selection(cx) else {
            return;
        };
        if !self.search_open {
            self.toggle_search(window, cx);
            return;
        }
        if let Some(input) = &self.search_input {
            input.update(cx, |s, cx| {
                s.set_value(text.clone(), window, cx);
                s.focus(window, cx);
            });
        }
        self.search_seq = self.search_seq.wrapping_add(1);
        self.run_search_now(&text, cx);
    }

    fn single_line_selection(&self, cx: &Context<Self>) -> Option<String> {
        let view = self.terminal.as_ref()?;
        let raw = view.read(cx).terminal().with_grid(|g| g.selection_text())?;
        let first_line = raw
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())?;
        let truncated: String = first_line.chars().take(256).collect();
        (!truncated.is_empty()).then_some(truncated)
    }

    pub fn copy_last_command_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let output = self
            .terminal
            .as_ref()
            .and_then(|view| view.read(cx).terminal().with_grid(|g| g.last_command_output()));
        match output {
            Some(text) => {
                let count = text.chars().count();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.show_copy_feedback(count, cx);
            }
            None => {
                crate::notify::info(
                    self.config.language.text(
                        "No completed command output found yet.",
                        "暂未检测到已完成的命令输出（需 Shell Integration）。",
                    ),
                    window,
                    cx,
                );
            }
        }
    }

    pub fn is_search_open(&self) -> bool {
        self.search_open
    }

    pub fn step_search_public(&mut self, backwards: bool, cx: &mut Context<Self>) {
        self.step_search(backwards, cx);
    }

    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = false;
        self.search_position = None;
        self.search_error = None;
        self.search_dirty = false;
        self.search_input = None;
        self._search_sub = None;
        if let Some(view) = &self.terminal {
            view.update(cx, |view, cx| {
                view.terminal().clear_search_highlights();
                cx.notify();
            });
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Frees per-row CoreText shaped line caches and inactive overlay inputs
    /// when this terminal tab moves into the background.
    pub fn trim_ui_cache(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.terminal {
            view.update(cx, |view, _| view.trim_render_cache());
        }
        if !self.search_open {
            self.search_input = None;
            self._search_sub = None;
        }
    }

    fn refresh_search(&mut self, cx: &mut Context<Self>) {
        let Some(input) = &self.search_input else {
            return;
        };
        let query = input.read(cx).value().to_string();
        self.search_seq = self.search_seq.wrapping_add(1);
        let seq = self.search_seq;
        if query.is_empty() {
            self.search_dirty = false;
            self.run_search_now(&query, cx);
            return;
        }
        self.search_dirty = true;
        // Debounce search across deep scrollback so rapid typing never freezes
        // the UI thread on every keystroke.
        cx.spawn(async move |session, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let _ = session.update(cx, |this, cx| {
                if this.search_seq != seq || !this.search_open {
                    return;
                }
                this.run_search_now(&query, cx);
            });
        })
        .detach();
    }

    fn run_search_now(&mut self, query: &str, cx: &mut Context<Self>) {
        self.search_dirty = false;
        let options = SearchOptions {
            case_sensitive: self.search_case_sensitive,
            regex: self.search_regex,
        };
        let mut search_error = None;
        self.search_position = self.terminal.as_ref().and_then(|view| {
            view.update(cx, |view, cx| {
                let res = view.terminal().start_search_with_options(query, options);
                cx.notify();
                match res {
                    Ok(position) => position,
                    Err(err) => {
                        search_error = Some(err);
                        None
                    }
                }
            })
        });
        self.search_error = search_error;
        cx.notify();
    }

    fn toggle_search_case_sensitive(&mut self, cx: &mut Context<Self>) {
        self.search_case_sensitive = !self.search_case_sensitive;
        self.search_seq = self.search_seq.wrapping_add(1);
        let query = self
            .search_input
            .as_ref()
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default();
        self.run_search_now(&query, cx);
    }

    fn toggle_search_regex(&mut self, cx: &mut Context<Self>) {
        self.search_regex = !self.search_regex;
        self.search_seq = self.search_seq.wrapping_add(1);
        let query = self
            .search_input
            .as_ref()
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default();
        self.run_search_now(&query, cx);
    }

    fn step_search(&mut self, backwards: bool, cx: &mut Context<Self>) {
        if self.search_dirty {
            let query = self
                .search_input
                .as_ref()
                .map(|input| input.read(cx).value().to_string())
                .unwrap_or_default();
            self.search_seq = self.search_seq.wrapping_add(1);
            self.run_search_now(&query, cx);
            if !backwards || self.search_position.is_none() {
                return;
            }
        }
        if self.search_position.is_none() {
            return;
        }
        self.search_position = self.terminal.as_ref().and_then(|view| {
            view.update(cx, |view, cx| {
                let position = view.terminal().step_search_match(backwards);
                cx.notify();
                position
            })
        });
        cx.notify();
    }

    pub(super) fn render_search_bar(&self, colors: Colors, cx: &Context<Self>) -> Option<impl IntoElement> {
        if !self.search_open {
            return None;
        }
        let input = self.search_input.as_ref()?;
        let has_error = self.search_error.is_some();
        let count_text = if has_error {
            self.config.language.text("Invalid", "无效正则").to_owned()
        } else {
            self.search_position.map_or_else(
                || "0/0".to_owned(),
                |(index, count)| format!("{index}/{count}"),
            )
        };
        let search_toggle = |id: &'static str, label: &'static str, active: bool| {
            let mut pill = div()
                .id(id)
                .h(px(22.))
                .px(px(6.))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .cursor_pointer()
                .border_1();
            if active {
                pill = pill
                    .bg(colors.accent_soft())
                    .border_color(colors.accent_border())
                    .text_color(rgb(colors.accent));
            } else {
                pill = pill
                    .border_color(colors.hairline())
                    .text_color(rgb(colors.muted))
                    .hover(|s| s.bg(colors.hover_bg()).text_color(rgb(colors.foreground)));
            }
            pill.child(label)
        };
        Some(
            div()
                .key_context("TerminalSearch")
                .absolute()
                .top(px(8.))
                .right(px(10.))
                .px(px(8.))
                .py(px(6.))
                .rounded_xl()
                .bg(rgb(colors.panel))
                .border_1()
                .border_color(if has_error {
                    colors.danger_border()
                } else {
                    colors.hairline_strong()
                })
                .shadow_xl()
                .flex()
                .items_center()
                .gap(px(5.))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            this.close_search(window, cx);
                            cx.stop_propagation();
                        }
                        "f3" => {
                            this.step_search(event.keystroke.modifiers.shift, cx);
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }))
                .child(Icon::Search.render(px(13.5), colors.muted))
                .child(div().w(px(184.)).child(Input::new(input).small().text_xs()))
                .child(
                    search_toggle("search-case-sensitive", "Aa", self.search_case_sensitive)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_search_case_sensitive(cx);
                        })),
                )
                .child(
                    search_toggle("search-regex", ".*", self.search_regex).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.toggle_search_regex(cx);
                        },
                    )),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(if has_error {
                            colors.danger
                        } else {
                            colors.muted
                        }))
                        .min_w(px(30.))
                        .text_center()
                        .child(count_text),
                )
                .child(div().w(px(1.)).h(px(14.)).bg(colors.hairline()))
                .child(
                    Button::new("search-prev")
                        .ghost()
                        .xsmall()
                        .icon(Icon::ArrowUp)
                        .tooltip(
                            self.config
                                .language
                                .text("Previous match (⇧⌘G / Shift+Enter)", "上一个匹配（⇧⌘G / Shift+Enter）"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.step_search(true, cx))),
                )
                .child(
                    Button::new("search-next")
                        .ghost()
                        .xsmall()
                        .icon(Icon::ArrowDown)
                        .tooltip(
                            self.config
                                .language
                                .text("Next match (⌘G / Enter)", "下一个匹配（⌘G / Enter）"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.step_search(false, cx))),
                )
                .child(
                    Button::new("search-close")
                        .ghost()
                        .xsmall()
                        .icon(Icon::Close)
                        .tooltip(self.config.language.text("Close (Esc)", "关闭（Esc）"))
                        .on_click(cx.listener(|this, _, window, cx| this.close_search(window, cx))),
                ),
        )
    }


    fn confirm_pending_paste(
        &mut self,
        single_line: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.paste_needs_focus = false;
        let Some(raw) = self.pending_paste.take() else {
            return;
        };
        let payload = if single_line {
            raw.trim_end_matches(['\r', '\n'])
                .replace("\r\n", " ")
                .replace(['\r', '\n'], " ")
        } else {
            raw
        };
        if let Some(view) = &self.terminal {
            view.update(cx, |view, cx| view.paste_text_confirmed(&payload, cx));
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn cancel_pending_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_paste = None;
        self.paste_needs_focus = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn render_reconnect_banner(
        &self,
        colors: Colors,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let is_connecting = matches!(self.status, Some(TerminalStatus::Connecting(_)));
        let is_deferred = matches!(self.status, Some(TerminalStatus::DeferredConnect(_)));
        if !self.is_ssh() || self.connected || is_connecting || self.ssh_host.is_none() {
            return None;
        }
        let lang = self.config.language;
        let countdown = self.reconnect_countdown;
        let subtitle = if let Some(secs) = countdown {
            let attempt = (self.reconnect_attempt + 1).min(5);
            match lang {
                Language::English => {
                    format!("Connection lost — reconnecting in {secs}s (attempt {attempt}/5)")
                }
                Language::ChineseSimplified => {
                    format!("连接已断开 — {secs} 秒后自动重连（第 {attempt}/5 次）")
                }
            }
        } else if let Some(status) = &self.status {
            status.message(lang, true)
        } else {
            lang.text("SSH session disconnected.", "SSH 会话已断开。")
                .to_owned()
        };

        let mut bar = div()
            .id("ssh-reconnect-banner")
            .absolute()
            .bottom(px(12.))
            .left(px(12.))
            .right(px(12.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(10.))
            .bg(colors.popover_bg())
            .border_1()
            .border_color(if is_deferred {
                colors.accent_border()
            } else if countdown.is_some() {
                colors.warning_border()
            } else {
                colors.danger_border()
            })
            .shadow_xl()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(Icon::Refresh.render(
                        px(14.),
                        if is_deferred {
                            colors.accent
                        } else if countdown.is_some() {
                            colors.warning()
                        } else {
                            colors.danger
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(colors.foreground))
                            .child(subtitle),
                    ),
            )
            .child(
                Button::new("ssh-reconnect-now")
                    .primary()
                    .xsmall()
                    .icon(if is_deferred { Icon::Play } else { Icon::Refresh })
                    .label(if is_deferred {
                        lang.text("Connect", "连接")
                    } else if countdown.is_some() {
                        lang.text("Reconnect Now", "立即重连")
                    } else {
                        lang.text("Reconnect", "重新连接")
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.reconnect(window, cx);
                    })),
            );
        if countdown.is_some() {
            bar = bar.child(
                Button::new("ssh-reconnect-cancel")
                    .ghost()
                    .xsmall()
                    .label(lang.text("Cancel", "取消"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cancel_auto_reconnect(cx);
                    })),
            );
        }
        Some(bar)
    }

    pub(super) fn render_paste_confirm_modal(
        &self,
        text: &str,
        colors: Colors,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let lang = self.config.language;
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = normalized.split('\n').collect();
        let line_count = lines.len();
        let preview_lines: Vec<&str> = lines.iter().copied().take(5).collect();
        let mut preview = preview_lines.join("\n");
        if lines.len() > 5 {
            preview.push_str("\n…");
        }
        let header = match lang {
            Language::English => format!("Paste {line_count} lines into terminal?"),
            Language::ChineseSimplified => format!("确认向终端粘贴 {line_count} 行文本？"),
        };
        let warning = lang.text(
            "Multi-line text may execute commands immediately at your shell prompt.",
            "多行文本中的换行符可能会直接触发命令执行。",
        );

        div()
            .id("paste-confirm-backdrop")
            .absolute()
            .inset_0()
            .bg(colors.overlay_backdrop())
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("paste-confirm-card")
                    .track_focus(&self.paste_confirm_focus)
                    .w(px(460.))
                    .max_w(px(520.))
                    .p(px(14.))
                    .rounded(px(12.))
                    .bg(colors.popover_bg())
                    .border_1()
                    .border_color(colors.warning_border())
                    .shadow_xl()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        match event.keystroke.key.as_str() {
                            "enter" => {
                                this.confirm_pending_paste(false, window, cx);
                                cx.stop_propagation();
                            }
                            "escape" => {
                                this.cancel_pending_paste(window, cx);
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                    }))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.foreground))
                            .child(header),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(colors.secondary))
                            .child(warning),
                    )
                    .child(
                        div()
                            .p(px(8.))
                            .max_h(px(128.))
                            .overflow_hidden()
                            .rounded(px(8.))
                            .bg(rgb(colors.background))
                            .border_1()
                            .border_color(colors.hairline())
                            .text_size(px(11.5))
                            .font_family(self.config.font_family.clone())
                            .text_color(rgb(colors.foreground))
                            .child(preview),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::new("paste-confirm-cancel")
                                    .ghost()
                                    .small()
                                    .label(lang.text("Cancel", "取消"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.cancel_pending_paste(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("paste-confirm-single")
                                    .outline()
                                    .small()
                                    .label(lang.text("Paste as Single Line", "单行粘贴"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_pending_paste(true, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("paste-confirm-ok")
                                    .primary()
                                    .small()
                                    .label(lang.text("Paste", "确认粘贴"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_pending_paste(false, window, cx);
                                    })),
                            ),
                    ),
            )
    }
}
