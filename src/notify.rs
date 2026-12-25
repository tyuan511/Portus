use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use gpui_kit::{
    App, AppContext as _, Focusable as _, FontWeight, IntoElement, ParentElement as _,
    SharedString, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
        notification::{Notification, NotificationType},
    },
    div, px,
};
use tokio::sync::oneshot;

use crate::icons::Icon;
use crate::mcp::McpPendingApprovalView;
use crate::settings::Language;
use crate::ssh::{SshPrompt, SshPromptKind};

struct SshPromptNotification;
struct McpApprovalNotification;
struct TransientToast;
struct UpdateNotification;

static NEXT_PROMPT_ID: AtomicU64 = AtomicU64::new(1);

pub fn info(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::info(message).id::<TransientToast>(), cx);
}

pub fn success(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::success(message).id::<TransientToast>(), cx);
}

#[allow(dead_code)]
pub fn warning(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::warning(message).id::<TransientToast>(), cx);
}

pub fn error(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(message), cx);
}

pub fn error_action(
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    action_label: impl Into<SharedString>,
    action_icon: Option<Icon>,
    on_action: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let message = message.into();
    let action_label = action_label.into();
    let on_action = Rc::new(on_action);
    let note = Notification::new()
        .with_type(NotificationType::Error)
        .title(title)
        .autohide(false)
        .content(move |_, _, cx| {
            let on_action = on_action.clone();
            let mut btn = Button::new("error-notification-action")
                .primary()
                .xsmall()
                .h(px(24.))
                .px(px(8.))
                .label(action_label.clone())
                .on_click(cx.listener(move |note, _, window, cx| {
                    on_action(window, cx);
                    note.dismiss(window, cx);
                }));
            if let Some(icon) = action_icon {
                btn = btn.icon(icon);
            }
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .pt(px(4.))
                .w_full()
                .child(div().w_full().text_size(px(12.)).child(message.clone()))
                .child(div().flex().items_center().justify_end().child(btn))
                .into_any_element()
        });
    window.push_notification(note, cx);
}

pub fn update_action(
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    action_label: impl Into<SharedString>,
    on_action: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let message = message.into();
    let action_label = action_label.into();
    let on_action = Rc::new(on_action);
    let note = Notification::new()
        .with_type(NotificationType::Info)
        .id::<UpdateNotification>()
        .title(title)
        .autohide(false)
        .content(move |_, _, cx| {
            let on_action = on_action.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .pt(px(4.))
                .w_full()
                .child(div().w_full().text_size(px(12.)).child(message.clone()))
                .child(
                    div().flex().items_center().justify_end().child(
                        Button::new("update-notification-action")
                            .primary()
                            .xsmall()
                            .h(px(24.))
                            .px(px(8.))
                            .label(action_label.clone())
                            .on_click(cx.listener(move |note, _, window, cx| {
                                on_action(window, cx);
                                note.dismiss(window, cx);
                            })),
                    ),
                )
                .into_any_element()
        });
    window.push_notification(note, cx);
}

pub fn confirm(
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    confirm_label: impl Into<SharedString>,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let message = message.into();
    let confirm_label = confirm_label.into();
    let on_confirm = Rc::new(on_confirm);
    let note = Notification::new()
        .with_type(NotificationType::Warning)
        .title(title)
        .autohide(false)
        .content(move |_, _, cx| {
            let on_confirm = on_confirm.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .pt(px(4.))
                .w_full()
                .child(div().w_full().text_size(px(12.)).child(message.clone()))
                .child(
                    div().flex().items_center().justify_end().child(
                        Button::new("confirm-notification-action")
                            .danger()
                            .xsmall()
                            .h(px(24.))
                            .px(px(8.))
                            .label(confirm_label.clone())
                            .on_click(cx.listener(move |note, _, window, cx| {
                                on_confirm(window, cx);
                                note.dismiss(window, cx);
                            })),
                    ),
                )
                .into_any_element()
        });
    window.push_notification(note, cx);
}

