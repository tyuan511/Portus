use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, ClipboardItem, Context, DragMoveEvent,
    ElementId, Entity, FocusHandle, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement as _, Pixels, Point, Render, ScrollHandle, ScrollStrategy,
    ScrollWheelEvent, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    Task, TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowOptions, anchored,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    deferred, div, point, prelude::FluentBuilder as _, px, rgb, rgba, size, transparent_black,
    uniform_list,
};
use gpui_terminal::TerminalProgress;

use crate::agent_bus::{AgentBus, AgentControlCommand, AgentSessionSnapshot};
use crate::file_drawer::{FileDrawer, FileDrawerEvent};
use crate::icons::Icon;
use crate::mcp::McpUiEvent;
use crate::mcp_bridge::McpMonitor;
use crate::platform::{
    apply_window_style, drag_window, hide_window, is_window_visible, show_window,
    window_background_appearance,
};
use crate::preferences::{
    HostsEvent, HostsPage, KeychainPage, Preferences, PreferencesEvent, SnippetsEvent, SnippetsPage,
    TunnelsPage,
};
use crate::quick_connect::{QuickConnectEvent, QuickConnectPalette};
use crate::settings::{
    HostProfile, HostProtocol, Language, SavedHostRef, SavedPane, SavedSession, SavedTab,
    SessionWriter, SettingsStore, Snippet,
};
use crate::ssh::{ServerTelemetry, SshRoute, supports_sftp};
use crate::sync::{SyncManager, SyncUiEvent, apply_remote_settings, compute_snapshot_hash};
use crate::terminal::{AgentActivity, TerminalConfig, TerminalSession, TerminalSessionEvent};
use crate::theme::{Colors, Theme};
use crate::updater::{CURRENT_VERSION, UpdateManager, UpdateStatus, UpdateUiEvent};
use crate::{
    CheckForUpdates, CloseTab, CloseWindow, FindInTerminal, JumpNextAttention, JumpNextPrompt,
    JumpPrevPrompt, MinimizeWindow, NewGitWorktree, NewTab, NextTab, PreviousTab, SelectTab,
    ShowHosts, ShowSettings, ShowSnippets, ShowTunnels, ShowVault, SplitPane, ToggleFilesDrawer,
    ToggleFullscreen, ToggleQuickConnect, ToggleSnippetsDrawer,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum VaultSection {
    Hosts,
    Keychain,
    Tunnels,
    Snippets,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsWindowTarget {
    Default,
    About,
    McpApprovals,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RightDrawer {
    Files,
    Snippets,
    Tunnels,
    Docker,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum DockerFilter {
    #[default]
    All,
    Running,
    Stopped,
}

struct DockerLogsState {
    session: Entity<TerminalSession>,
    host_name: String,
    container_name: String,
    container_running: bool,
    tail: usize,
    timestamps: bool,
    /// Live-follow the container: stream via `docker logs --follow`.
    live: bool,
    /// Stick to the bottom of the log view as new lines arrive.
    follow: bool,
    scroll: UniformListScrollHandle,
    stream_task: Option<Task<()>>,
    loading: bool,
    error: Option<String>,
    logs: String,
    /// Cached filtered lines `(1-based line_no, text, severity: 0=normal, 1=warn, 2=error)`
    /// rebuilt only when `logs` or the search query changes, rendered via `uniform_list`.
    total_lines: usize,
    cached_lines: Vec<(usize, SharedString, u8)>,
    cached_query: String,
    search: Entity<InputState>,
    _search_sub: Subscription,
    request_seq: u64,
    focus: FocusHandle,
}

impl DockerLogsState {
    fn rebuild_line_cache(&mut self, query: &str) {
        self.cached_query.clear();
        self.cached_query.push_str(query);
        self.cached_lines.clear();
        if self.logs.is_empty() {
            self.total_lines = 0;
            return;
        }
        let mut total = 0usize;
        for (idx, line) in self.logs.lines().enumerate() {
            total = idx + 1;
            if !query.is_empty() && !contains_ascii_case_insensitive(line, query) {
                continue;
            }
            let severity = if contains_ascii_case_insensitive(line, "error")
                || contains_ascii_case_insensitive(line, "fatal")
                || contains_ascii_case_insensitive(line, "panic")
            {
                2
            } else if contains_ascii_case_insensitive(line, "warn") {
                1
            } else {
                0
            };
            self.cached_lines.push((total, line.to_owned().into(), severity));
        }
        self.total_lines = total;
    }

    fn scroll_to_bottom(&self) {
        if !self.cached_lines.is_empty() {
            self.scroll
                .scroll_to_item(self.cached_lines.len() - 1, ScrollStrategy::Bottom);
        }
    }
}

fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    let n = needle_lower.as_bytes();
    if n.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    // Fast path for ASCII needles (covers log severities and typical search terms).
    if needle_lower.is_ascii() {
        let first = n[0];
        let limit = h.len() - n.len();
        let mut i = 0;
        while i <= limit {
            if h[i].to_ascii_lowercase() == first
                && h[i + 1..i + n.len()]
                    .iter()
                    .zip(&n[1..])
                    .all(|(a, b)| a.to_ascii_lowercase() == *b)
            {
                return true;
            }
            i += 1;
        }
        false
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

struct TerminalPane {
    terminal: Entity<TerminalSession>,
    _events: Subscription,
}

struct Tab {
    id: u64,
    is_vault: bool,
    panes: Vec<TerminalPane>,
    active_pane: usize,
}

#[derive(Clone)]
struct DraggedTab {
    tab_id: u64,
    label: SharedString,
    dot_color: u32,
    colors: Colors,
}

impl Render for DraggedTab {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(28.))
            .min_w(px(120.))
            .max_w(px(220.))
            .px(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(7.))
            .bg(self.colors.glass_active_pill())
            .border_1()
            .border_color(self.colors.glass_rim_strong())
            .shadow_lg()
            .opacity(0.95)
            .child(
                div()
                    .size(px(6.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(rgb(self.dot_color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(self.colors.foreground))
                    .child(self.label.clone()),
            )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TabDropTarget {
    target_id: u64,
    insert_after: bool,
}

pub struct Workspace {
    focus: FocusHandle,
    vault_section: VaultSection,
    selected_group: Option<String>,
    tabs: Vec<Tab>,
    active: usize,
    last_local_cwd: Option<PathBuf>,
    next_tab: u64,
    tab_scroll: ScrollHandle,
    dragging_tab_id: Option<u64>,
    tab_drop_target: Option<TabDropTarget>,
    tab_context_menu: Option<(u64, Point<Pixels>)>,
    settings: Entity<SettingsStore>,
    session_writer: Option<SessionWriter>,
    hosts: Option<Entity<HostsPage>>,
    keychain: Option<Entity<KeychainPage>>,
    snippets: Option<Entity<SnippetsPage>>,
    tunnels: Option<Entity<TunnelsPage>>,
    mcp_monitor: Arc<McpMonitor>,
    agent_bus: Arc<AgentBus>,
    updater: Arc<UpdateManager>,
    sync_manager: Arc<SyncManager>,
    auto_sync_gen: u64,
    settings_window: Option<(AnyWindowHandle, Entity<Preferences>)>,
    quick_connect: Option<Entity<QuickConnectPalette>>,
    file_drawer: Option<Entity<FileDrawer>>,
    quick_connect_open: bool,
    worktree_modal_open: bool,
    worktree_branch_input: Option<Entity<InputState>>,
    worktree_repo_root: Option<PathBuf>,
    _worktree_sub: Option<Subscription>,
    new_tab_menu_open: bool,
    new_tab_menu_pos: Option<Point<Pixels>>,
    tools_menu_open: bool,
    right_drawer: Option<RightDrawer>,
    docker_filter: DockerFilter,
    docker_logs: Option<DockerLogsState>,
    telemetry_open: bool,
    monitored_terminal: Option<Entity<TerminalSession>>,
    last_window_width: Pixels,
    theme: Theme,
    font_family: String,
    language: Language,
    opacity: u8,
    terminal_config: TerminalConfig,
    _settings_updates: Subscription,
    _session_shutdown: Subscription,
    _hosts_events: Option<Subscription>,
    _snippets_events: Option<Subscription>,
    _quick_connect_events: Option<Subscription>,
    _file_drawer_events: Option<Subscription>,
    _window_bounds: Subscription,
}

impl Workspace {
    pub fn new(
        settings: Entity<SettingsStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = &settings.read(cx).current;
        let terminal_config = TerminalConfig::from_settings(saved);
        let (theme, font_family, language, opacity) = (
            saved.theme,
            saved.font_family.clone(),
            saved.language,
            saved.opacity,
        );
        let dark = theme.colors().dark;
        window.defer(cx, move |window, cx| {
            apply_window_style(window, opacity, dark, cx)
        });
        let initial_width = window.bounds().size.width;
        let window_bounds = cx.observe_window_bounds(window, |this, window, cx| {
            let width = window.bounds().size.width;
            if width != this.last_window_width {
                this.last_window_width = width;
                this.scroll_active_tab_into_view();
                cx.notify();
            }
        });
        let settings_updates = cx.observe_in(&settings, window, |this, settings, window, cx| {
            let saved = settings.read(cx).current.clone();
            let next_terminal_config = TerminalConfig::from_settings(&saved);
            let (theme, font_family, language, opacity) = (
                saved.theme,
                saved.font_family.clone(),
                saved.language,
                saved.opacity,
            );
            let prev_dark = this.theme.colors().dark;
            let next_dark = theme.colors().dark;
            this.theme = theme;
            this.font_family = font_family;
            this.language = language;
            if this.terminal_config != next_terminal_config {
                this.terminal_config = next_terminal_config.clone();
                for pane in this.tabs.iter().flat_map(|tab| &tab.panes) {
                    pane.terminal.update(cx, |terminal, cx| {
                        terminal.set_config(next_terminal_config.clone(), cx);
                    });
                }
            }
            if this.opacity != opacity || prev_dark != next_dark {
                this.opacity = opacity;
                apply_window_style(window, opacity, next_dark, cx);
            }
            this.sync_file_drawer(window, cx);
            if saved.sync.auto_sync && saved.sync.is_configured() {
                this.auto_sync_gen = this.auto_sync_gen.wrapping_add(1);
                let expected_gen = this.auto_sync_gen;
                let delay = cx
                    .background_executor()
                    .timer(std::time::Duration::from_secs(5));
                // Compute snapshot hash off the UI thread after the 5s debounce
                // so slider drags and settings edits never stall the foreground thread.
                cx.spawn_in(window, async move |ws, cx| {
                    delay.await;
                    let latest = ws
                        .update(cx, |this, cx| {
                            if this.auto_sync_gen != expected_gen {
                                return None;
                            }
                            let current = this.settings.read(cx).current.clone();
                            (current.sync.auto_sync && current.sync.is_configured())
                                .then_some((current, Arc::clone(&this.sync_manager)))
                        })
                        .ok()
                        .flatten();
                    if let Some((latest, sync_manager)) = latest {
                        let should_push = cx
                            .background_executor()
                            .spawn(async move {
                                let changed =
                                    compute_snapshot_hash(&latest) != latest.sync.last_sync_hash;
                                (changed, latest)
                            })
                            .await;
                        if should_push.0 {
                            sync_manager.push(should_push.1, true);
                        }
                    }
                })
                .detach();
            }
            cx.notify();
        });

        let (agent_cmd_tx, agent_cmd_rx) = async_channel::unbounded::<AgentControlCommand>();
        // Stdio MCP servers reach the app through the agent socket: approvals,
        // audit mirroring and the workspace tools all arrive there.
        let (mcp_tx, mcp_rx) = async_channel::unbounded::<McpUiEvent>();
        let mcp_monitor = McpMonitor::new(Some(mcp_tx));
        let agent_bus = AgentBus::start(agent_cmd_tx, Arc::clone(&mcp_monitor));

        cx.spawn_in(window, async move |ws, cx| {
            while let Ok(cmd) = agent_cmd_rx.recv().await {
                let _ = cx.update(|window, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        this.handle_agent_command(cmd, window, cx);
                    });
                });
            }
        })
        .detach();
        cx.spawn_in(window, async move |ws, cx| {
            while let Ok(ev) = mcp_rx.recv().await {
                let ws_for_action = ws.clone();
                let _ = cx.update(|window, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        match ev {
                            McpUiEvent::Changed => {}
                            McpUiEvent::ApprovalRequested(req) => {
                                let (lang, notify_enabled) = {
                                    let saved = &this.settings.read(cx).current;
                                    (saved.language, saved.mcp.notify_on_approval)
                                };
                                if notify_enabled {
                                    if !crate::platform::is_app_active()
                                        || !window.is_window_active()
                                    {
                                        let title = lang.text(
                                            "Portus · MCP Approval Needed",
                                            "Portus · MCP 命令待审批",
                                        );
                                        let body =
                                            format!("{} → {}: {}", req.client, req.host, req.cmd);
                                        crate::platform::send_os_notification_with_sound(
                                            title, &body, "Glass",
                                        );
                                        crate::platform::request_user_attention();
                                    }
                                    let ws_resolve = ws_for_action.clone();
                                    let ws_view = ws_for_action.clone();
                                    crate::notify::push_mcp_approval(
                                        &req,
                                        lang,
                                        move |id, approved, window, cx| {
                                            let _ = ws_resolve.update(cx, |ws, cx| {
                                                ws.resolve_mcp_approval(id, approved, window, cx);
                                            });
                                        },
                                        move |window, cx| {
                                            let _ = ws_view.update(cx, |ws, cx| {
                                                ws.open_mcp_approvals(window, cx);
                                            });
                                        },
                                        window,
                                        cx,
                                    );
                                }
                                this.scroll_active_tab_into_view();
                            }
                            McpUiEvent::ApprovalResolved { id } => {
                                crate::notify::dismiss_mcp_approval(id, window, cx);
                            }
                        }
                        if let Some((win_handle, prefs)) = &this.settings_window {
                            let prefs = prefs.clone();
                            if win_handle
                                .update(cx, |_, _, cx| {
                                    prefs.update(cx, |p, cx| p.notify_mcp(cx));
                                })
                                .is_err()
                            {
                                this.settings_window = None;
                            }
                        }
                        cx.notify();
                    });
                });
            }
        })
        .detach();
        let (update_tx, update_rx) = async_channel::unbounded::<UpdateUiEvent>();
        let updater = UpdateManager::new(Some(update_tx));
        let auto_check_updates = settings.read(cx).current.auto_check_updates;
        cx.spawn_in(window, async move |ws, cx| {
            while let Ok(ev) = update_rx.recv().await {
                let ws_for_action = ws.clone();
                let _ = cx.update(|window, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        let lang = this.language;
                        match ev {
                            UpdateUiEvent::Changed => {}
                            UpdateUiEvent::UpdateFound { release, silent } => {
                                let viewing_settings = this
                                    .settings_window
                                    .as_ref()
                                    .and_then(|(win_handle, _)| {
                                        win_handle.update(cx, |_, win, _| is_window_visible(win)).ok()
                                    })
                                    .unwrap_or(false);
                                if silent || !viewing_settings {
                                    let title = lang.text("Update Available", "发现新版本");
                                    let message = match lang {
                                        Language::English => format!(
                                            "Portus {} is available (current v{CURRENT_VERSION}).",
                                            release.tag_name
                                        ),
                                        Language::ChineseSimplified => format!(
                                            "Portus {} 已发布（当前 v{CURRENT_VERSION}）。",
                                            release.tag_name
                                        ),
                                    };
                                    let action_label = lang.text("View Update", "查看更新");
                                    let ws_action = ws_for_action.clone();
                                    crate::notify::update_action(
                                        title,
                                        message,
                                        action_label,
                                        move |window, cx| {
                                            let _ = ws_action.update(cx, |ws, cx| {
                                                ws.open_updates(window, cx);
                                            });
                                        },
                                        window,
                                        cx,
                                    );
                                }
                            }
                            UpdateUiEvent::UpToDate { silent } => {
                                if !silent {
                                    let msg = match lang {
                                        Language::English => {
                                            format!("Up to date: Portus v{CURRENT_VERSION}")
                                        }
                                        Language::ChineseSimplified => {
                                            format!("检查完成：当前已是最新版本 v{CURRENT_VERSION}")
                                        }
                                    };
                                    crate::notify::info(msg, window, cx);
                                }
                            }
                            UpdateUiEvent::ReadyToRestart { release } => {
                                let title = lang.text("Update Ready", "更新已就绪");
                                let message = match lang {
                                    Language::English => format!(
                                        "Portus {} has been downloaded and is ready to install.",
                                        release.tag_name
                                    ),
                                    Language::ChineseSimplified => format!(
                                        "Portus {} 已下载完成，重启应用即可完成安装。",
                                        release.tag_name
                                    ),
                                };
                                let action_label = lang.text("Restart to Update", "重启并安装");
                                let ws_action = ws_for_action.clone();
                                crate::notify::update_action(
                                    title,
                                    message,
                                    action_label,
                                    move |window, cx| {
                                        let _ = ws_action.update(cx, |ws, cx| {
                                            ws.install_update_and_quit(window, cx);
                                        });
                                    },
                                    window,
                                    cx,
                                );
                            }
                            UpdateUiEvent::InstallerDownloaded { release } => {
                                let msg = match lang {
                                    Language::English => format!(
                                        "Downloaded {} installer and opened it in Finder.",
                                        release.tag_name
                                    ),
                                    Language::ChineseSimplified => format!(
                                        "已下载 {} 安装包并在访达中打开。",
                                        release.tag_name
                                    ),
                                };
                                crate::notify::success(msg, window, cx);
                            }
                            UpdateUiEvent::CheckFailed { message, silent } => {
                                if !silent {
                                    crate::notify::error(message, window, cx);
                                }
                            }
                            UpdateUiEvent::InstallFailed { message } => {
                                crate::notify::error(message, window, cx);
                            }
                        }
                        if let Some((win_handle, prefs)) = &this.settings_window {
                            let prefs = prefs.clone();
                            if win_handle
                                .update(cx, |_, _, cx| {
                                    prefs.update(cx, |p, cx| p.notify_updater(cx));
                                })
                                .is_err()
                            {
                                this.settings_window = None;
                            }
                        }
                        cx.notify();
                    });
                });
            }
        })
        .detach();

        if auto_check_updates {
            let updater_bg = Arc::clone(&updater);
            let delay = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(3));
            cx.background_spawn(async move {
                delay.await;
                updater_bg.check_for_updates(true);
            })
            .detach();
        }

        let (sync_tx, sync_rx) = async_channel::unbounded::<SyncUiEvent>();
        let sync_manager = SyncManager::new(Some(sync_tx));
        let initial_sync_settings = settings.read(cx).current.clone();
        cx.spawn_in(window, async move |ws, cx| {
            while let Ok(ev) = sync_rx.recv().await {
                let _ = cx.update(|window, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        let lang = this.language;
                        match ev {
                            SyncUiEvent::Changed => {}
                            SyncUiEvent::TestSucceeded { message } => {
                                crate::notify::success(message, window, cx);
                            }
                            SyncUiEvent::TestFailed { message } => {
                                crate::notify::error(message, window, cx);
                            }
                            SyncUiEvent::Pushed {
                                timestamp,
                                content_hash,
                                device_id,
                                silent,
                            } => {
                                let _ = this.settings.update(cx, |store, cx| {
                                    let res = store.update(|s| {
                                        s.sync.last_sync_at = Some(timestamp);
                                        s.sync.last_sync_hash = content_hash;
                                        s.sync.device_id = device_id;
                                    });
                                    if res.is_ok() {
                                        cx.notify();
                                    }
                                });
                                if !silent {
                                    crate::notify::success(
                                        lang.text(
                                            "Configuration uploaded to cloud.",
                                            "配置已上传至云端。",
                                        ),
                                        window,
                                        cx,
                                    );
                                }
                            }
                            SyncUiEvent::Pulled {
                                settings: remote,
                                timestamp,
                                device_id,
                                strategy,
                                silent,
                            } => {
                                let mut apply_result = Ok(Default::default());
                                let save_res = this.settings.update(cx, |store, cx| {
                                    let res = store.update(|s| {
                                        apply_result = apply_remote_settings(s, *remote, strategy);
                                        if apply_result.is_ok() {
                                            s.sync.last_sync_at = Some(timestamp);
                                            s.sync.last_sync_hash = compute_snapshot_hash(s);
                                            s.sync.device_id = device_id;
                                        }
                                    });
                                    if res.is_ok() && apply_result.is_ok() {
                                        cx.notify();
                                    }
                                    res
                                });
                                match (save_res, apply_result) {
                                    (Ok(()), Ok(stats)) => {
                                        if let Some((win_handle, prefs)) = &this.settings_window {
                                            let prefs = prefs.clone();
                                            if win_handle
                                                .update(cx, |_, win, cx| {
                                                    prefs.update(cx, |p, cx| {
                                                        p.sync_from_store(win, cx);
                                                    });
                                                })
                                                .is_err()
                                            {
                                                this.settings_window = None;
                                            }
                                        }
                                        if !silent {
                                            let msg = match lang {
                                                Language::English => format!(
                                                    "Synced from cloud ({} hosts, {} snippets, {} tunnels).",
                                                    stats.hosts, stats.snippets, stats.tunnels
                                                ),
                                                Language::ChineseSimplified => format!(
                                                    "已从云端拉取配置（{} 台主机、{} 个片段、{} 条隧道）。",
                                                    stats.hosts, stats.snippets, stats.tunnels
                                                ),
                                            };
                                            crate::notify::success(msg, window, cx);
                                        }
                                    }
                                    (Err(err), _) | (_, Err(err)) => {
                                        if !silent {
                                            crate::notify::error(err, window, cx);
                                        }
                                    }
                                }
                            }
                            SyncUiEvent::UpToDate { timestamp, silent } => {
                                let _ = this.settings.update(cx, |store, cx| {
                                    let res = store.update(|s| {
                                        s.sync.last_sync_at = Some(timestamp);
                                    });
                                    if res.is_ok() {
                                        cx.notify();
                                    }
                                });
                                if !silent {
                                    crate::notify::info(
                                        lang.text(
                                            "Configuration is already up to date.",
                                            "配置已是最新，无需同步。",
                                        ),
                                        window,
                                        cx,
                                    );
                                }
                            }
                            SyncUiEvent::Failed { message, silent } => {
                                if !silent {
                                    crate::notify::error(message, window, cx);
                                }
                            }
                        }
                        if let Some((win_handle, prefs)) = &this.settings_window {
                            let prefs = prefs.clone();
                            if win_handle
                                .update(cx, |_, _, cx| {
                                    prefs.update(cx, |p, cx| p.notify_sync(cx));
                                })
                                .is_err()
                            {
                                this.settings_window = None;
                            }
                        }
                        cx.notify();
                    });
                });
            }
        })
        .detach();

        if initial_sync_settings.sync.auto_sync && initial_sync_settings.sync.is_configured() {
            let sync_bg = Arc::clone(&sync_manager);
            let delay = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(2));
            cx.background_spawn(async move {
                delay.await;
                sync_bg.sync_now(initial_sync_settings, true);
            })
            .detach();
        }

        let session_writer = settings
            .read(cx)
            .config_dir()
            .map(|dir| SessionWriter::start(dir.to_owned()));
        let session_shutdown = cx.on_app_quit(|this, cx| {
            this.finish_session(cx);
            std::future::ready(())
        });

        let mut this = Self {
            focus: cx.focus_handle(),
            vault_section: VaultSection::Hosts,
            selected_group: None,
            tabs: Vec::new(),
            active: 0,
            last_local_cwd: None,
            next_tab: 1,
            tab_scroll: ScrollHandle::new(),
            dragging_tab_id: None,
            tab_drop_target: None,
            tab_context_menu: None,
            settings,
            session_writer,
            hosts: None,
            keychain: None,
            snippets: None,
            tunnels: None,
            mcp_monitor,
            agent_bus,
            updater,
            sync_manager,
            auto_sync_gen: 0,
            settings_window: None,
            quick_connect: None,
            file_drawer: None,
            quick_connect_open: false,
            worktree_modal_open: false,
            worktree_branch_input: None,
            worktree_repo_root: None,
            _worktree_sub: None,
            new_tab_menu_open: false,
            new_tab_menu_pos: None,
            tools_menu_open: false,
            right_drawer: None,
            docker_filter: DockerFilter::All,
            docker_logs: None,
            telemetry_open: false,
            monitored_terminal: None,
            last_window_width: initial_width,
            theme,
            font_family,
            language,
            opacity,
            terminal_config,
            _settings_updates: settings_updates,
            _session_shutdown: session_shutdown,
            _hosts_events: None,
            _snippets_events: None,
            _quick_connect_events: None,
            _file_drawer_events: None,
            _window_bounds: window_bounds,
        };
        this.restore_session(window, cx);
        if this.tabs.is_empty() {
            this.new_tab(window, cx);
        }
        this.sync_agent_bus(cx);
        if !this.tabs.is_empty() {
            let ws_init = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                let _ = ws_init.update(cx, |this, cx| {
                    this.scroll_active_tab_into_view();
                    cx.notify();
                });
            });
        }
        this
    }

    fn is_active_vault(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.is_vault)
    }

    fn vault_tab_index(&self) -> Option<usize> {
        self.tabs.iter().position(|t| t.is_vault)
    }

    fn snapshot_session(&self, cx: &Context<Self>) -> SavedSession {
        let mut active_terminal_idx = 0usize;
        let mut tabs = Vec::new();
        for (idx, tab) in self.tabs.iter().enumerate() {
            if tab.is_vault {
                continue;
            }
            if idx == self.active {
                active_terminal_idx = tabs.len();
            }
            tabs.push(SavedTab::Terminal {
                panes: tab
                    .panes
                    .iter()
                    .map(|pane| {
                        let session = pane.terminal.read(cx);
                        match session.host_profile() {
                            Some(host) => SavedPane::Host {
                                host: SavedHostRef::from_host(host),
                            },
                            None => SavedPane::Local {
                                cwd: session.cwd().map(str::to_owned),
                            },
                        }
                    })
                    .collect(),
                active_pane: tab.active_pane,
            });
        }
        SavedSession {
            tabs,
            active: active_terminal_idx,
            in_vault: false,
        }
    }

    fn save_session(&self, cx: &Context<Self>) {
        if let Some(writer) = &self.session_writer {
            writer.queue(self.snapshot_session(cx));
        }
    }

    fn finish_session(&mut self, cx: &Context<Self>) {
        if let Err(error) = self.settings.read(cx).flush_pending() {
            eprintln!("{error}");
        }
        if let Some(writer) = self.session_writer.take() {
            writer.finish(self.snapshot_session(cx));
        }
    }

    fn restore_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = self
            .settings
            .read(cx)
            .config_dir()
            .map(std::path::Path::to_path_buf)
        else {
            return;
        };
        let Some(saved) = SavedSession::load_from_dir(&dir) else {
            return;
        };
        if saved.tabs.is_empty() {
            return;
        }

        let terminal_config = self.terminal_config.clone();

        for tab in saved.tabs {
            let SavedTab::Terminal { panes, active_pane } = tab else {
                continue;
            };
            let mut restored_panes = Vec::new();
            for pane in panes {
                let terminal = match pane {
                    SavedPane::Local { cwd } => {
                        let cfg = terminal_config.clone();
                        let shell = self.settings.read(cx).current.shell.clone();
                        let preferred_cwd = cwd.map(PathBuf::from);
                        cx.new(|cx| TerminalSession::local_with_cwd(cfg, &shell, preferred_cwd, cx))
                    }
                    SavedPane::Host { host } => {
                        let settings = &self.settings.read(cx).current;
                        let Some(host_profile) = host.resolve(&settings.hosts) else {
                            continue;
                        };
                        let (host, route) = SshRoute::prepare(&host_profile, settings);
                        let cfg = terminal_config.clone();
                        cx.new(|cx| TerminalSession::ssh(cfg, host, route, window, cx))
                    }
                };
                let pane_entry = self.make_pane(terminal, window, cx);
                restored_panes.push(pane_entry);
            }
            if !restored_panes.is_empty() {
                let id = self.alloc_tab_id();
                let active_pane = active_pane.min(restored_panes.len() - 1);
                self.tabs.push(Tab {
                    id,
                    is_vault: false,
                    panes: restored_panes,
                    active_pane,
                });
            }
        }

        if !self.tabs.is_empty() {
            self.active = saved.active.min(self.tabs.len() - 1);
            self.sync_last_local_cwd(cx);
            self.restore_active_focus(window, cx);
            self.sync_file_drawer(window, cx);
        }
        self.save_session(cx);
    }

    fn alloc_tab_id(&mut self) -> u64 {
        let id = self.next_tab;
        self.next_tab += 1;
        id
    }

    fn scroll_active_tab_into_view(&self) {
        if self.active < self.tabs.len() {
            self.tab_scroll.scroll_to_item(self.active);
        }
    }

    fn on_tail_tab_drag_move(
        &mut self,
        event: &DragMoveEvent<DraggedTab>,
        cx: &mut Context<Self>,
    ) {
        if !event.bounds.contains(&event.event.position) {
            return;
        }
        let dragged_id = event.drag(cx).tab_id;
        let next_target = self
            .tabs
            .last()
            .and_then(|last| self.tab_drop_target_for(dragged_id, last.id, true));
        if self.tab_drop_target != next_target || self.dragging_tab_id != Some(dragged_id) {
            self.dragging_tab_id = Some(dragged_id);
            self.tab_drop_target = next_target;
            cx.notify();
        }
    }

    fn on_tail_tab_drop(&mut self, drag: &DraggedTab, cx: &mut Context<Self>) {
        if let Some(last_id) = self.tabs.last().map(|t| t.id) {
            self.reorder_tab(drag.tab_id, last_id, true, cx);
        } else {
            self.dragging_tab_id = None;
            self.tab_drop_target = None;
            cx.notify();
        }
    }

    fn active_terminal(&self) -> Option<Entity<TerminalSession>> {
        let tab = self.tabs.get(self.active)?;
        tab.panes
            .get(tab.active_pane)
            .or_else(|| tab.panes.first())
            .map(|p| p.terminal.clone())
    }

    fn active_local_cwd(&self, cx: &App) -> Option<PathBuf> {
        let terminal = self.active_terminal()?;
        let session = terminal.read(cx);
        if session.is_ssh() {
            return None;
        }
        resolve_new_local_tab_cwd(session.cwd(), None)
    }

    fn sync_last_local_cwd(&mut self, cx: &App) {
        if let Some(cwd) = self.active_local_cwd(cx) {
            self.last_local_cwd = Some(cwd);
        }
    }

    fn preferred_new_local_tab_cwd(&self, cx: &App) -> Option<PathBuf> {
        let active_cwd = self.active_terminal().and_then(|terminal| {
            let session = terminal.read(cx);
            if session.is_ssh() {
                None
            } else {
                session.cwd().map(str::to_owned)
            }
        });
        resolve_new_local_tab_cwd(active_cwd.as_deref(), self.last_local_cwd.as_deref())
    }

    fn make_pane(
        &self,
        terminal: Entity<TerminalSession>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TerminalPane {
        let events = cx.subscribe_in(&terminal, window, |this, term, event, window, cx| {
            match event {
                TerminalSessionEvent::Notification { title, body } => {
                    this.on_terminal_notification(term, title.clone(), body.clone(), window, cx);
                }
                TerminalSessionEvent::CwdChanged => {
                    if this.active_terminal().is_some_and(|a| a == *term) {
                        this.sync_last_local_cwd(cx);
                        this.sync_file_drawer(window, cx);
                    }
                    this.sync_agent_bus(cx);
                    this.save_session(cx);
                    cx.notify();
                }
                TerminalSessionEvent::SshConnected => {
                    if this.active_terminal().is_some_and(|active| active == *term) {
                        this.sync_file_drawer(window, cx);
                    }
                    cx.notify();
                }
                TerminalSessionEvent::StateChanged => {
                    this.sync_agent_bus(cx);
                    cx.notify();
                }
                TerminalSessionEvent::Exited => {
                    this.close_terminal(term, window, cx);
                }
                TerminalSessionEvent::OpenPath(path) => {
                    this.right_drawer = Some(RightDrawer::Files);
                    this.sync_file_drawer(window, cx);
                    let path_owned = path.clone();
                    this.ensure_file_drawer(window, cx)
                        .update(cx, |drawer, cx| drawer.focus_path(&path_owned, cx));
                    cx.notify();
                }
                TerminalSessionEvent::ToastInfo(msg) => {
                    crate::notify::info(msg.clone(), window, cx);
                }
                TerminalSessionEvent::ToastError(msg) => {
                    crate::notify::error(msg.clone(), window, cx);
                }
            }
        });
        TerminalPane {
            terminal,
            _events: events,
        }
    }

    fn on_terminal_notification(
        &mut self,
        term: &Entity<TerminalSession>,
        title: Option<String>,
        body: String,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_focused = !self.is_active_vault()
            && self.active_terminal().is_some_and(|active| active == *term)
            && crate::platform::is_app_active();
        let display_title = title
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| term.read(cx).title().to_owned());
        term.update(cx, |t, cx| {
            t.apply_agent_notification(title, body.clone(), !is_focused, cx);
        });
        if !crate::platform::is_app_active() {
            crate::platform::send_os_notification(&display_title, &body);
        }
        self.sync_agent_bus(cx);
        self.scroll_active_tab_into_view();
        cx.notify();
    }

    fn sync_agent_bus(&self, cx: &Context<Self>) {
        let mut snapshots: Vec<AgentSessionSnapshot> = Vec::new();
        for tab in &self.tabs {
            for pane in &tab.panes {
                snapshots.push(pane.terminal.read(cx).snapshot());
            }
        }
        self.agent_bus.update_sessions(snapshots);
    }

    fn find_terminal_by_session_id(
        &self,
        session_id: Option<&str>,
        cx: &Context<Self>,
    ) -> Option<Entity<TerminalSession>> {
        if let Some(id) = session_id {
            for tab in &self.tabs {
                for pane in &tab.panes {
                    if pane.terminal.read(cx).session_id() == id {
                        return Some(pane.terminal.clone());
                    }
                }
            }
            return None;
        }
        self.active_terminal()
    }

    fn handle_agent_command(
        &mut self,
        cmd: AgentControlCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match cmd {
            AgentControlCommand::Notify {
                session_id,
                title,
                body,
            } => {
                if let Some(term) = self.find_terminal_by_session_id(session_id.as_deref(), cx) {
                    self.on_terminal_notification(&term, title, body, window, cx);
                } else if session_id.is_none() {
                    crate::platform::send_os_notification(
                        title.as_deref().unwrap_or("Portus"),
                        &body,
                    );
                }
            }
            AgentControlCommand::SetStatus {
                session_id,
                state,
                message,
                progress,
            } => {
                if let Some(term) = self.find_terminal_by_session_id(session_id.as_deref(), cx) {
                    term.update(cx, |t, cx| {
                        t.apply_agent_status(&state, message, progress, cx);
                    });
                    self.sync_agent_bus(cx);
                    cx.notify();
                }
            }
            AgentControlCommand::SplitPane { cwd } => {
                self.open_split_pane_with_cwd(cwd.map(PathBuf::from), window, cx);
            }
            AgentControlCommand::OpenFile { path } => {
                self.right_drawer = Some(RightDrawer::Files);
                self.sync_file_drawer(window, cx);
                self.ensure_file_drawer(window, cx)
                    .update(cx, |drawer, cx| drawer.focus_path(&path, cx));
                cx.notify();
            }
        }
    }

    fn unread_attention_count(&self, cx: &Context<Self>) -> usize {
        self.tabs
            .iter()
            .flat_map(|tab| &tab.panes)
            .filter(|pane| pane.terminal.read(cx).unread_attention())
            .count()
    }

    fn jump_next_attention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        let total = self.tabs.len();
        let start = self.active.min(total.saturating_sub(1));
        for offset in 0..total {
            let idx = (start + offset) % total;
            let tab = &mut self.tabs[idx];
            if let Some(pidx) = tab
                .panes
                .iter()
                .position(|p| p.terminal.read(cx).unread_attention())
            {
                self.active = idx;
                self.telemetry_open = false;
                tab.active_pane = pidx;
                tab.panes[pidx].terminal.update(cx, |t, cx| {
                    t.clear_attention(cx);
                    t.focus_handle().focus(window, cx);
                });
                self.sync_last_local_cwd(cx);
                self.sync_file_drawer(window, cx);
                self.sync_agent_bus(cx);
                self.save_session(cx);
                self.scroll_active_tab_into_view();
                cx.notify();
                return;
            }
        }
    }

    fn spawn_local_tab_in_cwd(
        &mut self,
        cwd: Option<PathBuf>,
        activate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cfg = self.terminal_config.clone();
        let shell = self.settings.read(cx).current.shell.clone();
        let terminal = cx.new(|cx| TerminalSession::local_with_cwd(cfg, &shell, cwd, cx));
        let pane = self.make_pane(terminal.clone(), window, cx);
        let id = self.alloc_tab_id();
        self.tabs.push(Tab {
            id,
            is_vault: false,
            panes: vec![pane],
            active_pane: 0,
        });
        if activate {
            self.active = self.tabs.len() - 1;
            self.telemetry_open = false;
            terminal.read(cx).focus_handle().focus(window, cx);
            self.sync_last_local_cwd(cx);
            self.sync_file_drawer(window, cx);
            self.scroll_active_tab_into_view();
        }
        self.sync_agent_bus(cx);
        self.save_session(cx);
        cx.notify();
    }

    fn spawn_local_tab(&mut self, activate: bool, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = self.preferred_new_local_tab_cwd(cx);
        self.spawn_local_tab_in_cwd(cwd, activate, window, cx);
    }

    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.spawn_local_tab(true, window, cx);
    }

    fn connect_host(&mut self, host: HostProfile, window: &mut Window, cx: &mut Context<Self>) {
        let (resolved, route) = SshRoute::prepare(&host, &self.settings.read(cx).current);
        if host.id > 0 {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let target_id = host.id;
            let _ = self.settings.update(cx, |store, cx| {
                let _ = store.update(|s| {
                    if let Some(h) = s.hosts.iter_mut().find(|h| h.id == target_id) {
                        h.last_connected = Some(now);
                    }
                });
                cx.notify();
            });
        }
        let cfg = self.terminal_config.clone();
        let terminal = cx.new(|cx| TerminalSession::ssh(cfg, resolved, route, window, cx));
        let pane = self.make_pane(terminal.clone(), window, cx);
        let id = self.alloc_tab_id();
        self.tabs.push(Tab {
            id,
            is_vault: false,
            panes: vec![pane],
            active_pane: 0,
        });
        self.active = self.tabs.len() - 1;
        self.telemetry_open = false;
        terminal.read(cx).focus_handle().focus(window, cx);
        self.sync_last_local_cwd(cx);
        self.sync_file_drawer(window, cx);
        self.sync_agent_bus(cx);
        self.save_session(cx);
        self.scroll_active_tab_into_view();
        cx.notify();
    }

    fn open_split_pane_with_cwd(
        &mut self,
        preferred_cwd: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_active_vault() {
            return;
        }
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let panes = &tab.panes;
        if panes.len() >= 2 {
            return;
        }
        let (host_opt, inherited_cwd) = panes
            .first()
            .map(|p| {
                let t = p.terminal.read(cx);
                (t.host_profile().cloned(), t.cwd().map(PathBuf::from))
            })
            .unwrap_or((None, None));
        let cfg = self.terminal_config.clone();

        let new_term = if let Some(host) = host_opt {
            let (resolved, route) = SshRoute::prepare(&host, &self.settings.read(cx).current);
            cx.new(|cx| TerminalSession::ssh(cfg, resolved, route, window, cx))
        } else {
            let shell = self.settings.read(cx).current.shell.clone();
            let cwd = preferred_cwd.or(inherited_cwd);
            cx.new(|cx| TerminalSession::local_with_cwd(cfg, &shell, cwd, cx))
        };
        let pane = self.make_pane(new_term.clone(), window, cx);
        if let Some(Tab {
            panes, active_pane, ..
        }) = self.tabs.get_mut(self.active)
        {
            panes.push(pane);
            *active_pane = panes.len() - 1;
        }
        new_term.read(cx).focus_handle().focus(window, cx);
        self.sync_last_local_cwd(cx);
        self.sync_agent_bus(cx);
        self.save_session(cx);
        cx.notify();
    }

    fn toggle_split_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_active_vault() {
            return;
        }
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let Tab {
            panes, active_pane, ..
        } = tab;
        if panes.len() >= 2 {
            let removed = panes.pop();
            if let Some(pane) = removed {
                pane.terminal.update(cx, |t, cx| t.shutdown(cx));
            }
            *active_pane = 0;
            if let Some(first) = panes.first() {
                first.terminal.read(cx).focus_handle().focus(window, cx);
            }
            self.sync_last_local_cwd(cx);
            self.sync_agent_bus(cx);
            self.save_session(cx);
            cx.notify();
            return;
        }
        self.open_split_pane_with_cwd(None, window, cx);
    }

    fn open_sftp(&mut self, host: HostProfile, window: &mut Window, cx: &mut Context<Self>) {
        if !supports_sftp(&host, &self.settings.read(cx).current.hosts) {
            let language = self.settings.read(cx).current.language;
            crate::notify::info(
                language.text(
                    "SFTP is unavailable for this host.",
                    "当前主机不支持 SFTP。",
                ),
                window,
                cx,
            );
            return;
        }
        // Prefer the active tab when the same host is open in several sessions.
        let matching_pane = std::iter::once(self.active)
            .chain((0..self.tabs.len()).filter(|&idx| idx != self.active))
            .find_map(|idx| {
                let tab = self.tabs.get(idx)?;
                let matches = |pane: &TerminalPane| {
                    pane.terminal
                        .read(cx)
                        .host_profile()
                        .is_some_and(|profile| {
                            profile.id == host.id
                                && profile.protocol == host.protocol
                                && profile.address == host.address
                                && profile.port == host.port
                                && profile.username == host.username
                                && profile.jump_host == host.jump_host
                                && profile.jump_host_id == host.jump_host_id
                                && profile.jump_relay_command == host.jump_relay_command
                        })
                };
                let pidx = if tab.panes.get(tab.active_pane).is_some_and(matches) {
                    tab.active_pane
                } else {
                    tab.panes.iter().position(matches)?
                };
                Some((idx, pidx))
            });
        self.ensure_file_drawer(window, cx)
            .update(cx, |drawer, cx| drawer.show_files(cx));
        self.right_drawer = Some(RightDrawer::Files);
        if let Some((idx, pidx)) = matching_pane {
            self.tabs[idx].active_pane = pidx;
            self.select_tab(idx, window, cx);
        } else {
            self.connect_host(host, window, cx);
        }
    }

    fn run_snippet(&mut self, snippet: &Snippet, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_active_vault() || self.active_terminal().is_none() {
            if let Some(term_idx) = self.tabs.iter().position(|t| !t.is_vault) {
                self.active = term_idx;
                self.sync_last_local_cwd(cx);
                self.scroll_active_tab_into_view();
            } else {
                self.new_tab(window, cx);
            }
        }
        if let Some(terminal) = self.active_terminal() {
            let payload = snippet.payload();
            terminal.update(cx, |session, cx| {
                session.send_bytes(&payload, cx);
                session.focus_handle().focus(window, cx);
            });
        }
        cx.notify();
    }

    fn sync_telemetry_active(&mut self, next: Option<Entity<TerminalSession>>, cx: &App) {
        if self.monitored_terminal == next {
            return;
        }
        if let Some(previous) = self.monitored_terminal.take() {
            previous.read(cx).set_telemetry_active(false);
        }
        if let Some(terminal) = &next {
            terminal.read(cx).set_telemetry_active(true);
        }
        self.monitored_terminal = next;
    }

    fn trim_inactive_tabs(&self, cx: &mut Context<Self>) {
        for (idx, tab) in self.tabs.iter().enumerate() {
            if idx == self.active {
                continue;
            }
            for pane in &tab.panes {
                pane.terminal.update(cx, |t, cx| t.trim_ui_cache(cx));
            }
        }
    }

    /// Drops lazy Vault page entities when no Vault tab is open so their
    /// Input/Select/Slider states and CoreText buffers do not stay resident.
    /// (`tunnels` is preserved because it owns active port-forwarding handles.)
    fn release_vault_pages(&mut self) {
        self.hosts = None;
        self._hosts_events = None;
        self.keychain = None;
        self.snippets = None;
        self._snippets_events = None;
    }

    fn open_vault(&mut self, section: VaultSection, window: &mut Window, cx: &mut Context<Self>) {
        self.vault_section = section;
        self.telemetry_open = false;
        self.close_file_drawer(window, cx);
        if let Some(idx) = self.vault_tab_index() {
            self.active = idx;
        } else {
            let id = self.alloc_tab_id();
            self.tabs.push(Tab {
                id,
                is_vault: true,
                panes: Vec::new(),
                active_pane: 0,
            });
            self.active = self.tabs.len() - 1;
        }
        self.trim_inactive_tabs(cx);
        // Move focus off any hidden terminal so its cursor blink timer stops
        // and keystroke interception does not fire behind Vault.
        self.focus.focus(window, cx);
        self.scroll_active_tab_into_view();
        self.save_session(cx);
        crate::platform::reclaim_malloc_memory();
        cx.notify();
    }

    pub fn open_hosts(&mut self, _edit_id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_vault(VaultSection::Hosts, window, cx);
    }

    pub fn open_snippets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_vault(VaultSection::Snippets, window, cx);
    }

    pub fn open_tunnels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_vault(VaultSection::Tunnels, window, cx);
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_window(SettingsWindowTarget::Default, window, cx);
    }

    fn open_settings_window(
        &mut self,
        target: SettingsWindowTarget,
        main_window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((win_handle, prefs)) = self.settings_window.clone() {
            let (opacity, dark) = {
                let saved = &self.settings.read(cx).current;
                (saved.opacity, saved.theme.colors().dark)
            };
            let alive = win_handle.update(cx, |_, win, cx| {
                prefs.update(cx, |p, cx| match target {
                    SettingsWindowTarget::Default => {}
                    SettingsWindowTarget::About => p.open_about_tab(cx),
                    SettingsWindowTarget::McpApprovals => p.open_mcp_approvals_tab(cx),
                });
                show_window(win);
                win.activate_window();
                apply_window_style(win, opacity, dark, cx);
            });
            if alive.is_ok() {
                return;
            }
            self.settings_window = None;
        }

        let (initial_opacity, initial_dark, title) = {
            let saved = &self.settings.read(cx).current;
            (
                saved.opacity,
                saved.theme.colors().dark,
                saved.language.text("Settings", "设置").to_owned(),
            )
        };
        let initial_bg = window_background_appearance(initial_opacity);
        let bounds = Bounds::centered(None, size(px(820.), px(580.)), cx);
        let store = self.settings.clone();
        let mcp_monitor = Arc::clone(&self.mcp_monitor);
        let updater = Arc::clone(&self.updater);
        let sync_manager = Arc::clone(&self.sync_manager);
        let ws_weak = cx.entity().downgrade();
        let main_win_handle = main_window.window_handle();

        let opened = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: initial_bg,
                app_id: Some(env!("CARGO_PKG_NAME").into()),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    appears_transparent: cfg!(target_os = "macos"),
                    traffic_light_position: cfg!(target_os = "macos")
                        .then(|| point(px(20.), px(20.))),
                }),
                app_owns_titlebar_drag: cfg!(target_os = "macos"),
                window_min_size: Some(size(px(660.), px(460.))),
                ..Default::default()
            },
            cx,
            move |window, cx| {
                let prefs = cx.new(|cx| {
                    let mut p = Preferences::new(
                        store,
                        mcp_monitor,
                        updater,
                        sync_manager,
                        window,
                        cx,
                    );
                    match target {
                        SettingsWindowTarget::Default => {}
                        SettingsWindowTarget::About => p.open_about_tab(cx),
                        SettingsWindowTarget::McpApprovals => p.open_mcp_approvals_tab(cx),
                    }
                    p
                });
                cx.subscribe(&prefs, move |_, event, cx| match event {
                    PreferencesEvent::RestartToUpdate => {
                        let _ = main_win_handle.update(cx, |_, main_win, cx| {
                            let _ = ws_weak.update(cx, |ws, cx| {
                                ws.install_update_and_quit(main_win, cx);
                            });
                        });
                    }
                })
                .detach();
                prefs
            },
        );

        match opened {
            Ok((win_handle, prefs)) => {
                let any_handle: AnyWindowHandle = win_handle.into();
                let _ = any_handle.update(cx, |_, win, cx| {
                    win.activate_window();
                    apply_window_style(win, initial_opacity, initial_dark, cx);
                });
                self.settings_window = Some((any_handle, prefs));
            }
            Err(err) => {
                crate::notify::error(format!("Could not open Settings: {err:#}"), main_window, cx);
            }
        }
    }

    fn ensure_hosts(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<HostsPage> {
        if let Some(hosts) = &self.hosts {
            return hosts.clone();
        }
        let hosts = cx.new(|cx| HostsPage::new(self.settings.clone(), window, cx));
        let sub = cx.subscribe_in(&hosts, window, |this, _, event, window, cx| match event {
            HostsEvent::Connect(host) => this.connect_host(host.clone(), window, cx),
            HostsEvent::OpenSftp(host) => this.open_sftp(host.clone(), window, cx),
        });
        self.hosts = Some(hosts.clone());
        self._hosts_events = Some(sub);
        hosts
    }

    fn ensure_keychain(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<KeychainPage> {
        if let Some(keychain) = &self.keychain {
            return keychain.clone();
        }
        let keychain = cx.new(|cx| KeychainPage::new(self.settings.clone(), window, cx));
        self.keychain = Some(keychain.clone());
        keychain
    }

    fn ensure_snippets(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SnippetsPage> {
        if let Some(snippets) = &self.snippets {
            return snippets.clone();
        }
        let snippets = cx.new(|cx| SnippetsPage::new(self.settings.clone(), window, cx));
        let sub = cx.subscribe_in(&snippets, window, |this, _, event, window, cx| match event {
            SnippetsEvent::Run(snippet) => this.run_snippet(snippet, window, cx),
        });
        self.snippets = Some(snippets.clone());
        self._snippets_events = Some(sub);
        snippets
    }

    fn ensure_tunnels(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TunnelsPage> {
        if let Some(tunnels) = &self.tunnels {
            return tunnels.clone();
        }
        let tunnels = cx.new(|cx| TunnelsPage::new(self.settings.clone(), window, cx));
        self.tunnels = Some(tunnels.clone());
        tunnels
    }

    fn ensure_quick_connect(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<QuickConnectPalette> {
        if let Some(quick_connect) = &self.quick_connect {
            return quick_connect.clone();
        }
        let quick_connect =
            cx.new(|cx| QuickConnectPalette::new(self.settings.clone(), window, cx));
        let sub = cx.subscribe_in(&quick_connect, window, |this, _, event, window, cx| {
            this.quick_connect_open = false;
            this.quick_connect = None;
            this._quick_connect_events = None;
            match event {
                QuickConnectEvent::ConnectHost(host) => {
                    this.connect_host(host.clone(), window, cx);
                }
                QuickConnectEvent::RunSnippet(snippet) => {
                    this.run_snippet(snippet, window, cx);
                }
                QuickConnectEvent::NewLocalTab => this.new_tab(window, cx),
                QuickConnectEvent::NewGitWorktree => this.open_worktree_modal(window, cx),
                QuickConnectEvent::ToggleSplitPane => this.toggle_split_pane(window, cx),
                QuickConnectEvent::ToggleFilesDrawer => {
                    this.toggle_right_drawer(RightDrawer::Files, window, cx);
                }
                QuickConnectEvent::ToggleSnippetsDrawer => {
                    this.toggle_right_drawer(RightDrawer::Snippets, window, cx);
                }
                QuickConnectEvent::ToggleDockerDrawer => {
                    if this
                        .active_terminal()
                        .is_some_and(|t| t.read(cx).is_ssh())
                    {
                        this.toggle_right_drawer(RightDrawer::Docker, window, cx);
                    }
                }
                QuickConnectEvent::ToggleTunnelsDrawer => {
                    this.toggle_tunnels_drawer(window, cx);
                }
                QuickConnectEvent::FindInTerminal => {
                    if let Some(terminal) = this.active_terminal() {
                        terminal.update(cx, |t, cx| t.toggle_search(window, cx));
                    }
                }
                QuickConnectEvent::JumpNextAttention => this.jump_next_attention(window, cx),
                QuickConnectEvent::OpenHosts => this.open_hosts(None, window, cx),
                QuickConnectEvent::OpenKeychain => {
                    this.open_vault(VaultSection::Keychain, window, cx);
                }
                QuickConnectEvent::OpenTunnels => this.open_tunnels(window, cx),
                QuickConnectEvent::OpenSnippets => this.open_snippets(window, cx),
                QuickConnectEvent::OpenSettings => this.open_settings(window, cx),
                QuickConnectEvent::ToggleThemeMode => {
                    let next_theme = match this.theme.mode() {
                        crate::theme::ThemeMode::Dark => Theme::Paper,
                        crate::theme::ThemeMode::Light => Theme::Graphite,
                    };
                    let _ = this.settings.update(cx, |store, cx| {
                        if store.update(|s| s.theme = next_theme).is_ok() {
                            cx.notify();
                        }
                    });
                    this.restore_active_focus(window, cx);
                }
                QuickConnectEvent::Close => this.restore_active_focus(window, cx),
            }
            cx.notify();
        });
        self.quick_connect = Some(quick_connect.clone());
        self._quick_connect_events = Some(sub);
        quick_connect
    }

    fn open_worktree_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn create_git_worktree_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn render_worktree_modal(&self, colors: Colors, cx: &mut Context<Self>) -> Option<impl IntoElement> {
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

    fn ensure_file_drawer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<FileDrawer> {
        if let Some(file_drawer) = &self.file_drawer {
            return file_drawer.clone();
        }
        let file_drawer = cx.new(|cx| FileDrawer::new(self.settings.clone(), window, cx));
        let sub = cx.subscribe_in(&file_drawer, window, |this, _, event, window, cx| match event {
            FileDrawerEvent::InsertPath(path) => {
                if let Some(terminal) = this.active_terminal() {
                    let escaped = shell_words::quote(&path).into_owned();
                    let bytes = format!("{escaped} ").into_bytes();
                    terminal.update(cx, |session, cx| {
                        session.send_bytes(&bytes, cx);
                        session.focus_handle().focus(window, cx);
                    });
                }
            }
        });
        self.file_drawer = Some(file_drawer.clone());
        self._file_drawer_events = Some(sub);
        file_drawer
    }

    pub fn open_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_window(SettingsWindowTarget::About, window, cx);
    }

    pub fn open_mcp_approvals(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_window(SettingsWindowTarget::McpApprovals, window, cx);
    }

    pub(crate) fn resolve_mcp_approval(
        &mut self,
        id: u64,
        approved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = self.language;
        if let Some(req) = self.mcp_monitor.resolve_approval(id, approved) {
            let msg = if approved {
                format!(
                    "{} {} ({})",
                    language.text("Approved command for", "已批准执行："),
                    req.client,
                    req.host
                )
            } else {
                format!(
                    "{} {}",
                    language.text("Denied request from", "已拒绝请求："),
                    req.client
                )
            };
            crate::notify::info(msg, window, cx);
        }
        if let Some((win_handle, prefs)) = &self.settings_window {
            let prefs = prefs.clone();
            if win_handle
                .update(cx, |_, _, cx| {
                    prefs.update(cx, |p, cx| p.notify_mcp(cx));
                })
                .is_err()
            {
                self.settings_window = None;
            }
        }
        cx.notify();
    }

    pub fn open_updates_and_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_updates(window, cx);
        self.updater.check_for_updates(false);
    }

    pub fn install_update_and_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let should_quit = matches!(self.updater.status(), UpdateStatus::ReadyToRestart { .. });
        match self.updater.launch_installer_and_prepare_quit() {
            Ok(()) => {
                if should_quit {
                    self.finish_session(cx);
                    if let Some(tunnels) = &self.tunnels {
                        tunnels.update(cx, |t, _| t.shutdown_all());
                    }
                    for tab in &self.tabs {
                        for pane in &tab.panes {
                            pane.terminal.update(cx, |t, cx| t.shutdown(cx));
                        }
                    }
                    cx.quit();
                }
            }
            Err(err) => {
                crate::notify::error(err, window, cx);
            }
        }
    }

    fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.tabs.len() {
            self.active = index;
            self.telemetry_open = false;
            if self.is_active_vault() {
                self.close_file_drawer(window, cx);
            }
            self.trim_inactive_tabs(cx);
            if let Some(term) = self.active_terminal() {
                term.update(cx, |t, cx| t.clear_attention(cx));
            }
            self.restore_active_focus(window, cx);
            self.sync_last_local_cwd(cx);
            self.sync_file_drawer(window, cx);
            self.sync_agent_bus(cx);
            self.save_session(cx);
            self.scroll_active_tab_into_view();
            crate::platform::reclaim_malloc_memory();
            cx.notify();
        }
    }

    fn step_tab(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        let next = if backward {
            (self.active + self.tabs.len() - 1) % self.tabs.len()
        } else {
            (self.active + 1) % self.tabs.len()
        };
        self.select_tab(next, window, cx);
    }

    fn close_terminal(
        &mut self,
        terminal: &Entity<TerminalSession>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((tab_idx, pane_idx)) = self.tabs.iter().enumerate().find_map(|(t_idx, tab)| {
            tab.panes
                .iter()
                .position(|pane| pane.terminal == *terminal)
                .map(|p_idx| (t_idx, p_idx))
        }) else {
            return;
        };

        if self.tabs[tab_idx].panes.len() <= 1 {
            self.close_tab(tab_idx, window, cx);
            return;
        }

        let removed = self.tabs[tab_idx].panes.remove(pane_idx);
        removed.terminal.update(cx, |t, cx| t.shutdown(cx));
        let tab = &mut self.tabs[tab_idx];
        tab.active_pane = active_after_close(tab.active_pane, pane_idx, tab.panes.len());
        if self.active == tab_idx {
            self.telemetry_open = false;
            self.restore_active_focus(window, cx);
            self.sync_last_local_cwd(cx);
            self.sync_file_drawer(window, cx);
        }
        self.sync_agent_bus(cx);
        self.save_session(cx);
        cx.notify();
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.dragging_tab_id = None;
        self.tab_drop_target = None;
        self.tab_context_menu = None;
        if index == self.active {
            self.telemetry_open = false;
        }
        let removed = self.tabs.remove(index);
        if removed.is_vault {
            self.release_vault_pages();
        }
        for pane in &removed.panes {
            if self
                .docker_logs
                .as_ref()
                .is_some_and(|st| st.session == pane.terminal)
            {
                self.docker_logs = None;
            }
            pane.terminal.update(cx, |t, cx| t.shutdown(cx));
        }
        if self.tabs.is_empty() {
            self.active = 0;
            self.telemetry_open = false;
            self.close_window(window, cx);
            return;
        }
        self.active = active_after_close(self.active, index, self.tabs.len());
        self.restore_active_focus(window, cx);
        self.scroll_active_tab_into_view();
        self.sync_last_local_cwd(cx);
        self.sync_file_drawer(window, cx);
        self.sync_agent_bus(cx);
        self.save_session(cx);
        crate::platform::reclaim_malloc_memory();
        cx.notify();
    }

    fn close_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.is_empty() {
            self.close_tab(self.active, window, cx);
        }
    }

    fn reorder_tab(
        &mut self,
        dragged_id: u64,
        target_id: u64,
        insert_after: bool,
        cx: &mut Context<Self>,
    ) {
        self.dragging_tab_id = None;
        self.tab_drop_target = None;
        let Some(from) = self.tabs.iter().position(|t| t.id == dragged_id) else {
            cx.notify();
            return;
        };
        let Some(target) = self.tabs.iter().position(|t| t.id == target_id) else {
            cx.notify();
            return;
        };
        let dest = reorder_destination(from, target, insert_after);
        if dest == from {
            cx.notify();
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(dest, tab);
        self.active = active_after_move(self.active, from, dest);
        self.save_session(cx);
        self.scroll_active_tab_into_view();
        cx.notify();
    }

    fn tab_drop_target_for(
        &self,
        dragged_id: u64,
        target_id: u64,
        insert_after: bool,
    ) -> Option<TabDropTarget> {
        let from = self.tabs.iter().position(|t| t.id == dragged_id)?;
        let target = self.tabs.iter().position(|t| t.id == target_id)?;
        if reorder_destination(from, target, insert_after) == from {
            return None;
        }
        Some(TabDropTarget {
            target_id,
            insert_after,
        })
    }

    fn open_tab_context_menu(&mut self, tab_id: u64, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.tab_context_menu = Some((tab_id, pos));
        self.new_tab_menu_open = false;
        self.telemetry_open = false;
        cx.notify();
    }

    fn close_tab_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.tab_context_menu.take().is_some() {
            cx.notify();
        }
    }

    fn duplicate_tab(&mut self, tab_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let (host_opt, cwd) = {
            let tab = &self.tabs[idx];
            tab.panes
                .get(tab.active_pane)
                .or_else(|| tab.panes.first())
                .map(|p| {
                    let t = p.terminal.read(cx);
                    (t.host_profile().cloned(), t.cwd().map(PathBuf::from))
                })
                .unwrap_or((None, None))
        };
        let cfg = self.terminal_config.clone();
        let terminal = if let Some(host) = host_opt {
            let (resolved, route) = SshRoute::prepare(&host, &self.settings.read(cx).current);
            cx.new(|cx| TerminalSession::ssh(cfg, resolved, route, window, cx))
        } else {
            let shell = self.settings.read(cx).current.shell.clone();
            cx.new(|cx| TerminalSession::local_with_cwd(cfg, &shell, cwd, cx))
        };
        let pane = self.make_pane(terminal.clone(), window, cx);
        let id = self.alloc_tab_id();
        let insert_idx = idx + 1;
        self.tabs.insert(
            insert_idx,
            Tab {
                id,
                is_vault: false,
                panes: vec![pane],
                active_pane: 0,
            },
        );
        self.active = insert_idx;
        self.telemetry_open = false;
        terminal.read(cx).focus_handle().focus(window, cx);
        self.sync_last_local_cwd(cx);
        self.sync_file_drawer(window, cx);
        self.sync_agent_bus(cx);
        self.save_session(cx);
        self.scroll_active_tab_into_view();
        cx.notify();
    }

    fn toggle_split_for_tab(&mut self, tab_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        self.select_tab(idx, window, cx);
        self.toggle_split_pane(window, cx);
    }

    fn reconnect_tab(&mut self, tab_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        self.select_tab(idx, window, cx);
        if let Some(terminal) = self.active_terminal() {
            terminal.update(cx, |t, cx| t.reconnect(window, cx));
        }
    }

    fn close_tab_by_id(&mut self, tab_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) {
            self.close_tab(idx, window, cx);
        }
    }

    fn close_other_tabs(&mut self, keep_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(keep_idx) = self.tabs.iter().position(|t| t.id == keep_id) else {
            return;
        };
        if self.tabs.len() <= 1 {
            return;
        }
        self.dragging_tab_id = None;
        self.tab_drop_target = None;
        self.tab_context_menu = None;
        if self.active != keep_idx {
            self.telemetry_open = false;
        }
        let mut kept = None;
        let mut released_vault = false;
        for (idx, tab) in self.tabs.drain(..).enumerate() {
            if idx == keep_idx {
                kept = Some(tab);
            } else {
                if tab.is_vault {
                    released_vault = true;
                }
                for pane in tab.panes {
                    pane.terminal.update(cx, |t, cx| t.shutdown(cx));
                }
            }
        }
        if released_vault {
            self.release_vault_pages();
        }
        if let Some(tab) = kept {
            self.tabs.push(tab);
            self.active = 0;
            self.restore_active_focus(window, cx);
        } else {
            self.active = 0;
            self.telemetry_open = false;
        }
        self.sync_last_local_cwd(cx);
        self.sync_file_drawer(window, cx);
        self.sync_agent_bus(cx);
        self.save_session(cx);
        self.scroll_active_tab_into_view();
        cx.notify();
    }

    fn close_tabs_to_right(&mut self, tab_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        if idx + 1 >= self.tabs.len() {
            return;
        }
        self.dragging_tab_id = None;
        self.tab_drop_target = None;
        self.tab_context_menu = None;
        if self.active > idx {
            self.telemetry_open = false;
        }
        let removed: Vec<Tab> = self.tabs.drain(idx + 1..).collect();
        for tab in removed {
            if tab.is_vault {
                self.release_vault_pages();
            }
            for pane in tab.panes {
                pane.terminal.update(cx, |t, cx| t.shutdown(cx));
            }
        }
        self.active = active_after_close_right(self.active, idx);
        self.restore_active_focus(window, cx);
        self.sync_last_local_cwd(cx);
        self.sync_file_drawer(window, cx);
        self.sync_agent_bus(cx);
        self.save_session(cx);
        self.scroll_active_tab_into_view();
        cx.notify();
    }

    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_session(cx);
        if let Some((settings_win, _)) = self.settings_window.take() {
            let _ = settings_win.update(cx, |_, win, _| {
                if !hide_window(win) {
                    win.remove_window();
                }
            });
        }
        if let Some(tunnels) = &self.tunnels {
            tunnels.update(cx, |t, _| t.shutdown_all());
        }
        for tab in &self.tabs {
            for pane in &tab.panes {
                pane.terminal.update(cx, |t, cx| t.shutdown(cx));
            }
        }
        window.remove_window();
    }

    fn toggle_quick_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_connect_open = !self.quick_connect_open;
        if self.quick_connect_open {
            self.ensure_quick_connect(window, cx)
                .update(cx, |qc, cx| qc.focus_input(window, cx));
        } else {
            self.quick_connect = None;
            self._quick_connect_events = None;
            self.restore_active_focus(window, cx);
            crate::platform::reclaim_malloc_memory();
        }
        cx.notify();
    }

    fn close_file_drawer(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.right_drawer == Some(RightDrawer::Files) {
            self.right_drawer = None;
        }
        if let Some(drawer) = &self.file_drawer {
            drawer.update(cx, |drawer, _| {
                drawer.close_and_release();
            });
            crate::platform::reclaim_malloc_memory();
        }
    }

    fn toggle_right_drawer(
        &mut self,
        drawer: RightDrawer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.right_drawer == Some(drawer) {
            if drawer == RightDrawer::Files {
                self.close_file_drawer(window, cx);
            } else {
                self.right_drawer = None;
            }
        } else if drawer != RightDrawer::Files || self.file_drawer_terminal(cx).is_some() {
            if self.right_drawer == Some(RightDrawer::Files) {
                self.close_file_drawer(window, cx);
            }
            self.right_drawer = Some(drawer);
            if drawer == RightDrawer::Files {
                self.sync_file_drawer(window, cx);
            }
        }
        cx.notify();
    }

    fn toggle_tunnels_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = self
            .active_terminal()
            .and_then(|terminal| terminal.read(cx).host_profile().cloned());
        let Some(host) = host else {
            return;
        };
        if host.protocol != HostProtocol::Ssh {
            let language = self.language;
            crate::notify::info(
                language.text(
                    "Port forwarding is only supported for SSH hosts.",
                    "当前主机协议不支持端口转发。",
                ),
                window,
                cx,
            );
            return;
        }
        self.toggle_right_drawer(RightDrawer::Tunnels, window, cx);
    }

    fn file_drawer_terminal(&self, cx: &Context<Self>) -> Option<Entity<TerminalSession>> {
        if self.is_active_vault() {
            return None;
        }
        let all_hosts = &self.settings.read(cx).current.hosts;
        self.active_terminal().filter(|terminal| {
            terminal
                .read(cx)
                .host_profile()
                .is_none_or(|host| supports_sftp(host, all_hosts))
        })
    }

    fn sync_file_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.right_drawer != Some(RightDrawer::Files) {
            return;
        }
        let terminal = self.file_drawer_terminal(cx);
        let Some(terminal) = terminal else {
            self.right_drawer = None;
            if let Some(drawer) = &self.file_drawer {
                drawer.update(cx, |drawer, cx| {
                    drawer.sync_target(None, None, None, window, cx);
                });
            }
            return;
        };
        let (host, cwd) = {
            let t = terminal.read(cx);
            (t.host_profile().cloned(), t.cwd().map(str::to_owned))
        };
        let ssh_session = host.is_some().then_some(terminal);
        self.ensure_file_drawer(window, cx).update(cx, |drawer, cx| {
            drawer.sync_target(host.as_ref(), cwd.as_deref(), ssh_session, window, cx);
        });
    }

    fn restore_active_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_active_vault()
            && let Some(term) = self.active_terminal()
        {
            term.read(cx).focus_handle().focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
    }

    fn titlebar(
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
                let Tab {
                    panes,
                    active_pane,
                    ..
                } = tab;
                let any_attention = panes
                    .iter()
                    .any(|p| p.terminal.read(cx).unread_attention());
                let any_error = panes
                    .iter()
                    .any(|p| p.terminal.read(cx).agent_activity() == AgentActivity::Error);
                let active_prog = panes
                    .iter()
                    .map(|p| p.terminal.read(cx).progress())
                    .find(|p| p.is_active())
                    .unwrap_or(TerminalProgress::Hidden);
                let term = panes
                    .get(*active_pane)
                    .or_else(|| panes.first())
                    .map(|p| p.terminal.read(cx));
                let (is_ssh, connected, has_error, title) = match term {
                    Some(t) => (
                        t.is_ssh(),
                        t.is_connected(),
                        t.has_error(),
                        t.title().to_owned(),
                    ),
                    None => (false, false, false, "Terminal".into()),
                };
                let split_suffix = if panes.len() > 1 { " · 2" } else { "" };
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
                (format!("{title}{split_suffix}"), show_dot, dot, active_prog)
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
                        let Tab {
                            panes,
                            active_pane,
                            ..
                        } = tab;
                        let any_attention = panes
                            .iter()
                            .any(|p| p.terminal.read(cx).unread_attention());
                        let any_running = panes.iter().any(|p| {
                            p.terminal.read(cx).agent_activity() == AgentActivity::Running
                        });
                        let any_error = panes
                            .iter()
                            .any(|p| p.terminal.read(cx).agent_activity() == AgentActivity::Error);
                        let active_prog = panes
                            .iter()
                            .map(|p| p.terminal.read(cx).progress())
                            .find(|p| p.is_active())
                            .unwrap_or(TerminalProgress::Hidden);
                        let term = panes
                            .get(*active_pane)
                            .or_else(|| panes.first())
                            .map(|p| p.terminal.read(cx));
                        let (is_ssh, connected, has_error, title) = match term {
                            Some(t) => (
                                t.is_ssh(),
                                t.is_connected(),
                                t.has_error(),
                                t.title().to_owned(),
                            ),
                            None => (false, false, false, "Terminal".into()),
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
                        let split_suffix = if panes.len() > 1 { " · 2" } else { "" };
                        (
                            dot,
                            show,
                            format!("{title}{split_suffix}"),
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
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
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
                        .child(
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
                                .child(Icon::Close.render(px(9.5), colors.secondary)),
                        )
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

    fn render_tools_menu(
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
                    .is_some_and(|tab| tab.panes.len() > 1);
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
            .w(px(240.))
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
                    "tools-menu-split",
                    Icon::Split,
                    if is_split {
                        language.text("Close Split Pane", "关闭分屏").into()
                    } else {
                        language.text("Split Pane", "左右分屏").into()
                    },
                    Some("⌘D"),
                    is_split,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.tools_menu_open = false;
                    this.toggle_split_pane(window, cx);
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
            }));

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

    fn render_new_tab_menu(&self, colors: Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        let hosts = self.settings.read(cx).current.hosts.clone();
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
                    .children(if hosts.is_empty() {
                        vec![
                            div()
                                .px(px(8.))
                                .py(px(6.))
                                .text_size(px(11.5))
                                .line_height(px(15.))
                                .text_color(rgb(colors.muted))
                                .child(language.text("No saved hosts", "暂无已保存主机"))
                                .into_any_element(),
                        ]
                    } else {
                        hosts
                            .into_iter()
                            .enumerate()
                            .map(|(ix, host)| {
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
                            })
                            .collect()
                    }),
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

    fn render_tab_context_menu(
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
        let is_split = !is_vault_tab && tab.panes.len() > 1;
        let active_term = (!is_vault_tab)
            .then(|| {
                tab.panes
                    .get(tab.active_pane)
                    .or_else(|| tab.panes.first())
                    .map(|p| p.terminal.read(cx))
            })
            .flatten();
        let is_ssh = active_term.is_some_and(|t| t.is_ssh());
        let cwd = active_term.and_then(|t| t.cwd().map(str::to_owned));
        let can_close_others = self.tabs.len() > 1;
        let can_close_right = idx + 1 < self.tabs.len();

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

        let split_row = menu_item(
            "tab-ctx-split",
            Icon::Split,
            if is_split {
                language.text("Close Split", "关闭分屏")
            } else {
                language.text("Split Pane", "左右分屏")
            },
            !is_vault_tab,
        )
        .when(!is_vault_tab, |el| {
            el.on_click(cx.listener(move |this, _, window, cx| {
                this.close_tab_context_menu(cx);
                this.toggle_split_for_tab(tab_id, window, cx);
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

        let close_row = menu_item(
            "tab-ctx-close",
            Icon::Close,
            language.text("Close Tab", "关闭标签"),
            true,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.close_tab_context_menu(cx);
            this.close_tab_by_id(tab_id, window, cx);
        }));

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
            .child(duplicate_row)
            .child(split_row)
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

    fn vault_sidebar(&self, colors: Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let saved = &self.settings.read(cx).current;
        let language = saved.language;
        let hosts_count = saved.hosts.len();
        let kc_count = saved.keychain.len();
        let tunnels_count = saved.tunnels.len();
        let snippets_count = saved.snippets.len();

        let mut group_counts: BTreeMap<String, usize> = BTreeMap::new();
        for h in &saved.hosts {
            let g = h.group.trim();
            if !g.is_empty() {
                *group_counts.entry(g.to_owned()).or_insert(0) += 1;
            }
        }

        let dot_palette = [colors.success, colors.accent, colors.warning(), 0xbf5af2];

        div()
            .w(px(204.))
            .flex_shrink_0()
            .h_full()
            .bg(colors.content_bg(self.opacity))
            .p(px(8.))
            .pr_0()
            .flex()
            .child(
                div()
                    .size_full()
                    .rounded(px(16.))
                    .bg(colors.glass_island_bg(self.opacity))
                    .border_1()
                    .border_color(colors.glass_rim())
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
            .child(
                div()
                    .px(px(6.))
                    .pt(px(2.))
                    .pb(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(crate::icons::app_logo(px(26.)))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.foreground))
                            .child("Portus"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .px(px(8.))
                            .pb(px(4.))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.muted))
                            .child(language.text("RESOURCES", "资源")),
                    )
                    .child(
                        vault_nav_item(
                            "vnav-hosts",
                            Icon::Server,
                            language.text("Hosts", "主机"),
                            Some(hosts_count.to_string()),
                            self.vault_section == VaultSection::Hosts && self.selected_group.is_none(),
                            colors,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.vault_section = VaultSection::Hosts;
                            this.selected_group = None;
                            this.ensure_hosts(window, cx)
                                .update(cx, |h, cx| h.set_group_filter(None, cx));
                            cx.notify();
                        })),
                    )
                    .child(
                        vault_nav_item(
                            "vnav-keychain",
                            Icon::Key,
                            language.text("Keychain", "密钥库"),
                            Some(kc_count.to_string()),
                            self.vault_section == VaultSection::Keychain,
                            colors,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vault_section = VaultSection::Keychain;
                            cx.notify();
                        })),
                    )
                    .child(
                        vault_nav_item(
                            "vnav-tunnels",
                            Icon::Network,
                            language.text("Port Forwarding", "端口转发"),
                            Some(tunnels_count.to_string()),
                            self.vault_section == VaultSection::Tunnels,
                            colors,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vault_section = VaultSection::Tunnels;
                            cx.notify();
                        })),
                    )
                    .child(
                        vault_nav_item(
                            "vnav-snippets",
                            Icon::Code,
                            language.text("Snippets", "命令片段"),
                            Some(snippets_count.to_string()),
                            self.vault_section == VaultSection::Snippets,
                            colors,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vault_section = VaultSection::Snippets;
                            cx.notify();
                        })),
                    ),
            )
            .children((!group_counts.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .px(px(8.))
                            .pb(px(4.))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.muted))
                            .child(language.text("GROUPS", "分组")),
                    )
                    .children(group_counts.into_iter().enumerate().map(|(i, (name, count))| {
                        let dot = dot_palette[i % dot_palette.len()];
                        let active = self.vault_section == VaultSection::Hosts
                            && self.selected_group.as_deref() == Some(name.as_str());
                        let group_click = name.clone();
                        div()
                            .id(("vgroup", i))
                            .h(px(28.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .bg(if active {
                                colors.accent_soft()
                            } else {
                                transparent_black().into()
                            })
                            .hover(|s| s.bg(colors.surface_hover_glass()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.vault_section = VaultSection::Hosts;
                                let next = if this.selected_group.as_deref() == Some(&group_click) {
                                    None
                                } else {
                                    Some(group_click.clone())
                                };
                                this.selected_group = next.clone();
                                this.ensure_hosts(window, cx)
                                    .update(cx, |h, cx| h.set_group_filter(next, cx));
                                cx.notify();
                            }))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(dot)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .text_color(rgb(if active {
                                        colors.accent
                                    } else {
                                        colors.secondary
                                    }))
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.muted))
                                    .child(count.to_string()),
                            )
                    }))
            }))
            .child(
                div()
                    .mt_auto()
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(colors.hairline())
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        vault_nav_item(
                            "vnav-settings",
                            Icon::Settings,
                            language.text("Settings…", "设置…"),
                            {
                                let mcp_pending = self.mcp_monitor.pending_count();
                                if mcp_pending > 0 {
                                    Some(mcp_pending.to_string())
                                } else {
                                    self.updater
                                        .status()
                                        .has_pending_update()
                                        .then(|| "↑".to_owned())
                                }
                            },
                            false,
                            colors,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_settings(window, cx);
                        })),
                    ),
            ),
            )
    }

    fn inspector_switcher(
        &self,
        colors: Colors,
        can_sftp: bool,
        is_ssh: bool,
        has_host: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let language = self.language;
        let current = self.right_drawer;

        let tab_btn = |id: &'static str,
                       kind: RightDrawer,
                       icon: Icon,
                       label: &'static str,
                       active: bool| {
            div()
                .id(id)
                .h(px(24.))
                .px(px(8.))
                .rounded_full()
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(4.))
                .border_1()
                .border_color(if active {
                    colors.glass_rim()
                } else {
                    transparent_black().into()
                })
                .bg(if active {
                    colors.glass_active_pill()
                } else {
                    transparent_black().into()
                })
                .hover(|s| {
                    if active {
                        s
                    } else {
                        s.bg(colors.glass_hover_pill())
                    }
                })
                .text_size(px(11.))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if active {
                    colors.foreground
                } else {
                    colors.secondary
                }))
                .child(icon.render(
                    px(11.5),
                    if active {
                        colors.foreground
                    } else {
                        colors.secondary
                    },
                ))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.right_drawer == Some(kind) {
                        return;
                    }
                    if kind == RightDrawer::Tunnels {
                        this.toggle_tunnels_drawer(window, cx);
                    } else {
                        this.toggle_right_drawer(kind, window, cx);
                    }
                }))
        };

        div()
            .h(px(38.))
            .px(px(8.))
            .border_b_1()
            .border_color(colors.hairline())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .p(px(2.))
                    .rounded_full()
                    .bg(colors.glass_capsule_bg())
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .overflow_hidden()
                    .children(can_sftp.then(|| {
                        tab_btn(
                            "insp-tab-files",
                            RightDrawer::Files,
                            Icon::Folder,
                            language.text("Files", "文件"),
                            current == Some(RightDrawer::Files),
                        )
                    }))
                    .child(tab_btn(
                        "insp-tab-snippets",
                        RightDrawer::Snippets,
                        Icon::Code,
                        language.text("Snippets", "片段"),
                        current == Some(RightDrawer::Snippets),
                    ))
                    .children(is_ssh.then(|| {
                        tab_btn(
                            "insp-tab-docker",
                            RightDrawer::Docker,
                            Icon::HardDrive,
                            "Docker",
                            current == Some(RightDrawer::Docker),
                        )
                    }))
                    .children(has_host.then(|| {
                        tab_btn(
                            "insp-tab-tunnels",
                            RightDrawer::Tunnels,
                            Icon::Network,
                            language.text("Tunnels", "隧道"),
                            current == Some(RightDrawer::Tunnels),
                        )
                    })),
            )
            .child(
                div()
                    .id("insp-close-btn")
                    .size(px(24.))
                    .flex_shrink_0()
                    .rounded_full()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(colors.glass_hover_pill()))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_file_drawer(window, cx);
                        this.right_drawer = None;
                        cx.notify();
                    }))
                    .child(Icon::Close.render(px(11.), colors.secondary)),
            )
    }

    fn snippets_drawer(&self, colors: Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        let snippets = self.settings.read(cx).current.snippets.clone();

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("snip-drawer-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .when(snippets.is_empty(), |el| {
                        el.child(
                            div()
                                .py(px(24.))
                                .text_center()
                                .text_size(px(11.5))
                                .text_color(rgb(colors.muted))
                                .child(language.text("No saved snippets", "暂无命令片段")),
                        )
                    })
                    .children(snippets.into_iter().map(|s| {
                        let id = s.id;
                        let snippet_run = s.clone();
                        div()
                            .id(("sd-item", id))
                            .p(px(10.))
                            .rounded(px(12.))
                            .cursor_pointer()
                            .bg(colors.glass_capsule_bg())
                            .border_1()
                            .border_color(colors.glass_rim())
                            .hover(|st| {
                                st.bg(colors.glass_hover_pill())
                                    .border_color(colors.glass_rim_strong())
                            })
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.run_snippet(&snippet_run, window, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(colors.foreground))
                                            .truncate()
                                            .child(s.name),
                                    )
                                    .children((!s.group.is_empty()).then(|| {
                                        div()
                                            .px(px(5.))
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(colors.surface_active_glass())
                                            .text_size(px(9.5))
                                            .text_color(rgb(colors.secondary))
                                            .child(s.group)
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.secondary))
                                    .truncate()
                                    .child(s.command),
                            )
                    })),
            )
    }

    fn tunnels_drawer(
        &mut self,
        host: &HostProfile,
        colors: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let language = self.language;
        let host_id = host.id;
        let host_name = host.name.clone();
        let body = self.ensure_tunnels(window, cx).update(cx, |tunnels, cx| {
            tunnels.render_host_drawer_body(host, colors, language, cx)
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.))
                    .px(px(10.))
                    .border_b_1()
                    .border_color(colors.hairline())
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(colors.muted))
                            .truncate()
                            .child(host_name),
                    )
                    .children((host.protocol == HostProtocol::Ssh).then(|| {
                        Button::new("add-tunnel-drawer-btn")
                            .ghost()
                            .xsmall()
                            .icon(Icon::Plus)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.ensure_tunnels(window, cx).update(cx, |t, cx| {
                                    t.edit_rule_for_host(None, host_id, window, cx);
                                });
                                cx.notify();
                            }))
                    })),
            )
            .child(body)
    }

    fn docker_drawer(
        &self,
        host_name: &str,
        telemetry: Option<&ServerTelemetry>,
        colors: Colors,
        language: Language,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let containers = telemetry.map(|t| t.containers.as_slice()).unwrap_or(&[]);
        let running_count = containers.iter().filter(|c| c.running).count();
        let stopped_count = containers.len().saturating_sub(running_count);
        let filtered: Vec<_> = containers
            .iter()
            .filter(|c| match self.docker_filter {
                DockerFilter::All => true,
                DockerFilter::Running => c.running,
                DockerFilter::Stopped => !c.running,
            })
            .collect();

        let filter_btn = |id: &'static str, kind: DockerFilter, label: String| {
            let active = self.docker_filter == kind;
            div()
                .id(id)
                .flex_1()
                .py(px(4.))
                .rounded_full()
                .cursor_pointer()
                .text_center()
                .text_size(px(11.))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .border_1()
                .border_color(if active {
                    colors.glass_rim()
                } else {
                    transparent_black().into()
                })
                .bg(if active {
                    colors.glass_active_pill()
                } else {
                    transparent_black().into()
                })
                .text_color(rgb(if active {
                    colors.foreground
                } else {
                    colors.secondary
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.docker_filter = kind;
                    cx.notify();
                }))
                .child(label)
        };

        let _ = host_name;
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("docker-drawer-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(7.))
                            .rounded(px(11.))
                            .bg(colors.glass_capsule_bg())
                            .border_1()
                            .border_color(colors.glass_rim())
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(11.))
                            .text_color(rgb(colors.secondary))
                            .child(format!(
                                "{} {} · {} {} · {} {}",
                                language.text("Total", "共"),
                                containers.len(),
                                running_count,
                                language.text("running", "运行中"),
                                stopped_count,
                                language.text("stopped", "已停止")
                            ))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(colors.muted))
                                    .child(language.text("Read-only", "只读监控")),
                            ),
                    )
                    .child(
                        div()
                            .p(px(2.))
                            .rounded(px(7.))
                            .bg(colors.surface_glass())
                            .border_1()
                            .border_color(colors.hairline())
                            .flex()
                            .gap(px(2.))
                            .child(filter_btn(
                                "dk-all",
                                DockerFilter::All,
                                format!("{} ({})", language.text("All", "全部"), containers.len()),
                            ))
                            .child(filter_btn(
                                "dk-run",
                                DockerFilter::Running,
                                format!("{} ({running_count})", language.text("Running", "运行中")),
                            ))
                            .child(filter_btn(
                                "dk-stop",
                                DockerFilter::Stopped,
                                format!("{} ({stopped_count})", language.text("Stopped", "已停止")),
                            )),
                    )
                    .children(filtered.is_empty().then(|| {
                        div()
                            .py(px(28.))
                            .text_center()
                            .text_size(px(12.))
                            .text_color(rgb(colors.muted))
                            .child(if telemetry.is_none() {
                                language.text("Collecting container telemetry…", "正在采集容器状态…")
                            } else {
                                language.text("No Docker containers found", "未检测到 Docker 容器")
                            })
                    }))
                    .children(filtered.into_iter().enumerate().map(|(idx, c)| {
                        let dot_color = if c.running { colors.success } else { colors.muted };
                        let meta_line = if c.ports.is_empty() {
                            c.image.clone()
                        } else {
                            format!("{} · {}", c.image, c.ports)
                        };
                        let cpu_text = if c.running {
                            format!("{:.1}%", c.cpu_pct)
                        } else {
                            "—".into()
                        };
                        let mem_text = if c.running {
                            c.mem_used.clone()
                        } else {
                            "—".into()
                        };
                        let cpu_bar_w = if c.running {
                            (c.cpu_pct * 2.0).clamp(2.0, 100.0)
                        } else {
                            0.0
                        };
                        let mem_bar_w = if c.running {
                            c.mem_pct.clamp(2.0, 100.0)
                        } else {
                            0.0
                        };
                        let log_host = host_name.to_owned();
                        let log_name = c.name.clone();
                        let log_running = c.running;

                        div()
                            .p(px(9.))
                            .rounded(px(8.))
                            .bg(colors.surface_glass())
                            .border_1()
                            .border_color(colors.hairline())
                            .flex()
                            .flex_col()
                            .gap(px(5.))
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
                                                    .size(px(6.5))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(rgb(dot_color)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(colors.foreground))
                                                    .truncate()
                                                    .child(c.name.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(rgb(colors.muted))
                                                    .child(c.status.clone()),
                                            )
                                            .child(
                                                Button::new(("dk-logs", idx))
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(Icon::List)
                                                    .label(language.text("Logs", "日志"))
                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                        this.open_docker_logs(
                                                            log_host.clone(),
                                                            log_name.clone(),
                                                            log_running,
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(colors.secondary))
                                    .truncate()
                                    .child(meta_line),
                            )
                            .child(
                                div()
                                    .pt(px(5.))
                                    .border_t_1()
                                    .border_color(colors.hairline())
                                    .flex()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .text_size(px(10.5))
                                                    .child(div().text_color(rgb(colors.secondary)).child("CPU"))
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(rgb(colors.foreground))
                                                            .child(cpu_text),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .h(px(4.))
                                                    .w_full()
                                                    .rounded_full()
                                                    .bg(colors.surface_active_glass())
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .h_full()
                                                            .rounded_full()
                                                            .bg(rgb(colors.accent))
                                                            .w(gpui_kit::relative(cpu_bar_w / 100.0)),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .text_size(px(10.5))
                                                    .child(div().text_color(rgb(colors.secondary)).child("MEM"))
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(rgb(colors.foreground))
                                                            .child(mem_text),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .h(px(4.))
                                                    .w_full()
                                                    .rounded_full()
                                                    .bg(colors.surface_active_glass())
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .h_full()
                                                            .rounded_full()
                                                            .bg(rgb(colors.success))
                                                            .w(gpui_kit::relative(mem_bar_w / 100.0)),
                                                    ),
                                            ),
                                    ),
                            )
                    })),
            )
    }

    fn open_docker_logs(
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

    fn refresh_docker_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn close_docker_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    fn start_docker_logs_stream(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn set_docker_logs_live(&mut self, live: bool, window: &mut Window, cx: &mut Context<Self>) {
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

    fn render_docker_logs_modal(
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

    fn telemetry_popover(
        &self,
        host_name: &str,
        tele: &ServerTelemetry,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mem_pct = if tele.mem_total_mb > 0 {
            ((tele.mem_used_mb * 100) / tele.mem_total_mb).min(100) as f32
        } else {
            0.0
        };
        let mem_label = format!(
            "{:.1} / {:.1} GB",
            tele.mem_used_mb as f64 / 1024.0,
            tele.mem_total_mb as f64 / 1024.0
        );
        let sub_text = {
            let uptime = compact_uptime(&tele.uptime);
            if uptime.is_empty() {
                format!("{}ms", tele.latency_ms)
            } else {
                format!("up {uptime} · {}ms", tele.latency_ms)
            }
        };

        let card = div()
            .id("telemetry-popover")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .top(px(46.))
            .right(px(10.))
            .w(px(304.))
            .p(px(15.))
            .rounded(px(18.))
            .bg(colors.popover_bg())
            .border_1()
            .border_color(colors.glass_rim_strong())
            .shadow_2xl()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.foreground))
                            .child(format!("{host_name} {}", self.language.text("Telemetry", "实时监控"))),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w(px(165.))
                            .truncate()
                            .text_size(px(10.5))
                            .text_color(rgb(colors.muted))
                            .child(sub_text),
                    ),
            )
            .child(tele_bar("CPU", &format!("{}%", tele.cpu_pct), f32::from(tele.cpu_pct), colors.accent, colors))
            .child(tele_bar("Memory", &mem_label, mem_pct, colors.success, colors))
            .child(tele_bar(
                "Disk /",
                &format!("{}% ({})", tele.disk_pct, tele.disk_used),
                f32::from(tele.disk_pct),
                colors.warning(),
                colors,
            ))
            .child(
                div()
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(colors.hairline())
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.))
                    .child(div().text_color(rgb(colors.muted)).child("Load Average"))
                    .child(
                        div()
                            .text_color(rgb(colors.foreground))
                            .child(if tele.load_avg.is_empty() {
                                "—".to_owned()
                            } else {
                                tele.load_avg.clone()
                            }),
                    ),
            );

        div()
            .id("telemetry-popover-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.telemetry_open = false;
                    cx.notify();
                }),
            )
            .child(card)
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.theme.colors_for(self.opacity);

        let in_vault = self.is_active_vault();
        let active_term = if in_vault {
            None
        } else {
            self.active_terminal()
        };
        self.sync_telemetry_active(active_term.clone(), cx);

        let active_host_profile = active_term
            .as_ref()
            .and_then(|t| t.read(cx).host_profile().cloned());
        let active_telemetry = active_term.as_ref().and_then(|t| t.read(cx).telemetry());

        let body = if in_vault {
            let main_view = match self.vault_section {
                VaultSection::Hosts => self.ensure_hosts(window, cx).into_any_element(),
                VaultSection::Keychain => self.ensure_keychain(window, cx).into_any_element(),
                VaultSection::Tunnels => self.ensure_tunnels(window, cx).into_any_element(),
                VaultSection::Snippets => self.ensure_snippets(window, cx).into_any_element(),
            };
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .overflow_hidden()
                .child(self.vault_sidebar(colors, cx))
                .child(div().flex_1().min_w_0().min_h_0().overflow_hidden().child(main_view))
                .into_any_element()
        } else if let Some(tab) = self.tabs.get(self.active) {
            let Tab { panes, active_pane, .. } = tab;
            let host_profile = active_host_profile.as_ref();
            let telemetry = active_telemetry.as_ref();
            let is_split = panes.len() > 1;
            let active_idx = *active_pane;

            let panes_row = div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .overflow_hidden()
                .children(panes.iter().enumerate().map(|(pidx, pane)| {
                    let is_focused = pidx == active_idx;
                    let term = pane.terminal.clone();
                    let mut pane_div = div()
                        .id(("term-pane", pidx))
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
                                let Some(pane) = tab.panes.get(pidx) else {
                                    return;
                                };
                                pane.terminal.update(cx, |t, cx| {
                                    t.clear_attention(cx);
                                    t.focus_handle().focus(window, cx);
                                });
                                if tab.active_pane != pidx {
                                    tab.active_pane = pidx;
                                    this.sync_last_local_cwd(cx);
                                    this.sync_file_drawer(window, cx);
                                    this.sync_agent_bus(cx);
                                    this.save_session(cx);
                                    cx.notify();
                                }
                            }),
                        )
                        .child(term);
                    if pidx > 0 {
                        pane_div = pane_div.border_l_1().border_color(colors.hairline());
                    }
                    if is_split && !is_focused {
                        pane_div = pane_div.opacity(0.85);
                    }
                    pane_div
                }));

            let mut main_row = div()
                .relative()
                .flex_1()
                .min_h_0()
                .bg(colors.term_bg_for(
                    self.theme.palette().background,
                    self.opacity,
                ))
                .flex()
                .overflow_hidden()
                .child(panes_row);

            let drawer_content = match self.right_drawer {
                Some(RightDrawer::Files) => {
                    Some(self.ensure_file_drawer(window, cx).into_any_element())
                }
                Some(RightDrawer::Snippets) => {
                    Some(self.snippets_drawer(colors, cx).into_any_element())
                }
                Some(RightDrawer::Tunnels) => host_profile.map(|host| {
                    self.tunnels_drawer(host, colors, window, cx)
                        .into_any_element()
                }),
                Some(RightDrawer::Docker) => {
                    let host_name = host_profile
                        .map(|h| h.name.as_str())
                        .unwrap_or("Host");
                    Some(
                        self.docker_drawer(
                            host_name,
                            telemetry.map(|t| t.as_ref()),
                            colors,
                            self.language,
                            cx,
                        )
                        .into_any_element(),
                    )
                }
                None => None,
            };

            if let Some(drawer_el) = drawer_content {
                let can_sftp = self.file_drawer_terminal(cx).is_some();
                let is_ssh = active_term.as_ref().is_some_and(|t| t.read(cx).is_ssh());
                let has_host = host_profile.is_some();
                main_row = main_row.child(
                    div()
                        .id("right-inspector-dock")
                        .w(px(308.))
                        .flex_shrink_0()
                        .h_full()
                        .pt(px(2.))
                        .pr(px(8.))
                        .pb(px(8.))
                        .pl(px(4.))
                        .flex()
                        .child(
                            div()
                                .size_full()
                                .rounded(px(16.))
                                .bg(colors.glass_island_bg(self.opacity))
                                .border_1()
                                .border_color(colors.glass_rim())
                                .flex()
                                .flex_col()
                                .overflow_hidden()
                                .child(self.inspector_switcher(colors, can_sftp, is_ssh, has_host, cx))
                                .child(div().flex_1().min_h_0().overflow_hidden().child(drawer_el)),
                        ),
                );
            }

            main_row.into_any_element()
        } else {
            div().flex_1().into_any_element()
        };

        let mut root = div()
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape"
                    && (this.tab_context_menu.is_some()
                        || this.new_tab_menu_open
                        || this.tools_menu_open
                        || this.telemetry_open)
                {
                    this.tab_context_menu = None;
                    this.new_tab_menu_open = false;
                    this.tools_menu_open = false;
                    this.telemetry_open = false;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &NewGitWorktree, window, cx| {
                this.open_worktree_modal(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close_active(window, cx)))
            .on_action(
                cx.listener(|this, _: &NextTab, window, cx| this.step_tab(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PreviousTab, window, cx| this.step_tab(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &JumpNextAttention, window, cx| {
                this.jump_next_attention(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &JumpPrevPrompt, _, cx| {
                if let Some(terminal) = this.active_terminal() {
                    terminal.update(cx, |t, cx| {
                        t.jump_to_prompt(true, cx);
                    });
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &JumpNextPrompt, _, cx| {
                if let Some(terminal) = this.active_terminal() {
                    terminal.update(cx, |t, cx| {
                        t.jump_to_prompt(false, cx);
                    });
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, action: &SelectTab, window, cx| {
                this.select_tab(action.index, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowVault, window, cx| {
                this.open_vault(VaultSection::Hosts, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &SplitPane, window, cx| {
                this.toggle_split_pane(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ShowHosts, window, cx| {
                this.open_hosts(None, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ShowSnippets, window, cx| {
                this.open_snippets(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ShowTunnels, window, cx| {
                this.open_tunnels(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ToggleSnippetsDrawer, window, cx| {
                this.toggle_right_drawer(RightDrawer::Snippets, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ToggleFilesDrawer, window, cx| {
                this.toggle_right_drawer(RightDrawer::Files, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                this.open_settings(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &CheckForUpdates, window, cx| {
                this.open_updates_and_check(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ToggleQuickConnect, window, cx| {
                this.toggle_quick_connect(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &FindInTerminal, window, cx| {
                if let Some(terminal) = this.active_terminal() {
                    terminal.update(cx, |terminal, cx| terminal.toggle_search(window, cx));
                    cx.stop_propagation();
                }
            }))
            .on_action(
                cx.listener(|this, _: &CloseWindow, window, cx| this.close_window(window, cx)),
            )
            .on_action(|_: &MinimizeWindow, window, _| window.minimize_window())
            .on_action(|_: &ToggleFullscreen, window, _| window.toggle_fullscreen())
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(13.))
            .bg(colors.window_bg(self.opacity))
            .text_color(rgb(colors.foreground))
            .child(self.titlebar(colors, window, cx))
            .child(body);

        if self.new_tab_menu_open {
            root = root.child(self.render_new_tab_menu(colors, cx));
        }
        if self.tools_menu_open {
            root = root.child(self.render_tools_menu(colors, active_telemetry.as_deref(), cx));
        }
        if self.telemetry_open
            && let Some(tele) = active_telemetry.as_ref()
        {
            let name = active_host_profile
                .as_ref()
                .map(|h| h.name.as_str())
                .unwrap_or("Host");
            root = root.child(self.telemetry_popover(name, tele, colors, cx));
        }
        if let Some((tab_id, pos)) = self.tab_context_menu {
            root = root.child(self.render_tab_context_menu(tab_id, pos, colors, cx));
        }
        if self.quick_connect_open {
            root = root.child(self.ensure_quick_connect(window, cx));
        }
        if let Some(wt_modal) = self.render_worktree_modal(colors, cx) {
            root = root.child(wt_modal);
        }
        if let Some(logs_modal) = self.render_docker_logs_modal(colors, cx) {
            root = root.child(logs_modal);
        }
        root
    }
}

fn vault_nav_item(
    id: impl Into<ElementId>,
    icon: Icon,
    label: impl Into<SharedString>,
    badge: Option<String>,
    active: bool,
    colors: Colors,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let label = label.into();
    let mut row = div()
        .id(id)
        .h(px(32.))
        .px(px(9.))
        .rounded(px(10.))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(9.))
        .border_1()
        .border_color(if active {
            colors.glass_rim()
        } else {
            transparent_black().into()
        })
        .bg(if active {
            colors.glass_active_pill()
        } else {
            transparent_black().into()
        })
        .hover(|s| {
            if active {
                s
            } else {
                s.bg(colors.glass_hover_pill())
            }
        })
        .child(icon.badge(px(20.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if active {
                    colors.foreground
                } else {
                    colors.secondary
                }))
                .child(label),
        );

    if let Some(count) = badge {
        row = row.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(if active {
                    colors.foreground
                } else {
                    colors.muted
                }))
                .child(count),
        );
    }
    row
}

fn compact_uptime(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = trimmed
        .split(',')
        .filter_map(|seg| {
            let mut it = seg.split_whitespace();
            let num = it.next()?;
            let unit = it.next()?;
            let short = match unit.trim_end_matches('s') {
                "year" => "y",
                "week" => "w",
                "day" => "d",
                "hour" => "h",
                "minute" => "m",
                "second" => "s",
                _ => return None,
            };
            Some(format!("{num}{short}"))
        })
        .take(3)
        .collect();
    if parts.is_empty() {
        trimmed.to_owned()
    } else {
        parts.join(" ")
    }
}

fn tele_bar(
    label: &str,
    value: &str,
    pct: f32,
    bar_color: u32,
    colors: Colors,
) -> impl IntoElement {
    let fill_w = (pct.clamp(0.0, 100.0) / 100.0) * 270.0;
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(11.))
                .child(div().text_color(rgb(colors.secondary)).child(label.to_owned()))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(colors.foreground))
                        .child(value.to_owned()),
                ),
        )
        .child(
            div()
                .w(px(270.))
                .h(px(5.))
                .rounded_full()
                .bg(colors.surface_active_glass())
                .overflow_hidden()
                .child(div().h_full().w(px(fill_w)).rounded_full().bg(rgb(bar_color))),
        )
}

fn active_after_close(active: usize, removed: usize, remaining: usize) -> usize {
    if removed < active {
        active - 1
    } else {
        active.min(remaining.saturating_sub(1))
    }
}

fn active_after_close_right(active: usize, keep_idx: usize) -> usize {
    active.min(keep_idx)
}

fn reorder_destination(from: usize, target: usize, insert_after: bool) -> usize {
    let slot = if insert_after { target + 1 } else { target };
    if slot > from { slot - 1 } else { slot }
}

/// Keeps at most [`MAX_DOCKER_LOGS_UI_BYTES`] of log text, dropping the
/// oldest complete lines when the cap is exceeded.
fn append_docker_logs_chunk(logs: &mut String, chunk: &str) {
    const MAX_DOCKER_LOGS_UI_BYTES: usize = 512 * 1024;
    logs.push_str(chunk);
    if logs.len() > MAX_DOCKER_LOGS_UI_BYTES {
        let excess = logs.len() - MAX_DOCKER_LOGS_UI_BYTES;
        let cut = logs[excess..]
            .find('\n')
            .map(|i| excess + i + 1)
            .unwrap_or(logs.len());
        logs.drain(..cut);
    }
}

fn resolve_new_local_tab_cwd(
    active_local_cwd: Option<&str>,
    last_local_cwd: Option<&Path>,
) -> Option<PathBuf> {
    active_local_cwd
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .or_else(|| {
            last_local_cwd
                .filter(|path| path.is_dir())
                .map(Path::to_path_buf)
        })
}

fn active_after_move(active: usize, from: usize, to: usize) -> usize {
    if active == from {
        to
    } else if from < active && active <= to {
        active - 1
    } else if to <= active && active < from {
        active + 1
    } else {
        active
    }
}

#[cfg(test)]
mod tests {
    use super::{
        active_after_close, active_after_close_right, active_after_move, reorder_destination,
        resolve_new_local_tab_cwd,
    };

    #[test]
    fn closing_tabs_preserves_the_active_session_or_selects_a_neighbor() {
        assert_eq!(active_after_close(2, 0, 3), 1);
        assert_eq!(active_after_close(1, 3, 3), 1);
        assert_eq!(active_after_close(1, 1, 3), 1);
        assert_eq!(active_after_close(3, 3, 3), 2);
        assert_eq!(active_after_close_right(0, 1), 0);
        assert_eq!(active_after_close_right(1, 1), 1);
        assert_eq!(active_after_close_right(3, 1), 1);
    }

    #[test]
    fn reordering_tabs_computes_insertion_index_and_tracks_active_tab() {
        // [A, B, C, D]: drag A before C -> [B, A, C, D]
        assert_eq!(reorder_destination(0, 2, false), 1);
        // [A, B, C, D]: drag A after C -> [B, C, A, D]
        assert_eq!(reorder_destination(0, 2, true), 2);
        // [A, B, C, D]: drag C before A -> [C, A, B, D]
        assert_eq!(reorder_destination(2, 0, false), 0);
        // [A, B, C, D]: drag C after A -> [A, C, B, D]
        assert_eq!(reorder_destination(2, 0, true), 1);
        // No-op adjacent drops stay in place
        assert_eq!(reorder_destination(1, 0, true), 1);
        assert_eq!(reorder_destination(1, 2, false), 1);
        assert_eq!(reorder_destination(1, 1, false), 1);
        assert_eq!(reorder_destination(1, 1, true), 1);

        // Active tab index updates across all move directions
        assert_eq!(active_after_move(1, 1, 3), 3);
        assert_eq!(active_after_move(1, 0, 2), 0);
        assert_eq!(active_after_move(1, 0, 1), 0);
        assert_eq!(active_after_move(1, 3, 0), 2);
        assert_eq!(active_after_move(1, 3, 1), 2);
        assert_eq!(active_after_move(1, 3, 2), 1);
    }

    #[test]
    fn new_local_tab_cwd_prefers_active_then_last_selected_local_dir() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let dir_a_str = dir_a.path().to_str().unwrap();

        assert_eq!(
            resolve_new_local_tab_cwd(Some(dir_a_str), Some(dir_b.path())),
            Some(dir_a.path().to_path_buf())
        );
        assert_eq!(
            resolve_new_local_tab_cwd(None, Some(dir_b.path())),
            Some(dir_b.path().to_path_buf())
        );

        let missing_dir = dir_a.path().join("removed");
        let missing_str = missing_dir.to_str().unwrap();
        assert_eq!(
            resolve_new_local_tab_cwd(Some(missing_str), Some(dir_b.path())),
            Some(dir_b.path().to_path_buf())
        );
        assert_eq!(
            resolve_new_local_tab_cwd(Some(missing_str), Some(&missing_dir)),
            None
        );
        assert_eq!(resolve_new_local_tab_cwd(None, None), None);
    }
}
