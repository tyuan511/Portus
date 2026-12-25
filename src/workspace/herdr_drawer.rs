use std::path::PathBuf;

use gpui_kit::{
    AppContext as _, ClipboardItem, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    div, px, rgb,
};

use super::Workspace;
use crate::herdr::HerdrAgentStatus;
use crate::icons::Icon;
use crate::settings::Language;
use crate::theme::Colors;

const AGENT_KINDS: [&str; 4] = ["claude", "codex", "gemini", "opencode"];

impl Workspace {
    pub(super) fn open_herdr_attach_tab(
        &mut self,
        target: Option<String>,
        cwd: Option<PathBuf>,
        label: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (bin, args) = self.herdr.attach_command(target.as_deref());
        let title = label
            .filter(|s| !s.trim().is_empty())
            .or_else(|| target.map(|t| format!("herdr · {t}")))
            .unwrap_or_else(|| "Herdr".to_owned());
        self.open_local_command_tab(&bin, &args, cwd, Some(title), window, cx);
    }

    pub(super) fn launch_herdr_agent_in_cwd(
        &mut self,
        agent_kind: String,
        cwd_override: Option<PathBuf>,
        label_override: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cwd = cwd_override
            .or_else(|| {
                self.active_terminal().and_then(|t| {
                    let term = t.read(cx);
                    if term.is_ssh() {
                        None
                    } else {
                        term.cwd().map(PathBuf::from)
                    }
                })
            })
            .or_else(|| self.last_local_cwd.clone())
            .or_else(|| std::env::current_dir().ok())
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        let cwd_str = cwd.to_string_lossy().into_owned();
        let label = label_override.unwrap_or_else(|| {
            cwd.file_name()
                .and_then(|n| n.to_str())
                .map(|n| format!("{n}-{agent_kind}"))
                .unwrap_or_else(|| agent_kind.clone())
        });
        let herdr = std::sync::Arc::clone(&self.herdr);
        let lang = self.language;
        let kind_for_bg = agent_kind.clone();
        let label_for_bg = label.clone();

        cx.spawn_in(window, async move |ws, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    herdr.launch_workspace_and_agent(
                        &cwd_str,
                        Some(&label_for_bg),
                        Some(&kind_for_bg),
                    )
                })
                .await;
            let _ = cx.update(|window, cx| {
                let _ = ws.update(cx, |this, cx| match result {
                    Ok(pane_id) => {
                        this.open_herdr_attach_tab(pane_id, Some(cwd), Some(label), window, cx);
                    }
                    Err(err) => {
                        let msg = match lang {
                            Language::English => format!("Herdr launch failed: {err}"),
                            Language::ChineseSimplified => format!("Herdr 启动失败：{err}"),
                        };
                        crate::notify::error(msg, window, cx);
                    }
                });
            });
        })
        .detach();
    }

    pub(super) fn send_herdr_prompt(
        &mut self,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self
            .herdr_prompt_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        if text.is_empty() {
            return;
        }
        if let Some(input) = &self.herdr_prompt_input {
            input.update(cx, |i, cx| i.set_value("", window, cx));
        }
        self.herdr_prompt_target = None;
        let herdr = std::sync::Arc::clone(&self.herdr);
        let lang = self.language;
        cx.spawn_in(window, async move |ws, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let out = herdr.client().prompt_agent(&target, &text);
                    herdr.request_refresh();
                    out
                })
                .await;
            let _ = cx.update(|window, cx| {
                let _ = ws.update(cx, |_, cx| {
                    match res {
                        Ok(_) => crate::notify::success(
                            lang.text("Prompt sent to Herdr agent.", "已发送指令给 Herdr Agent。"),
                            window,
                            cx,
                        ),
                        Err(err) => crate::notify::error(err, window, cx),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub(super) fn herdr_drawer(
        &mut self,
        colors: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let language = self.language;
        let snap = self.herdr.snapshot();
        let active_is_ssh = self
            .active_terminal()
            .is_some_and(|t| t.read(cx).is_ssh());
        let remote_herdr_sessions: Vec<String> = self
            .active_terminal()
            .and_then(|t| t.read(cx).telemetry())
            .map(|t| t.herdr_sessions.clone())
            .unwrap_or_default();

        if self.herdr_prompt_input.is_none() {
            let placeholder = language.text("Send prompt or reply…", "发送指令或回复…");
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            let sub = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. })
                    && let Some(target) = this.herdr_prompt_target.clone()
                {
                    this.send_herdr_prompt(target, window, cx);
                }
            });
            self.herdr_prompt_input = Some(input);
            self._herdr_prompt_sub = Some(sub);
        }

        let status_dot = if snap.connected {
            colors.success
        } else {
            colors.muted
        };
        let status_text = if snap.connected {
            match snap.version.as_deref() {
                Some(ver) => format!("Herdr v{ver}"),
                None => language.text("Herdr Connected", "Herdr 已连接").into(),
            }
        } else if snap.binary_path.is_some() {
            language
                .text("Herdr daemon offline", "Herdr 守护进程未运行")
                .into()
        } else {
            language.text("Herdr not installed", "未检测到 Herdr").into()
        };

        let selected_kind = {
            let saved = self.settings.read(cx).current.default_agent_cli.trim().to_owned();
            if saved.is_empty() {
                "claude".to_owned()
            } else {
                saved
            }
        };

        let mut content = div()
            .flex_1()
            .min_h_0()
            .id("herdr-drawer-scroll")
            .overflow_y_scroll()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(10.));

        // Connection header card
        content = content.child(
            div()
                .p(px(10.))
                .rounded(px(10.))
                .bg(colors.surface_glass())
                .border_1()
                .border_color(colors.hairline())
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .min_w_0()
                                .child(
                                    div()
                                        .size(px(7.))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(rgb(status_dot)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(colors.foreground))
                                        .truncate()
                                        .child(status_text),
                                ),
                        )
                        .child(
                            Button::new("herdr-refresh")
                                .ghost()
                                .xsmall()
                                .icon(Icon::Refresh)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.herdr.request_refresh();
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(colors.muted))
                        .truncate()
                        .child(snap.socket_path.display().to_string()),
                )
                .children((!snap.connected).then(|| {
                    let install_cmd = "cargo install --git https://github.com/herdrdev/herdr herdr";
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .children(snap.binary_path.is_some().then(|| {
                            Button::new("herdr-start-attach")
                                .primary()
                                .xsmall()
                                .icon(Icon::Play)
                                .label(language.text("Start Herdr", "启动 Herdr"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_herdr_attach_tab(None, None, Some("Herdr".into()), window, cx);
                                }))
                        }))
                        .children(snap.binary_path.is_none().then(|| {
                            Button::new("herdr-copy-install")
                                .outline()
                                .xsmall()
                                .icon(Icon::Copy)
                                .label(language.text("Copy Install Cmd", "复制安装命令"))
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        install_cmd.to_owned(),
                                    ));
                                    crate::notify::success(
                                        language.text(
                                            "Copied Herdr install command.",
                                            "已复制 Herdr 安装命令。",
                                        ),
                                        window,
                                        cx,
                                    );
                                }))
                        }))
                })),
        );

        // Remote SSH Herdr discovery banner
        if active_is_ssh && !remote_herdr_sessions.is_empty() {
            content = content.child(
                div()
                    .p(px(10.))
                    .rounded(px(10.))
                    .bg(colors.accent_soft())
                    .border_1()
                    .border_color(colors.accent_border())
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.foreground))
                            .child(language.text(
                                "Remote Herdr Detected",
                                "检测到远端主机运行着 Herdr",
                            )),
                    )
                    .children(remote_herdr_sessions.into_iter().enumerate().map(|(i, sess)| {
                        let cmd = if sess == "default" {
                            "herdr\n".to_owned()
                        } else {
                            format!("herdr session attach {}\n", shell_words::quote(&sess))
                        };
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.secondary))
                                    .truncate()
                                    .child(sess),
                            )
                            .child(
                                Button::new(("remote-herdr-attach", i))
                                    .primary()
                                    .xsmall()
                                    .label(language.text("Attach", "接管"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(term) = this.active_terminal() {
                                            term.update(cx, |t, cx| {
                                                t.send_bytes(cmd.as_bytes(), cx);
                                                t.focus_handle().focus(window, cx);
                                            });
                                        }
                                    })),
                            )
                    })),
            );
        }

        // Quick launch managed agent via Herdr
        if snap.connected {
            content = content.child(
                div()
                    .p(px(10.))
                    .rounded(px(10.))
                    .bg(colors.surface_glass())
                    .border_1()
                    .border_color(colors.hairline())
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.secondary))
                            .child(language.text("Launch Managed Agent", "通过 Herdr 启动 Agent")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(5.))
                            .children(AGENT_KINDS.into_iter().enumerate().map(|(ki, kind)| {
                                let is_default = kind == selected_kind;
                                let kind_owned = kind.to_owned();
                                let btn = Button::new(("herdr-launch-kind", ki))
                                    .xsmall()
                                    .label(kind);
                                let btn = if is_default {
                                    btn.primary()
                                } else {
                                    btn.outline()
                                };
                                btn.on_click(cx.listener(move |this, _, window, cx| {
                                    this.launch_herdr_agent_in_cwd(
                                        kind_owned.clone(),
                                        None,
                                        None,
                                        window,
                                        cx,
                                    );
                                }))
                            })),
                    ),
            );
        }

        // Active agents list
        if snap.connected && snap.agents.is_empty() {
            content = content.child(
                div()
                    .py(px(22.))
                    .text_center()
                    .text_size(px(11.5))
                    .text_color(rgb(colors.muted))
                    .child(language.text(
                        "No active Herdr agents yet. Launch one above or start an agent in Herdr.",
                        "暂无活跃的 Herdr Agent。可在上方一键启动或在 Herdr 中运行。",
                    )),
            );
        }

        for (idx, agent) in snap.agents.iter().enumerate() {
            let status = agent.agent_status;
            let badge_color = match status {
                HerdrAgentStatus::Blocked => colors.danger,
                HerdrAgentStatus::Working => colors.success,
                HerdrAgentStatus::Done => colors.accent,
                HerdrAgentStatus::Idle | HerdrAgentStatus::Unknown => colors.muted,
            };
            let target = agent.target_ref();
            let target_attach = target.clone();
            let target_prompt = target.clone();
            let target_close = target.clone();
            let display_name = agent.display_name();
            let kind_label = agent.kind_label();
            let cwd_display = agent.effective_cwd().unwrap_or("").to_owned();
            let cwd_attach = agent.effective_cwd().map(PathBuf::from);
            let label_attach = Some(display_name.clone());
            let prompting_this = self.herdr_prompt_target.as_deref() == Some(target.as_str());

            let mut card = div()
                .p(px(9.))
                .rounded(px(9.))
                .bg(colors.surface_glass())
                .border_1()
                .border_color(if status == HerdrAgentStatus::Blocked {
                    rgb(colors.danger).alpha(0.55)
                } else {
                    colors.hairline()
                })
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .size(px(7.))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(rgb(badge_color)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(colors.foreground))
                                        .truncate()
                                        .child(display_name),
                                ),
                        )
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(1.5))
                                .rounded(px(5.))
                                .bg(rgb(badge_color).alpha(0.16))
                                .text_size(px(10.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(badge_color))
                                .flex_shrink_0()
                                .child(status.label(language)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(rgb(colors.muted))
                        .truncate()
                        .child(if cwd_display.is_empty() {
                            format!("{kind_label} · {target}")
                        } else {
                            format!("{kind_label} · {cwd_display}")
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            Button::new(("herdr-attach", idx))
                                .primary()
                                .xsmall()
                                .icon(Icon::Terminal)
                                .label(language.text("Attach", "接管"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_herdr_attach_tab(
                                        Some(target_attach.clone()),
                                        cwd_attach.clone(),
                                        label_attach.clone(),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new(("herdr-prompt-toggle", idx))
                                .ghost()
                                .xsmall()
                                .icon(Icon::Code)
                                .label(language.text("Prompt", "发指令"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if this.herdr_prompt_target.as_deref()
                                        == Some(target_prompt.as_str())
                                    {
                                        this.herdr_prompt_target = None;
                                    } else {
                                        this.herdr_prompt_target = Some(target_prompt.clone());
                                        if let Some(input) = &this.herdr_prompt_input {
                                            input.update(cx, |i, cx| i.focus(window, cx));
                                        }
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new(("herdr-close-pane", idx))
                                .ghost()
                                .xsmall()
                                .icon(Icon::Close)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let herdr = std::sync::Arc::clone(&this.herdr);
                                    let pid = target_close.clone();
                                    cx.spawn_in(window, async move |ws, cx| {
                                        let res = cx
                                            .background_executor()
                                            .spawn(async move {
                                                let r = herdr.client().close_pane(&pid);
                                                herdr.request_refresh();
                                                r
                                            })
                                            .await;
                                        let _ = cx.update(|window, cx| {
                                            let _ = ws.update(cx, |_, cx| {
                                                if let Err(err) = res {
                                                    crate::notify::error(err, window, cx);
                                                }
                                                cx.notify();
                                            });
                                        });
                                    })
                                    .detach();
                                })),
                        ),
                );

            if prompting_this
                && let Some(input) = &self.herdr_prompt_input
            {
                let send_target = target.clone();
                card = card.child(
                    div()
                        .pt(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(div().flex_1().min_w_0().child(Input::new(input).xsmall()))
                        .child(
                            Button::new(("herdr-prompt-send", idx))
                                .primary()
                                .xsmall()
                                .label(language.text("Send", "发送"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.send_herdr_prompt(send_target.clone(), window, cx);
                                })),
                        ),
                );
            }

            content = content.child(card);
        }

        div().size_full().flex().flex_col().child(content)
    }
}