pub fn push_ssh_prompt(
    prompt: SshPrompt,
    language: Language,
    window: &mut Window,
    cx: &mut App,
) -> Option<Subscription> {
    let prompt_id = NEXT_PROMPT_ID.fetch_add(1, Ordering::Relaxed);
    let reply: Rc<RefCell<Option<oneshot::Sender<Option<String>>>>> =
        Rc::new(RefCell::new(Some(prompt.reply)));

    let (title, detail, placeholder, masked) = match &prompt.kind {
        SshPromptKind::Password { endpoint } => (
            language.text("Password Required", "需要密码"),
            format!(
                "{} {endpoint}",
                language.text("Password required for", "请输入密码：")
            ),
            Some(language.text("Enter password…", "输入密码…")),
            true,
        ),
        SshPromptKind::Passphrase { key_path } => (
            language.text("Passphrase Required", "需要私钥口令"),
            format!(
                "{} {key_path}",
                language.text("Passphrase required for", "请输入私钥口令：")
            ),
            Some(language.text("Enter passphrase…", "输入私钥口令…")),
            true,
        ),
        SshPromptKind::RelayPassword { command, endpoint } => (
            language.text("Relay Password Required", "需要中继命令密码"),
            format!(
                "{} `{command}` ({endpoint})",
                language.text("Password required for", "请输入中继命令密码：")
            ),
            Some(language.text("Enter relay password…", "输入中继密码…")),
            true,
        ),
        SshPromptKind::HostKey {
            host,
            port,
            fingerprint,
        } => (
            language.text("Host Key Verification", "主机指纹验证"),
            format!(
                "{} {host}:{port} ({fingerprint})",
                language.text("Trust host key for", "是否信任主机指纹")
            ),
            None,
            true,
        ),
        SshPromptKind::KeyboardInteractive {
            endpoint,
            name,
            instructions,
            prompt,
            echo,
        } => {
            let mut detail_parts = Vec::new();
            if !name.trim().is_empty() {
                detail_parts.push(name.trim().to_owned());
            }
            if !instructions.trim().is_empty() {
                detail_parts.push(instructions.trim().to_owned());
            }
            if !prompt.trim().is_empty() {
                detail_parts.push(prompt.trim().to_owned());
            }
            let detail = if detail_parts.is_empty() {
                format!("{endpoint}: {}", language.text("Verification required", "需要交互式验证"))
            } else {
                format!("{endpoint} · {}", detail_parts.join(" — "))
            };
            (
                language.text("2FA / Interactive Auth", "二次验证 / 交互认证"),
                detail,
                Some(language.text("Enter verification code or response…", "输入验证码或回复…")),
                !*echo,
            )
        }
    };

    let input = placeholder.map(|ph| {
        cx.new(|cx| InputState::new(window, cx).placeholder(ph).masked(masked))
    });
    if let Some(input) = &input {
        input.focus_handle(cx).focus(window, cx);
    }

    let confirm_label = match &prompt.kind {
        SshPromptKind::HostKey { .. } => language.text("Trust & Save", "信任并保存"),
        _ => language.text("Confirm", "确认"),
    };
    let cancel_label = language.text("Cancel", "取消");

    let enter_sub = input.as_ref().map(|input| {
        let reply = reply.clone();
        window.subscribe(input, cx, move |input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                if let Some(tx) = reply.borrow_mut().take() {
                    let _ = tx.send(Some(input.read(cx).value().to_string()));
                }
                window.remove_notification::<SshPromptNotification>(cx);
            }
        })
    });

    let reply_submit = reply.clone();
    let reply_cancel = reply.clone();
    let reply_close = reply;
    let input_for_content = input;

    let note = Notification::new()
        .id1::<SshPromptNotification>(("ssh-prompt", prompt_id as usize))
        .with_type(NotificationType::Warning)
        .title(title)
        .autohide(false)
        .on_close(move |_, _| {
            if let Some(tx) = reply_close.borrow_mut().take() {
                let _ = tx.send(None);
            }
        })
        .content(move |_, _, cx| {
            let reply_submit = reply_submit.clone();
            let reply_cancel = reply_cancel.clone();
            let input_submit = input_for_content.clone();

            let mut col = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .w_full()
                .child(div().text_size(px(12.)).child(detail.clone()));

            if let Some(input) = &input_for_content {
                col = col.child(Input::new(input).small().text_xs().mask_toggle());
            }

            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(6.))
                    .child(
                        Button::new(("ssh-prompt-cancel", prompt_id as usize))
                            .secondary()
                            .xsmall()
                            .h(px(24.))
                            .px(px(8.))
                            .label(cancel_label)
                            .on_click(cx.listener(move |note, _, window, cx| {
                                if let Some(tx) = reply_cancel.borrow_mut().take() {
                                    let _ = tx.send(None);
                                }
                                note.dismiss(window, cx);
                            })),
                    )
                    .child(
                        Button::new(("ssh-prompt-ok", prompt_id as usize))
                            .primary()
                            .xsmall()
                            .h(px(24.))
                            .px(px(8.))
                            .label(confirm_label)
                            .on_click(cx.listener(move |note, _, window, cx| {
                                if let Some(tx) = reply_submit.borrow_mut().take() {
                                    let answer = input_submit
                                        .as_ref()
                                        .map(|i| i.read(cx).value().to_string())
                                        .unwrap_or_else(|| "trust".to_owned());
                                    let _ = tx.send(Some(answer));
                                }
                                note.dismiss(window, cx);
                            })),
                    ),
            );

            col.into_any_element()
        });

    window.push_notification(note, cx);
    enter_sub
}

