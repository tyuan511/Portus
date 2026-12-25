use std::path::{Path, PathBuf};
use std::process::Command;

use gpui_kit::{
    AppContext as _, Context, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct GitWorktreeEntry {
    pub path: PathBuf,
    pub branch: String,
    pub head: String,
    pub is_main: bool,
}

const LAUNCH_MODES: [(&str, Option<&str>); 5] = [
    ("Shell", None),
    ("claude", Some("claude")),
    ("codex", Some("codex")),
    ("gemini", Some("gemini")),
    ("opencode", Some("opencode")),
];

pub(super) fn parse_worktree_porcelain(raw: &str, repo_root: &Path) -> Vec<GitWorktreeEntry> {
    let mut entries = Vec::new();
    let mut cur_path: Option<PathBuf> = None;
    let mut cur_head = String::new();
    let mut cur_branch = String::new();

    let flush = |entries: &mut Vec<GitWorktreeEntry>,
                 path: &mut Option<PathBuf>,
                 head: &mut String,
                 branch: &mut String| {
        if let Some(p) = path.take() {
            let is_main = entries.is_empty() || p == repo_root;
            let b = if branch.is_empty() {
                "detached".to_owned()
            } else {
                std::mem::take(branch)
            };
            let h = std::mem::take(head);
            entries.push(GitWorktreeEntry {
                path: p,
                branch: b,
                head: h.chars().take(7).collect(),
                is_main,
            });
        }
    };

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut entries, &mut cur_path, &mut cur_head, &mut cur_branch);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("worktree ") {
            flush(&mut entries, &mut cur_path, &mut cur_head, &mut cur_branch);
            cur_path = Some(PathBuf::from(rest.trim()));
        } else if let Some(rest) = trimmed.strip_prefix("HEAD ") {
            cur_head = rest.trim().to_owned();
        } else if let Some(rest) = trimmed.strip_prefix("branch ") {
            cur_branch = rest
                .trim()
                .strip_prefix("refs/heads/")
                .unwrap_or(rest.trim())
                .to_owned();
        }
    }
    flush(&mut entries, &mut cur_path, &mut cur_head, &mut cur_branch);
    entries
}

