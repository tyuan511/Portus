
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, ScrollWheelEvent,
    StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle, Window, rgba,
    uniform_list,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    div, px, rgb, transparent_black,
};

use super::types::{DockerLogsState, append_docker_logs_chunk};
use super::Workspace;
use crate::icons::Icon;
use crate::theme::Colors;

impl Workspace {
    pub(super) fn open_docker_logs(
        &mut self,
        host_name: String,
        container_name: String,
        container_running: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.active_terminal() else {
            return;
        };
        let placeholder = self.language.text("Filter logs…", "过滤日志…");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let _search_sub = cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().trim().to_lowercase();
                if let Some(st) = this.docker_logs.as_mut()
                    && st.cached_query != query
                {
                    st.rebuild_line_cache(&query);
                    cx.notify();
                }
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);

        self.docker_logs = Some(DockerLogsState {
            session,
            host_name,
            container_name,
            container_running,
            tail: 500,
            timestamps: false,
            live: container_running,
            follow: true,
            scroll: UniformListScrollHandle::new(),
            stream_task: None,
            loading: true,
            error: None,
            logs: String::new(),
            total_lines: 0,
            cached_lines: Vec::new(),
            cached_query: String::new(),
            search,
            _search_sub,
            request_seq: 0,
            focus,
        });
        if container_running {
            self.start_docker_logs_stream(window, cx);
        } else {
            self.refresh_docker_logs(window, cx);
        }
    }

    pub(super) fn refresh_docker_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.docker_logs.as_mut() else {
            return;
        };
        state.request_seq = state.request_seq.wrapping_add(1);
        let seq = state.request_seq;
        state.loading = true;
        state.error = None;
        let container = state.container_name.clone();
        let tail = state.tail;
        let timestamps = state.timestamps;
        let rx = state
            .session
            .read(cx)
            .fetch_docker_logs(container, tail, timestamps);

        let Some(rx) = rx else {
            state.loading = false;
            state.error = Some(
                self.language
                    .text(
                        "Docker logs are only available on active SSH sessions.",
                        "仅在活跃的 SSH 会话中支持查看容器日志。",
                    )
                    .into(),
            );
            cx.notify();
            return;
        };

        cx.spawn_in(window, async move |ws, cx| {
            let timeout = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(20));
            let result = tokio::select! {
                biased;
                reply = rx => reply.unwrap_or_else(|_| {
                    Err("SSH session closed while fetching logs.".to_owned())
                }),
                _ = timeout => Err("Timed out fetching Docker logs.".to_owned()),
            };
            let _ = ws.update(cx, |this, cx| {
                let Some(state) = this.docker_logs.as_mut() else {
                    return;
                };
                if state.request_seq != seq {
                    return;
                }
                state.loading = false;
                match result {
                    Ok(logs) => {
                        state.logs = logs;
                        state.error = None;
                        let query = state.cached_query.clone();
                        state.rebuild_line_cache(&query);
                        if state.follow {
                            state.scroll_to_bottom();
                        }
                    }
                    Err(err) => {
                        state.error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_docker_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.docker_logs = None;
        if let Some(term) = self.active_terminal() {
            let handle = term.read(cx).focus_handle();
            handle.focus(window, cx);
        }
        crate::platform::reclaim_malloc_memory();
        cx.notify();
    }

    /// Starts streaming live logs with `docker logs --follow`. The previous
    /// stream (if any) is canceled and the server side channel is closed once
    /// the dropped receiver is noticed.
    pub(super) fn start_docker_logs_stream(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.docker_logs.as_mut() else {
            return;
        };
        state.stream_task = None;
        state.request_seq = state.request_seq.wrapping_add(1);
        let seq = state.request_seq;
        state.loading = true;
        state.error = None;
        let container = state.container_name.clone();
        let tail = state.tail;
        let timestamps = state.timestamps;
        let Some(rx) = state
            .session
            .read(cx)
            .stream_docker_logs(container, tail, timestamps)
        else {
            state.loading = false;
            state.error = Some(
                self.language
                    .text(
                        "Docker logs are only available on active SSH sessions.",
                        "仅在活跃的 SSH 会话中支持查看容器日志。",
                    )
                    .into(),
            );
            cx.notify();
            return;
        };

        state.stream_task = Some(cx.spawn_in(window, async move |ws, cx| {
            let mut rx = rx;
            let mut attempts = 0u32;
            loop {
                while let Some(chunk) = rx.recv().await {
                    match chunk {
                        Ok(mut text) => {
                            // Drain any already-queued chunks before notifying GPUI,
                            // coalescing rapid log bursts into a single UI update.
                            let mut stream_err: Option<String> = None;
                            while let Ok(next) = rx.try_recv() {
                                match next {
                                    Ok(more) => text.push_str(&more),
                                    Err(err) => {
                                        stream_err = Some(err);
                                        break;
                                    }
                                }
                            }
                            if !text.is_empty() {
                                let keep_going = ws
                                    .update(cx, |this, cx| {
                                        let Some(st) = this.docker_logs.as_mut() else {
                                            return false;
                                        };
                                        if st.request_seq != seq {
                                            return false;
                                        }
                                        append_docker_logs_chunk(&mut st.logs, &text);
                                        let query = st.cached_query.clone();
                                        st.rebuild_line_cache(&query);
                                        st.loading = false;
                                        st.error = None;
                                        if st.follow {
                                            st.scroll_to_bottom();
                                        }
                                        cx.notify();
                                        true
                                    })
                                    .unwrap_or(false);
                                if !keep_going {
                                    return;
                                }
                            }
                            if let Some(err) = stream_err {
                                let _ = ws.update(cx, |this, cx| {
                                    let Some(st) = this.docker_logs.as_mut() else {
                                        return;
                                    };
                                    if st.request_seq != seq {
                                        return;
                                    }
                                    st.loading = false;
                                    st.error = Some(err);
                                    cx.notify();
                                });
                                return;
                            }
                            // Cap live log re-render rate to ~25 Hz during floods.
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(40))
                                .await;
                        }
                        Err(err) => {
                            let _ = ws.update(cx, |this, cx| {
                                let Some(st) = this.docker_logs.as_mut() else {
                                    return;
                                };
                                if st.request_seq != seq {
                                    return;
                                }
                                st.loading = false;
                                st.error = Some(err);
                                cx.notify();
                            });
                            return;
                        }
                    }
                }

                // Stream ended without an error: the container may have
                // stopped or the connection dropped. Retry a few times so a
                // quick container restart keeps the view live.
                attempts += 1;
                let reconnect = ws
                    .update(cx, |this, cx| {
                        let Some(st) = this.docker_logs.as_mut() else {
                            return false;
                        };
                        if st.request_seq != seq || !st.live {
                            return false;
                        }
                        if attempts > 3 {
                            st.loading = false;
                            st.error = Some(
                                this.language
                                    .text(
                                        "Live stream ended. Refresh to reconnect.",
                                        "实时流已结束，点击刷新重新连接。",
                                    )
                                    .into(),
                            );
                            cx.notify();
                            return false;
                        }
                        st.loading = true;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !reconnect {
                    return;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
                let next = ws
                    .update(cx, |this, cx| {
                        let st = this.docker_logs.as_mut()?;
                        if st.request_seq != seq || !st.live {
                            return None;
                        }
                        // The stream re-prints the whole tail; drop the old
                        // buffer to avoid duplicated lines.
                        st.logs.clear();
                        st.cached_lines.clear();
                        st.total_lines = 0;
                        st.session.read(cx).stream_docker_logs(
                            st.container_name.clone(),
                            st.tail,
                            st.timestamps,
                        )
                    })
                    .ok()
                    .flatten();
                let Some(next_rx) = next else {
                    return;
                };
                rx = next_rx;
            }
        }));
        cx.notify();
    }

    pub(super) fn set_docker_logs_live(&mut self, live: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(st) = self.docker_logs.as_mut() else {
            return;
        };
        if st.live == live || (live && !st.container_running) {
            return;
        }
        st.live = live;
        if live {
            st.logs.clear();
            st.cached_lines.clear();
            st.total_lines = 0;
            st.error = None;
            self.start_docker_logs_stream(window, cx);
        } else {
            // Cancel the stream; `refresh_docker_logs` also invalidates any
            // stale stream task through the request sequence.
            st.stream_task = None;
            st.loading = false;
            self.refresh_docker_logs(window, cx);
        }
    }


    pub(super) fn render_docker_logs_modal(
        &self,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let state = self.docker_logs.as_ref()?;
        let language = self.language;
        let dot_color = if state.container_running {
            colors.success
        } else {
            colors.muted
        };
        let total_lines = state.total_lines;
        let shown_lines = state.cached_lines.len();

        let tail_btn = |tail: usize| {
            let active = state.tail == tail;
            div()
                .id(("dk-log-tail", tail))
                .px(px(7.))
                .py(px(3.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_size(px(11.))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .bg(if active {
                    colors.surface_active_glass()
                } else {
                    transparent_black().into()
                })
                .text_color(rgb(if active {
                    colors.foreground
                } else {
                    colors.secondary
                }))
                .hover(|s| s.bg(colors.surface_hover_glass()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(st) = this.docker_logs.as_mut()
                        && st.tail != tail
                    {
                        st.tail = tail;
                        if st.live {
                            this.start_docker_logs_stream(window, cx);
                        } else {
                            this.refresh_docker_logs(window, cx);
                        }
                    }
                }))
                .child(format!("{tail}"))
        };

        let ts_active = state.timestamps;
        let live = state.live;
        let can_live = state.container_running;
        let modal = div()
            .id("docker-logs-modal")
            .track_focus(&state.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_docker_logs(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(860.))
            .max_w(gpui_kit::relative(0.88))
            .h(px(580.))
            .max_h(gpui_kit::relative(0.84))
            .rounded(px(12.))
            .bg(colors.popover_bg())
            .border_1()
            .border_color(colors.hairline_strong())
            .shadow_lg()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .h(px(42.))
                    .px(px(14.))
                    .border_b_1()
                    .border_color(colors.hairline())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(crate::file_icons::FileIconKind::Docker.render(px(15.)))
                            .child(
                                div()
                                    .size(px(7.))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(rgb(dot_color)),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(colors.foreground))
                                    .truncate()
                                    .child(state.container_name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(colors.muted))
                                    .truncate()
                                    .child(format!("· {}", state.host_name)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .p(px(2.))
                                    .rounded(px(6.))
                                    .bg(colors.surface_glass())
                                    .border_1()
                                    .border_color(colors.hairline())
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .child(tail_btn(100))
                                    .child(tail_btn(500))
                                    .child(tail_btn(2000)),
                            )
                            .child(
                                div()
                                    .id("dk-log-timestamps")
                                    .px(px(8.))
                                    .py(px(4.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(if ts_active {
                                        colors.accent_soft()
                                    } else {
                                        colors.hairline()
                                    })
                                    .bg(if ts_active {
                                        colors.accent_soft()
                                    } else {
                                        colors.surface_glass()
                                    })
                                    .text_size(px(11.))
                                    .text_color(rgb(if ts_active {
                                        colors.accent
                                    } else {
                                        colors.secondary
                                    }))
                                    .hover(|s| s.bg(colors.surface_hover_glass()))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(st) = this.docker_logs.as_mut() {
                                            st.timestamps = !st.timestamps;
                                            if st.live {
                                                this.start_docker_logs_stream(window, cx);
                                            } else {
                                                this.refresh_docker_logs(window, cx);
                                            }
                                        }
                                    }))
                                    .child(language.text("Timestamps", "时间戳")),
                            )
                            .child({
                                let mut chip = div()
                                    .id("dk-log-live")
                                    .px(px(8.))
                                    .py(px(4.))
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(if live && can_live {
                                        colors.accent_soft()
                                    } else {
                                        colors.hairline()
                                    })
                                    .bg(if live && can_live {
                                        colors.accent_soft()
                                    } else {
                                        colors.surface_glass()
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(11.))
                                    .text_color(rgb(if live && can_live {
                                        colors.accent
                                    } else {
                                        colors.muted
                                    }));
                                if can_live {
                                    chip = chip
                                        .cursor_pointer()
                                        .hover(|s| s.bg(colors.surface_hover_glass()));
                                }
                                chip.on_click(cx.listener(|this, _, window, cx| {
                                        let live = this
                                            .docker_logs
                                            .as_ref()
                                            .is_some_and(|st| st.live && st.container_running);
                                        this.set_docker_logs_live(!live, window, cx);
                                    }))
                                    .child(
                                        div()
                                            .size(px(6.))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(rgb(if live && can_live {
                                                colors.success
                                            } else {
                                                colors.muted
                                            })),
                                    )
                                    .child(language.text("Live", "实时"))
                            })
                            .child(
                                div()
                                    .id("dk-log-follow")
                                    .px(px(8.))
                                    .py(px(4.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(if state.follow {
                                        colors.accent_soft()
                                    } else {
                                        colors.hairline()
                                    })
                                    .bg(if state.follow {
                                        colors.accent_soft()
                                    } else {
                                        colors.surface_glass()
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(11.))
                                    .text_color(rgb(if state.follow {
                                        colors.accent
                                    } else {
                                        colors.secondary
                                    }))
                                    .hover(|s| s.bg(colors.surface_hover_glass()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(st) = this.docker_logs.as_mut() {
                                            st.follow = !st.follow;
                                            if st.follow {
                                                st.scroll_to_bottom();
                                            }
                                            cx.notify();
                                        }
                                    }))
                                    .child(Icon::ArrowDown.render(
                                        px(12.),
                                        if state.follow {
                                            colors.accent
                                        } else {
                                            colors.secondary
                                        },
                                    ))
                                    .child(language.text("Follow", "跟随")),
                            )
                            .child(
                                Button::new("dk-log-refresh")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::Refresh)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let live =
                                            this.docker_logs.as_ref().is_some_and(|st| st.live);
                                        if live {
                                            this.start_docker_logs_stream(window, cx);
                                        } else {
                                            this.refresh_docker_logs(window, cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new("dk-log-copy")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::Copy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(st) = this.docker_logs.as_ref()
                                            && !st.logs.is_empty()
                                        {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                st.logs.clone(),
                                            ));
                                            crate::notify::success(
                                                language.text(
                                                    "Copied container logs",
                                                    "已复制容器日志",
                                                ),
                                                window,
                                                cx,
                                            );
                                        }
                                    })),
                            )
                            .child(
                                Button::new("dk-log-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::Close)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_docker_logs(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(colors.hairline())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&state.search).xsmall()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(colors.muted))
                            .flex_shrink_0()
                            .child(if state.loading {
                                language.text("Loading…", "加载中…").to_owned()
                            } else if state.cached_query.is_empty() {
                                format!("{total_lines} {}", language.text("lines", "行"))
                            } else {
                                format!(
                                    "{shown_lines} / {total_lines} {}",
                                    language.text("lines", "行")
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .id("docker-logs-body")
                    .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                        let Some(st) = this.docker_logs.as_mut() else {
                            return;
                        };
                        let dy = event.delta.pixel_delta(px(18.)).y;
                        if dy < px(0.) {
                            // Scrolling up toward older logs: release follow.
                            if st.follow {
                                st.follow = false;
                                cx.notify();
                            }
                        }
                    }))
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .p(px(12.))
                    .font_family(self.font_family.clone())
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .children(state.loading.then(|| {
                        div()
                            .py(px(40.))
                            .text_center()
                            .text_size(px(12.))
                            .text_color(rgb(colors.muted))
                            .child(if live {
                                language
                                    .text(
                                        "Connecting to live logs…",
                                        "正在连接实时日志…",
                                    )
                                    .to_owned()
                            } else {
                                language
                                    .text("Fetching container logs…", "正在获取容器日志…")
                                    .to_owned()
                            })
                    }))
                    .children((!state.loading && state.error.is_some()).then(|| {
                        let err = state.error.clone().unwrap_or_default();
                        div()
                            .py(px(36.))
                            .px(px(20.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(colors.danger))
                                    .child(err),
                            )
                            .child(
                                Button::new("dk-log-retry")
                                    .secondary()
                                    .xsmall()
                                    .h(px(24.))
                                    .px(px(8.))
                                    .icon(Icon::Refresh)
                                    .label(language.text("Retry", "重试"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let live =
                                            this.docker_logs.as_ref().is_some_and(|st| st.live);
                                        if live {
                                            this.start_docker_logs_stream(window, cx);
                                        } else {
                                            this.refresh_docker_logs(window, cx);
                                        }
                                    })),
                            )
                    }))
                    .children(
                        (!state.loading && state.error.is_none() && shown_lines == 0).then(
                            || {
                                div()
                                    .py(px(40.))
                                    .text_center()
                                    .text_size(px(12.))
                                    .text_color(rgb(colors.muted))
                                    .child(if total_lines == 0 {
                                        language.text("No log output", "暂无日志输出")
                                    } else {
                                        language.text("No matching log lines", "没有匹配的日志行")
                                    })
                            },
                        ),
                    )
                    .children(
                        (!state.loading && state.error.is_none() && shown_lines > 0).then(|| {
                            uniform_list(
                                "docker-logs-virtual-list",
                                shown_lines,
                                cx.processor(move |this, range: std::ops::Range<usize>, _, _| {
                                    let Some(st) = this.docker_logs.as_ref() else {
                                        return Vec::new();
                                    };
                                    range
                                        .filter_map(|ix| st.cached_lines.get(ix))
                                        .map(|(line_no, line, severity)| {
                                            let line_color = match severity {
                                                2 => colors.danger,
                                                1 => colors.warning(),
                                                _ => colors.foreground,
                                            };
                                            div()
                                                .h(px(20.))
                                                .flex()
                                                .items_center()
                                                .gap(px(10.))
                                                .px(px(4.))
                                                .rounded(px(3.))
                                                .overflow_hidden()
                                                .hover(|s| s.bg(colors.surface_hover_glass()))
                                                .child(
                                                    div()
                                                        .w(px(38.))
                                                        .flex_shrink_0()
                                                        .text_right()
                                                        .text_size(px(10.5))
                                                        .text_color(rgb(colors.muted))
                                                        .child(format!("{line_no}")),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_color(rgb(line_color))
                                                        .child(line.clone()),
                                                )
                                        })
                                        .collect()
                                }),
                            )
                            .track_scroll(&state.scroll)
                            .flex_1()
                            .size_full()
                        }),
                    ),
            );

        Some(
            div()
                .id("docker-logs-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .bg(rgba(0x00000078))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                    this.close_docker_logs(window, cx);
                }))
                .child(modal),
        )
    }
}