fn truncate_preview(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

pub fn push_mcp_approval(
    req: &McpPendingApprovalView,
    language: Language,
    on_resolve: impl Fn(u64, bool, &mut Window, &mut App) + 'static,
    on_view: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let req_id = req.id;
    let route_label = format!("{} → {} ({})", req.client, req.host, req.tool);
    let cmd_preview = format!("$ {}", truncate_preview(&req.cmd, 110));
    let reason = req.reason.clone();
    let on_resolve = Rc::new(on_resolve);
    let on_view = Rc::new(on_view);
    let view_label = language.text("Details", "查看");
    let deny_label = language.text("Deny", "拒绝");
    let approve_label = language.text("Approve", "批准执行");

    let note = Notification::new()
        .id1::<McpApprovalNotification>(("mcp-approval", req_id as usize))
        .with_type(NotificationType::Warning)
        .title(language.text("MCP Approval Needed", "MCP 命令待审批"))
        .autohide(false)
        .content(move |_, _, cx| {
            let on_deny = on_resolve.clone();
            let on_approve = on_resolve.clone();
            let on_view = on_view.clone();

            div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .pt(px(2.))
                .w_full()
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.theme().foreground)
                        .child(route_label.clone()),
                )
                .child(
                    div()
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .bg(cx.theme().secondary)
                        .text_size(px(11.5))
                        .text_color(cx.theme().foreground)
                        .child(cmd_preview.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child(reason.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .pt(px(2.))
                        .child(
                            Button::new(("mcp-note-view", req_id as usize))
                                .ghost()
                                .xsmall()
                                .h(px(24.))
                                .px(px(6.))
                                .label(view_label)
                                .on_click(cx.listener(move |note, _, window, cx| {
                                    on_view(window, cx);
                                    note.dismiss(window, cx);
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    Button::new(("mcp-note-deny", req_id as usize))
                                        .danger()
                                        .xsmall()
                                        .h(px(24.))
                                        .px(px(8.))
                                        .label(deny_label)
                                        .on_click(cx.listener(move |note, _, window, cx| {
                                            on_deny(req_id, false, window, cx);
                                            note.dismiss(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new(("mcp-note-approve", req_id as usize))
                                        .primary()
                                        .xsmall()
                                        .h(px(24.))
                                        .px(px(8.))
                                        .label(approve_label)
                                        .on_click(cx.listener(move |note, _, window, cx| {
                                            on_approve(req_id, true, window, cx);
                                            note.dismiss(window, cx);
                                        })),
                                ),
                        ),
                )
                .into_any_element()
        });

    window.push_notification(note, cx);
}

pub fn dismiss_mcp_approval(id: u64, window: &mut Window, cx: &mut App) {
    window.remove_notification1::<McpApprovalNotification>(("mcp-approval", id as usize), cx);
}