fn load_worktrees(repo_root: &Path) -> Vec<GitWorktreeEntry> {
    Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| parse_worktree_porcelain(&String::from_utf8_lossy(&o.stdout), repo_root))
        .unwrap_or_default()
}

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
            .or_else(|| self.last_local_cwd.clone())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")));

        let language = self.language;
        cx.spawn_in(window, async move |ws, cx| {
            let discovered = cx
                .background_executor()
                .spawn(async move {
                    let repo_root = Command::new("git")
                        .arg("-C")
                        .arg(&base_dir)
                        .args(["rev-parse", "--show-toplevel"])
                        .output()
                        .ok()
                        .filter(|o| o.status.success())
                        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))?;
                    let items = load_worktrees(&repo_root);
                    Some((repo_root, items))
                })
                .await;
            let _ = cx.update(|window, cx| {
                let Some((repo_root, items)) = discovered else {
                    crate::notify::warning(
                        language.text(
                            "Current terminal directory is not inside a Git repository.",
                            "当前本地终端目录不在 Git 仓库中，无法管理 Worktree。",
                        ),
                        window,
                        cx,
                    );
                    return;
                };
                let _ = ws.update(cx, |this, cx| {
                    this.worktree_repo_root = Some(repo_root);
                    this.worktree_items = items;
                    this.worktree_modal_open = true;
                    if this.worktree_branch_input.is_none() {
                        let placeholder = this.language.text(
                            "New branch / task name, e.g. feat/agent-auth",
                            "新分支或任务名，例如 feat/agent-auth",
                        );
                        let input =
                            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
                        let sub = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                            if matches!(event, InputEvent::PressEnter { .. }) {
                                this.create_git_worktree_tab(window, cx);
                            }
                        });
                        this.worktree_branch_input = Some(input);
                        this._worktree_sub = Some(sub);
                    }
                    if this.worktree_base_input.is_none() {
                        let placeholder = this.language.text(
                            "Base ref (optional, defaults to HEAD / main)",
                            "基线分支（可选，默认当前 HEAD）",
                        );
                        let input =
                            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
                        this.worktree_base_input = Some(input);
                    }
                    if let Some(input) = &this.worktree_branch_input {
                        input.update(cx, |i, cx| {
                            i.set_value("", window, cx);
                            i.focus(window, cx);
                        });
                    }
                    if let Some(base) = &this.worktree_base_input {
                        base.update(cx, |i, cx| i.set_value("", window, cx));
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
        let base_ref = self
            .worktree_base_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_owned())
            .filter(|s| !s.is_empty());
        let agent_kind = self.worktree_agent_kind.clone();

        let safe_slug: String = branch
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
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
        let branch_label = branch.clone();
        cx.spawn_in(window, async move |ws, cx| {
            let target_dir_cmd = target_dir.clone();
            let output = cx
                .background_executor()
                .spawn(async move {
                    let mut cmd = Command::new("git");
                    cmd.arg("-C")
                        .arg(&repo_root)
                        .args(["worktree", "add", "-b", &branch])
                        .arg(&target_dir_cmd);
                    if let Some(base) = base_ref {
                        cmd.arg(base);
                    }
                    cmd.output()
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
                        if let Some(kind) = agent_kind {
                            if this.herdr.snapshot().connected {
                                this.launch_herdr_agent_in_cwd(
                                    kind,
                                    Some(target_dir),
                                    Some(branch_label),
                                    window,
                                    cx,
                                );
                            } else {
                                this.open_local_command_tab(
                                    &kind,
                                    &[],
                                    Some(target_dir),
                                    Some(format!("{branch_label} · {kind}")),
                                    window,
                                    cx,
                                );
                            }
                        } else {
                            this.spawn_local_tab_in_cwd(Some(target_dir), true, window, cx);
                        }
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

    fn remove_git_worktree(
        &mut self,
        path: PathBuf,
        branch: String,
        delete_branch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_root) = self.worktree_repo_root.clone() else {
            return;
        };
        let lang = self.language;
        cx.spawn_in(window, async move |ws, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let out = Command::new("git")
                        .arg("-C")
                        .arg(&repo_root)
                        .args(["worktree", "remove"])
                        .arg(&path)
                        .output()
                        .map_err(|e| e.to_string())?;
                    if !out.status.success() {
                        let msg = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                        return Err(if msg.is_empty() {
                            "git worktree remove failed".into()
                        } else {
                            msg
                        });
                    }
                    if delete_branch && branch != "detached" && !branch.is_empty() {
                        let _ = Command::new("git")
                            .arg("-C")
                            .arg(&repo_root)
                            .args(["branch", "-d", &branch])
                            .output();
                    }
                    Ok(load_worktrees(&repo_root))
                })
                .await;
            let _ = cx.update(|window, cx| match res {
                Ok(updated) => {
                    crate::notify::success(
                        lang.text("Worktree removed.", "Worktree 已安全移除。"),
                        window,
                        cx,
                    );
                    let _ = ws.update(cx, |this, cx| {
                        this.worktree_items = updated;
                        cx.notify();
                    });
                }
                Err(err) => crate::notify::error(err, window, cx),
            });
        })
        .detach();
    }

    pub(super) fn render_worktree_modal(
        &self,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if !self.worktree_modal_open {
            return None;
        }
        let input = self.worktree_branch_input.as_ref()?;
        let base_input = self.worktree_base_input.as_ref();
        let repo_label = self
            .worktree_repo_root
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let language = self.language;
        let herdr_connected = self.herdr.snapshot().connected;

        Some(
            div()
                .id("worktree-modal-backdrop")
                .absolute()
                .inset_0()
                .bg(rgb(0x000000).alpha(0.36))
                .flex()
                .items_start()
                .justify_center()
                .pt(px(80.))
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
                        .w(px(520.))
                        .rounded(px(14.))
                        .bg(colors.popover_bg())
                        .border_1()
                        .border_color(colors.hairline_strong())
                        .shadow_2xl()
                        .p(px(16.))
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
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(colors.foreground))
                                        .child(language.text(
                                            "Git Worktree Manager",
                                            "Git Worktree 生命周期管理",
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
                        .children(base_input.map(|b| Input::new(b).xsmall()))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(colors.muted))
                                        .child(if herdr_connected {
                                            language.text("Launch via Herdr:", "创建后启动（Herdr）：")
                                        } else {
                                            language.text("Launch after create:", "创建后启动：")
                                        }),
                                )
                                .children(LAUNCH_MODES.into_iter().enumerate().map(|(mi, (label, kind))| {
                                    let active = self.worktree_agent_kind.as_deref() == kind;
                                    let kind_owned = kind.map(str::to_owned);
                                    let btn = Button::new(("wt-agent-mode", mi))
                                        .xsmall()
                                        .label(label);
                                    let btn = if active { btn.primary() } else { btn.outline() };
                                    btn.on_click(cx.listener(move |this, _, _, cx| {
                                        this.worktree_agent_kind = kind_owned.clone();
                                        cx.notify();
                                    }))
                                })),
                        )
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
                                        .label(language.text("Create Worktree", "创建 Worktree"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.create_git_worktree_tab(window, cx);
                                        })),
                                ),
                        )
                        .children((!self.worktree_items.is_empty()).then(|| {
                            div()
                                .pt(px(8.))
                                .border_t_1()
                                .border_color(colors.hairline())
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(colors.secondary))
                                        .child(format!(
                                            "{} ({})",
                                            language.text("Active Worktrees", "现有 Worktree 列表"),
                                            self.worktree_items.len()
                                        )),
                                )
                                .child(
                                    div()
                                        .id("wt-existing-list")
                                        .max_h(px(210.))
                                        .overflow_y_scroll()
                                        .flex()
                                        .flex_col()
                                        .gap(px(5.))
                                        .children(self.worktree_items.iter().enumerate().map(
                                            |(idx, wt)| {
                                                let open_path = wt.path.clone();
                                                let herdr_path = wt.path.clone();
                                                let herdr_label = wt.branch.clone();
                                                let rm_path = wt.path.clone();
                                                let rm_branch = wt.branch.clone();
                                                div()
                                                    .px(px(9.))
                                                    .py(px(7.))
                                                    .rounded(px(8.))
                                                    .bg(colors.surface_glass())
                                                    .border_1()
                                                    .border_color(colors.hairline())
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(px(8.))
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .flex_1()
                                                            .flex()
                                                            .flex_col()
                                                            .gap(px(2.))
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(5.))
                                                                    .child(
                                                                        div()
                                                                            .text_size(px(12.))
                                                                            .font_weight(FontWeight::MEDIUM)
                                                                            .text_color(rgb(colors.foreground))
                                                                            .truncate()
                                                                            .child(wt.branch.clone()),
                                                                    )
                                                                    .children(wt.is_main.then(|| {
                                                                        div()
                                                                            .px(px(5.))
                                                                            .py(px(1.))
                                                                            .rounded(px(4.))
                                                                            .bg(colors.accent_soft())
                                                                            .text_size(px(9.5))
                                                                            .text_color(rgb(colors.accent))
                                                                            .child("MAIN")
                                                                    })),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(10.5))
                                                                    .text_color(rgb(colors.muted))
                                                                    .truncate()
                                                                    .child(wt.path.display().to_string()),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(4.))
                                                            .flex_shrink_0()
                                                            .child(
                                                                Button::new(("wt-open", idx))
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .icon(Icon::Terminal)
                                                                    .label(language.text("Open", "打开"))
                                                                    .on_click(cx.listener(
                                                                        move |this, _, window, cx| {
                                                                            this.worktree_modal_open = false;
                                                                            this.spawn_local_tab_in_cwd(
                                                                                Some(open_path.clone()),
                                                                                true,
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    )),
                                                            )
                                                            .children(herdr_connected.then(|| {
                                                                Button::new(("wt-herdr", idx))
                                                                    .outline()
                                                                    .xsmall()
                                                                    .label("Herdr")
                                                                    .on_click(cx.listener(
                                                                        move |this, _, window, cx| {
                                                                            let kind = this
                                                                                .settings
                                                                                .read(cx)
                                                                                .current
                                                                                .default_agent_cli
                                                                                .clone();
                                                                            let kind = if kind.trim().is_empty() {
                                                                                "claude".to_owned()
                                                                            } else {
                                                                                kind
                                                                            };
                                                                            this.worktree_modal_open = false;
                                                                            this.launch_herdr_agent_in_cwd(
                                                                                kind,
                                                                                Some(herdr_path.clone()),
                                                                                Some(herdr_label.clone()),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ))
                                                            }))
                                                            .children((!wt.is_main).then(|| {
                                                                Button::new(("wt-rm", idx))
                                                                    .ghost()
                                                                    .xsmall()
                                                                    .icon(Icon::Trash)
                                                                    .on_click(cx.listener(
                                                                        move |_, _, window, cx| {
                                                                            let entity = cx.entity().downgrade();
                                                                            let p = rm_path.clone();
                                                                            let b = rm_branch.clone();
                                                                            crate::notify::confirm(
                                                                                language.text(
                                                                                    "Remove Worktree",
                                                                                    "移除 Worktree",
                                                                                ),
                                                                                format!(
                                                                                    "{} {} ({})?",
                                                                                    language.text(
                                                                                        "Remove worktree and clean up branch",
                                                                                        "移除 worktree 并清理已合并分支"
                                                                                    ),
                                                                                    p.display(),
                                                                                    b
                                                                                ),
                                                                                language.text("Remove", "移除"),
                                                                                move |window, cx| {
                                                                                    let _ = entity.update(cx, |ws, cx| {
                                                                                        ws.remove_git_worktree(
                                                                                            p.clone(),
                                                                                            b.clone(),
                                                                                            true,
                                                                                            window,
                                                                                            cx,
                                                                                        );
                                                                                    });
                                                                                },
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ))
                                                            })),
                                                    )
                                            },
                                        )),
                                )
                        })),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_worktree_porcelain_output() {
        let raw = "\
worktree /repo/portus
HEAD 1234567890abcdef
branch refs/heads/main

worktree /repo/portus-feat-herdr
HEAD fedcba0987654321
branch refs/heads/feat/herdr
";
        let list = parse_worktree_porcelain(raw, Path::new("/repo/portus"));
        assert_eq!(list.len(), 2);
        assert!(list[0].is_main);
        assert_eq!(list[0].branch, "main");
        assert_eq!(list[0].head, "1234567");
        assert!(!list[1].is_main);
        assert_eq!(list[1].branch, "feat/herdr");
        assert_eq!(list[1].path, PathBuf::from("/repo/portus-feat-herdr"));
    }
}
