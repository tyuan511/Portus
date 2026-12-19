use std::path::PathBuf;
use std::process::Command;

use gpui_kit::{
    AppContext as _, Context, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement as _, Styled as _, Window,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    div, px, rgb,
};

use super::Workspace;
use crate::icons::Icon;
use crate::theme::Colors;

impl Workspace {
    pub(super) fn open_worktree_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let base_dir = self
            .active_terminal()
            .and_then(|t| {
                let term = t.read(cx);
                if term.is_ssh() {
                    None
                } else {
                    term.cwd().map(PathBuf::from)
                }
            })
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")));

        let language = self.language;
        cx.spawn_in(window, async move |ws, cx| {
            let repo_root = cx
                .background_executor()
                .spawn(async move {
                    Command::new("git")
                        .arg("-C")
                        .arg(&base_dir)
                        .args(["rev-parse", "--show-toplevel"])
                        .output()
                        .ok()
                        .filter(|o| o.status.success())
                        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
                })
                .await;
            let _ = cx.update(|window, cx| {
                let Some(repo_root) = repo_root else {
                    crate::notify::warning(
                        language.text(
                            "Current terminal directory is not inside a Git repository.",
                            "当前本地终端目录不在 Git 仓库中，无法创建 Worktree。",
                        ),
                        window,
                        cx,
                    );
                    return;
                };
                let _ = ws.update(cx, |this, cx| {
                    this.worktree_repo_root = Some(repo_root);
                    this.worktree_modal_open = true;
                    if this.worktree_branch_input.is_none() {
                        let placeholder = this.language.text(
                            "Branch / task name, e.g. feat/agent-auth",
                            "分支或任务名，例如 feat/agent-auth",
                        );
                        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
                        let sub = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                            if matches!(event, InputEvent::PressEnter { .. }) {
                                this.create_git_worktree_tab(window, cx);
                            }
                        });
                        this.worktree_branch_input = Some(input);
                        this._worktree_sub = Some(sub);
                    }
                    if let Some(input) = &this.worktree_branch_input {
                        input.update(cx, |i, cx| {
                            i.set_value("", window, cx);
                            i.focus(window, cx);
                        });
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub(super) fn create_git_worktree_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo_root) = self.worktree_repo_root.clone() else {
            return;
        };
        let branch = self
            .worktree_branch_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        if branch.is_empty() {
            return;
        }
        let safe_slug: String = branch
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
            .collect();
        let repo_name = repo_root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("repo");
        let parent = repo_root.parent().unwrap_or(&repo_root);
        let target_dir = parent.join(format!("{repo_name}-{safe_slug}"));

        self.worktree_modal_open = false;
        cx.notify();
        let language = self.language;
        cx.spawn_in(window, async move |ws, cx| {
            let target_dir_cmd = target_dir.clone();
            let output = cx
                .background_executor()
                .spawn(async move {
                    Command::new("git")
                        .arg("-C")
                        .arg(&repo_root)
                        .args(["worktree", "add", "-b", &branch])
                        .arg(&target_dir_cmd)
                        .output()
                })
                .await;
            let _ = cx.update(|window, cx| match output {
                Ok(out) if out.status.success() => {
                    crate::notify::success(
                        format!(
                            "{} {}",
                            language.text("Created Git worktree:", "已创建 Git Worktree："),
                            target_dir.display()
                        ),
                        window,
                        cx,
                    );
                    let _ = ws.update(cx, |this, cx| {
                        this.spawn_local_tab_in_cwd(Some(target_dir), true, window, cx);
                    });
                }
                Ok(out) => {
                    let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                    crate::notify::error(
                        if err.is_empty() {
                            "Failed to create git worktree.".to_owned()
                        } else {
                            err
                        },
                        window,
                        cx,
                    );
                }
                Err(err) => {
                    crate::notify::error(err.to_string(), window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn render_worktree_modal(&self, colors: Colors, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.worktree_modal_open {
            return None;
        }
        let input = self.worktree_branch_input.as_ref()?;
        let repo_label = self
            .worktree_repo_root
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let language = self.language;

        Some(
            div()
                .id("worktree-modal-backdrop")
                .absolute()
                .inset_0()
                .bg(rgb(0x000000).alpha(0.36))
                .flex()
                .items_start()
                .justify_center()
                .pt(px(110.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.worktree_modal_open = false;
                        this.restore_active_focus(window, cx);
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("worktree-modal-card")
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                            if event.keystroke.key == "escape" {
                                this.worktree_modal_open = false;
                                this.restore_active_focus(window, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }))
                        .w(px(460.))
                        .rounded(px(12.))
                        .bg(colors.popover_bg())
                        .border_1()
                        .border_color(colors.hairline_strong())
                        .shadow_2xl()
                        .p(px(14.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(colors.foreground))
                                        .child(language.text(
                                            "New Isolated Git Worktree",
                                            "新建隔离 Git Worktree（并行 Agent）",
                                        )),
                                )
                                .child(
                                    Button::new("wt-close")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::Close)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.worktree_modal_open = false;
                                            this.restore_active_focus(window, cx);
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(colors.secondary))
                                .truncate()
                                .child(format!(
                                    "{} {repo_label}",
                                    language.text("Repository:", "源仓库：")
                                )),
                        )
                        .child(Input::new(input).small())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(6.))
                                .child(
                                    Button::new("wt-cancel")
                                        .ghost()
                                        .xsmall()
                                        .label(language.text("Cancel", "取消"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.worktree_modal_open = false;
                                            this.restore_active_focus(window, cx);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("wt-create")
                                        .primary()
                                        .xsmall()
                                        .icon(Icon::Plus)
                                        .label(language.text("Create & Open Tab", "创建并打开终端"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.create_git_worktree_tab(window, cx);
                                        })),
                                ),
                        ),
                ),
        )
    }
}
