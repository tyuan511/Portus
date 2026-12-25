mod docker_logs;
mod drawers;
mod herdr_drawer;
mod panes;
mod titlebar;
mod types;
mod worktree;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context,
    DispatchPhase, DragMoveEvent, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Pixels, Point, Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription,
    TitlebarOptions, Window, WindowBounds, WindowOptions,
    canvas,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    }, div, point, px, rgb, rgba, size,
};

use crate::agent_bus::{AgentBus, AgentControlCommand, AgentSessionSnapshot};
use crate::file_drawer::{FileDrawer, FileDrawerEvent};
use crate::herdr::{HerdrAgentStatus, HerdrManager, HerdrUiEvent};
use crate::icons::Icon;
use crate::mcp::McpUiEvent;
use crate::mcp_bridge::McpMonitor;
use crate::pane_tree::{Direction, PaneNode, SplitAxis};
use crate::platform::{
    apply_window_style, hide_window, is_window_visible, show_window,
    window_background_appearance,
};
use crate::preferences::{
    HostsEvent, HostsPage, KeychainPage, Preferences, PreferencesEvent, SnippetsEvent, SnippetsPage,
    TunnelsPage,
};
use crate::quick_connect::{
    PaletteContext, PaletteHerdrAgent, PaletteTabItem, QuickConnectEvent, QuickConnectPalette,
};
use crate::settings::{
    HostProfile, HostProtocol, Language, MAX_FONT_SIZE, MIN_FONT_SIZE, SavedPane,
    SavedPaneNode, SavedSession, SavedTab, SessionWriter, SettingsStore, Snippet,
    WorkspacePreset,
};
use crate::ssh::{SshRoute, supports_sftp};
use crate::sync::{SyncManager, SyncUiEvent, apply_remote_settings, compute_snapshot_hash};
use crate::terminal::{TerminalConfig, TerminalSession, TerminalSessionEvent};
use crate::theme::{Colors, Theme};
use crate::updater::{CURRENT_VERSION, UpdateManager, UpdateStatus, UpdateUiEvent};
use crate::{
    CheckForUpdates, ClearBuffer, CloseTab, CloseWindow, CopyLastCommandOutput, EqualizePanes,
    ExportSessionLog, FindInTerminal, FindNext, FindPrevious, FocusNextPane, FocusPaneDown,
    FocusPaneLeft, FocusPaneRight, FocusPaneUp, FocusPrevPane, JumpNextAttention, JumpNextPrompt,
    JumpPrevPrompt, MinimizeWindow, NewGitWorktree, NewTab, NextTab, PreviousTab, ReopenClosedTab,
    ResetZoom, SelectTab, ShowHosts, ShowSettings, ShowSnippets, ShowTunnels, ShowVault,
    SplitHorizontal, SplitVertical, ToggleBroadcastInput, ToggleFilesDrawer, ToggleFullscreen,
    ToggleHerdrDrawer, ToggleQuickConnect, ToggleSnippetsDrawer, ToggleZoomPane,
    UseSelectionForFind, ZoomIn, ZoomOut,
};


#[allow(unused_imports)]
use types::*;
#[derive(Clone)]
pub struct SharedWorkspaceServices {
    pub mcp_monitor: Arc<McpMonitor>,
    pub herdr: Arc<HerdrManager>,
    pub updater: Arc<UpdateManager>,
    pub sync_manager: Arc<SyncManager>,
}

pub struct Workspace {
    focus: FocusHandle,
    vault_section: VaultSection,
    selected_group: Option<String>,
    tabs: Vec<Tab>,
    active: usize,
    last_local_cwd: Option<PathBuf>,
    next_tab: u64,
    next_pane_id: u64,
    split_bounds: Rc<RefCell<HashMap<u64, Bounds<Pixels>>>>,
    split_drag: Option<SplitDragState>,
    tab_scroll: ScrollHandle,
    dragging_tab_id: Option<u64>,
    tab_drop_target: Option<TabDropTarget>,
    tab_context_menu: Option<(u64, Point<Pixels>)>,
    closed_tabs: Vec<SavedTab>,
    renaming_tab: Option<(u64, Entity<InputState>, Subscription)>,
    preset_modal_open: bool,
    preset_name_input: Option<(Entity<InputState>, Subscription)>,
    settings: Entity<SettingsStore>,
    session_writer: Option<SessionWriter>,
    hosts: Option<Entity<HostsPage>>,
    keychain: Option<Entity<KeychainPage>>,
    snippets: Option<Entity<SnippetsPage>>,
    tunnels: Option<Entity<TunnelsPage>>,
    mcp_monitor: Arc<McpMonitor>,
    herdr: Arc<HerdrManager>,
    herdr_prompt_target: Option<String>,
    herdr_prompt_input: Option<Entity<InputState>>,
    _herdr_prompt_sub: Option<Subscription>,
    agent_bus: Option<Arc<AgentBus>>,
    updater: Arc<UpdateManager>,
    sync_manager: Arc<SyncManager>,
    auto_sync_gen: u64,
    settings_window: Option<(AnyWindowHandle, Entity<Preferences>)>,
    quick_connect: Option<Entity<QuickConnectPalette>>,
    file_drawer: Option<Entity<FileDrawer>>,
    quick_connect_open: bool,
    worktree_modal_open: bool,
    worktree_branch_input: Option<Entity<InputState>>,
    worktree_base_input: Option<Entity<InputState>>,
    worktree_agent_kind: Option<String>,
    worktree_items: Vec<worktree::GitWorktreeEntry>,
    worktree_repo_root: Option<PathBuf>,
    _worktree_sub: Option<Subscription>,
    new_tab_menu_open: bool,
    new_tab_menu_pos: Option<Point<Pixels>>,
    tools_menu_open: bool,
    /// Shown on a fresh profile until the first keystroke.
    first_run_hint: bool,
    right_drawer: Option<RightDrawer>,
    docker_filter: DockerFilter,
    docker_logs: Option<DockerLogsState>,
    telemetry_open: bool,
    monitored_terminal: Option<Entity<TerminalSession>>,
    last_window_width: Pixels,
    theme: Theme,
    font_family: String,
    font_size_override: Option<u8>,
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
    pub fn shared_services(&self) -> SharedWorkspaceServices {
        SharedWorkspaceServices {
            mcp_monitor: Arc::clone(&self.mcp_monitor),
            herdr: Arc::clone(&self.herdr),
            updater: Arc::clone(&self.updater),
            sync_manager: Arc::clone(&self.sync_manager),
        }
    }

    pub fn new_with_options(
        settings: Entity<SettingsStore>,
        shared: Option<SharedWorkspaceServices>,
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
            let mut next_terminal_config = TerminalConfig::from_settings(&saved);
            if let Some(override_size) = this.font_size_override {
                next_terminal_config.font_size = override_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
            }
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
                for tab in &this.tabs {
                    tab.for_each_pane(|pane| {
                        pane.terminal.update(cx, |terminal, cx| {
                            terminal.set_config(next_terminal_config.clone(), cx);
                        });
                    });
                }
            }
            if this.opacity != opacity || prev_dark != next_dark {
                this.opacity = opacity;
                apply_window_style(window, opacity, next_dark, cx);
            }
            this.herdr.update_config(
                (!saved.herdr_socket_path.trim().is_empty())
                    .then(|| saved.herdr_socket_path.clone()),
                (!saved.herdr_session.trim().is_empty()).then(|| saved.herdr_session.clone()),
            );
            this.sync_file_drawer(window, cx);
            if this.agent_bus.is_some() && saved.sync.auto_sync && saved.sync.is_configured() {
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

        let is_primary = shared.is_none();
        let (mcp_monitor, herdr, agent_bus, updater, sync_manager, session_writer) =
            if let Some(services) = shared {
                (
                    services.mcp_monitor,
                    services.herdr,
                    None,
                    services.updater,
                    services.sync_manager,
                    None,
                )
            } else {
                let (herdr_tx, herdr_rx) = async_channel::unbounded::<HerdrUiEvent>();
                let (herdr_sock, herdr_sess) = {
                    let s = &settings.read(cx).current;
                    (
                        (!s.herdr_socket_path.trim().is_empty()).then(|| s.herdr_socket_path.clone()),
                        (!s.herdr_session.trim().is_empty()).then(|| s.herdr_session.clone()),
                    )
                };
                let herdr = HerdrManager::start(herdr_sock, herdr_sess, Some(herdr_tx));
                cx.spawn_in(window, async move |ws, cx| {
                    while let Ok(ev) = herdr_rx.recv().await {
                        let _ = cx.update(|window, cx| {
                            let _ = ws.update(cx, |this, cx| {
                                match ev {
                                    HerdrUiEvent::Changed => {}
                                    HerdrUiEvent::AgentAttention {
                                        pane_id,
                                        agent_name,
                                        status,
                                        ..
                                    } => {
                                        let lang = this.language;
                                        let title = match status {
                                            HerdrAgentStatus::Blocked => format!(
                                                "Herdr · {agent_name} {}",
                                                lang.text("needs your input", "等待你确认")
                                            ),
                                            HerdrAgentStatus::Done => format!(
                                                "Herdr · {agent_name} {}",
                                                lang.text("finished", "已完成")
                                            ),
                                            _ => format!("Herdr · {agent_name}"),
                                        };
                                        if !crate::platform::is_app_active()
                                            || !window.is_window_active()
                                        {
                                            crate::platform::send_os_notification_with_sound(
                                                &title,
                                                &pane_id,
                                                "Glass",
                                            );
                                            if status == HerdrAgentStatus::Blocked {
                                                crate::platform::request_user_attention();
                                            }
                                        }
                                        if status == HerdrAgentStatus::Blocked {
                                            crate::notify::warning(title, window, cx);
                                        } else {
                                            crate::notify::success(title, window, cx);
                                        }
                                    }
                                }
                                cx.notify();
                            });
                        });
                    }
                })
                .detach();
                let (agent_cmd_tx, agent_cmd_rx) =
                    async_channel::unbounded::<AgentControlCommand>();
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
                                                let body = format!(
                                                    "{} → {}: {}",
                                                    req.client, req.host, req.cmd
                                                );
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
                                                        ws.resolve_mcp_approval(
                                                            id, approved, window, cx,
                                                        );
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
                                                win_handle
                                                    .update(cx, |_, win, _| is_window_visible(win))
                                                    .ok()
                                            })
                                            .unwrap_or(false);
                                        if silent || !viewing_settings {
                                            let title =
                                                lang.text("Update Available", "发现新版本");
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
                                            let action_label =
                                                lang.text("View Update", "查看更新");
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
                                                Language::English => format!(
                                                    "Up to date: Portus v{CURRENT_VERSION}"
                                                ),
                                                Language::ChineseSimplified => format!(
                                                    "检查完成：当前已是最新版本 v{CURRENT_VERSION}"
                                                ),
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
                                        let action_label =
                                            lang.text("Restart to Update", "重启并安装");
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
                    let settings_weak = settings.downgrade();
                    cx.spawn(async move |_ws, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(3))
                            .await;
                        loop {
                            let enabled = settings_weak
                                .read_with(cx, |s, _| s.current.auto_check_updates)
                                .unwrap_or(false);
                            if enabled {
                                updater_bg.check_for_updates(true);
                            }
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(6 * 3600))
                                .await;
                        }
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
                                                apply_result =
                                                    apply_remote_settings(s, *remote, strategy);
                                                if apply_result.is_ok() {
                                                    s.sync.last_sync_at = Some(timestamp);
                                                    s.sync.last_sync_hash =
                                                        compute_snapshot_hash(s);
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
                                                if let Some((win_handle, prefs)) =
                                                    &this.settings_window
                                                {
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
                                                            stats.hosts,
                                                            stats.snippets,
                                                            stats.tunnels
                                                        ),
                                                        Language::ChineseSimplified => format!(
                                                            "已从云端拉取配置（{} 台主机、{} 个片段、{} 条隧道）。",
                                                            stats.hosts,
                                                            stats.snippets,
                                                            stats.tunnels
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

                if initial_sync_settings.sync.auto_sync && initial_sync_settings.sync.is_configured()
                {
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
                (mcp_monitor, herdr, Some(agent_bus), updater, sync_manager, session_writer)
            };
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
            next_pane_id: 1,
            split_bounds: Rc::new(RefCell::new(HashMap::new())),
            split_drag: None,
            tab_scroll: ScrollHandle::new(),
            dragging_tab_id: None,
            tab_drop_target: None,
            tab_context_menu: None,
            closed_tabs: Vec::new(),
            renaming_tab: None,
            preset_modal_open: false,
            preset_name_input: None,
            settings,
            session_writer,
            hosts: None,
            keychain: None,
            snippets: None,
            tunnels: None,
            mcp_monitor,
            herdr,
            herdr_prompt_target: None,
            herdr_prompt_input: None,
            _herdr_prompt_sub: None,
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
            worktree_base_input: None,
            worktree_agent_kind: None,
            worktree_items: Vec::new(),
            worktree_repo_root: None,
            _worktree_sub: None,
            new_tab_menu_open: false,
            new_tab_menu_pos: None,
            tools_menu_open: false,
            first_run_hint: false,
            right_drawer: None,
            docker_filter: DockerFilter::All,
            docker_logs: None,
            telemetry_open: false,
            monitored_terminal: None,
            last_window_width: initial_width,
            theme,
            font_family,
            font_size_override: None,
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
        // A profile with no hosts and no saved session has just been created:
        // its first window opens on an empty terminal, so point at the way in.
        this.first_run_hint = is_primary
            && this.settings.read(cx).current.hosts.is_empty()
            && this
                .settings
                .read(cx)
                .config_dir()
                .is_none_or(|dir| SavedSession::load_from_dir(dir).is_none());
        if is_primary {
            this.restore_session(window, cx);
        }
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
            let Some(saved) = snapshot_tab(tab, cx) else {
                continue;
            };
            if idx == self.active {
                active_terminal_idx = tabs.len();
            }
            tabs.push(saved);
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
            let SavedTab::Terminal {
                panes,
                active_pane,
                layout,
                custom_title,
                pinned,
            } = tab
            else {
                continue;
            };
            let restored_root = if let Some(saved_node) = layout {
                self.restore_saved_pane_node(&saved_node, &terminal_config, window, cx)
            } else {
                self.restore_flat_panes(&panes, &terminal_config, window, cx)
            };
            if let Some(root) = restored_root {
                let id = self.alloc_tab_id();
                let active_pane_id = root
                    .leaf_id_at(active_pane)
                    .unwrap_or_else(|| root.first_leaf_id());
                self.tabs.push(Tab {
                    id,
                    is_vault: false,
                    root: Some(root),
                    active_pane_id,
                    zoomed_pane_id: None,
                    broadcast_input: false,
                    custom_title,
                    pinned,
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

    fn alloc_pane_id(&mut self) -> u64 {
        let id = self.next_pane_id;
        self.next_pane_id += 1;
        id
    }

    fn restore_saved_pane(
        &mut self,
        pane: &SavedPane,
        terminal_config: &TerminalConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(u64, TerminalPane)> {
        let terminal = match pane {
            SavedPane::Local { cwd } => {
                let cfg = terminal_config.clone();
                let shell = self.settings.read(cx).current.shell.clone();
                let preferred_cwd = cwd.clone().map(PathBuf::from);
                cx.new(|cx| TerminalSession::local_with_cwd(cfg, &shell, preferred_cwd, cx))
            }
            SavedPane::Host { host } => {
                let settings = &self.settings.read(cx).current;
                let host_profile = host.resolve(&settings.hosts)?;
                let lazy = settings.lazy_ssh_restore && host_profile.protocol == HostProtocol::Ssh;
                let (host, route) = SshRoute::prepare(&host_profile, settings);
                let cfg = terminal_config.clone();
                if lazy {
                    cx.new(|cx| TerminalSession::ssh_deferred(cfg, host, route, window, cx))
                } else {
                    cx.new(|cx| TerminalSession::ssh(cfg, host, route, window, cx))
                }
            }
        };
        let id = self.alloc_pane_id();
        Some((id, self.make_pane(terminal, window, cx)))
    }

    fn restore_saved_pane_node(
        &mut self,
        node: &SavedPaneNode,
        terminal_config: &TerminalConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PaneNode<TerminalPane>> {
        match node {
            SavedPaneNode::Leaf { pane } => {
                let (id, entry) = self.restore_saved_pane(pane, terminal_config, window, cx)?;
                Some(PaneNode::leaf(id, entry))
            }
            SavedPaneNode::Split {
                axis,
                ratio_milli,
                first,
                second,
            } => {
                let first = self.restore_saved_pane_node(first, terminal_config, window, cx);
                let second = self.restore_saved_pane_node(second, terminal_config, window, cx);
                match (first, second) {
                    (Some(a), Some(b)) => Some(PaneNode::Split {
                        id: self.alloc_pane_id(),
                        axis: *axis,
                        ratio: (f32::from(*ratio_milli) / 1000.0).clamp(0.15, 0.85),
                        first: Box::new(a),
                        second: Box::new(b),
                    }),
                    (Some(only), None) | (None, Some(only)) => Some(only),
                    (None, None) => None,
                }
            }
        }
    }

    fn restore_flat_panes(
        &mut self,
        panes: &[SavedPane],
        terminal_config: &TerminalConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PaneNode<TerminalPane>> {
        let restored: Vec<(u64, TerminalPane)> = panes
            .iter()
            .filter_map(|p| self.restore_saved_pane(p, terminal_config, window, cx))
            .collect();
        let mut iter = restored.into_iter();
        let (first_id, first_pane) = iter.next()?;
        let mut root = PaneNode::leaf(first_id, first_pane);
        for (id, pane) in iter {
            root = PaneNode::Split {
                id: self.alloc_pane_id(),
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(root),
                second: Box::new(PaneNode::leaf(id, pane)),
            };
        }
        Some(root)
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

    pub(crate) fn active_terminal(&self) -> Option<Entity<TerminalSession>> {
        self.tabs
            .get(self.active)
            .and_then(Tab::active_pane)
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
                TerminalSessionEvent::UserInput(bytes) => {
                    if let Some(tab) = this.tabs.iter().find(|tab| {
                        tab.broadcast_input
                            && tab.leaves().iter().any(|(_, pane)| pane.terminal == *term)
                    }) {
                        let targets: Vec<_> = tab
                            .leaves()
                            .into_iter()
                            .filter(|(_, pane)| pane.terminal != *term)
                            .map(|(_, pane)| pane.terminal.clone())
                            .collect();
                        for target in targets {
                            target.update(cx, |session, cx| session.send_bytes(bytes, cx));
                        }
                    }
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
        let Some(bus) = &self.agent_bus else {
            return;
        };
        let mut snapshots: Vec<AgentSessionSnapshot> = Vec::new();
        for tab in &self.tabs {
            tab.for_each_pane(|pane| {
                snapshots.push(pane.terminal.read(cx).snapshot());
            });
        }
        bus.update_sessions(snapshots);
    }

    fn find_terminal_by_session_id(
        &self,
        session_id: Option<&str>,
        cx: &Context<Self>,
    ) -> Option<Entity<TerminalSession>> {
        if let Some(id) = session_id {
            for tab in &self.tabs {
                for (_, pane) in tab.leaves() {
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
                self.split_active_pane(
                    SplitAxis::Horizontal,
                    cwd.map(PathBuf::from),
                    window,
                    cx,
                );
            }
            AgentControlCommand::OpenFile { path } => {
                self.right_drawer = Some(RightDrawer::Files);
                self.sync_file_drawer(window, cx);
                self.ensure_file_drawer(window, cx)
                    .update(cx, |drawer, cx| drawer.focus_path(&path, cx));
                cx.notify();
            }
            AgentControlCommand::ReadTerminalBuffer {
                session_id,
                lines,
                last_command_only,
                reply,
            } => {
                let res = match self.find_terminal_by_session_id(session_id.as_deref(), cx) {
                    Some(term) => {
                        let t = term.read(cx);
                        if last_command_only {
                            t.read_last_command_output(cx).ok_or_else(|| {
                                "No completed shell command mark (OSC 133) found in this terminal."
                                    .to_owned()
                            })
                        } else {
                            Ok(t.read_scrollback_tail(lines, cx))
                        }
                    }
                    None => Err("No matching active terminal session found.".to_owned()),
                };
                let _ = reply.send(res);
            }
        }
    }

    fn unread_attention_count(&self, cx: &Context<Self>) -> usize {
        self.tabs
            .iter()
            .flat_map(Tab::leaves)
            .filter(|(_, pane)| pane.terminal.read(cx).unread_attention())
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
            let matched = self.tabs[idx]
                .leaves()
                .into_iter()
                .find(|(_, pane)| pane.terminal.read(cx).unread_attention())
                .map(|(pane_id, pane)| (pane_id, pane.terminal.clone()));
            if let Some((pane_id, terminal)) = matched {
                self.active = idx;
                self.telemetry_open = false;
                let tab = &mut self.tabs[idx];
                tab.active_pane_id = pane_id;
                if tab.zoomed_pane_id.is_some() {
                    tab.zoomed_pane_id = Some(pane_id);
                }
                terminal.update(cx, |t, cx| {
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

    pub(super) fn open_local_command_tab(
        &mut self,
        program: &str,
        args: &[String],
        cwd: Option<PathBuf>,
        title: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cfg = self.terminal_config.clone();
        let terminal =
            cx.new(|cx| TerminalSession::local_with_command(cfg, program, args, cwd, title, cx));
        let pane = self.make_pane(terminal.clone(), window, cx);
        let id = self.alloc_tab_id();
        let pane_id = self.alloc_pane_id();
        self.tabs.push(Tab::single(id, pane_id, pane));
        self.active = self.tabs.len() - 1;
        self.telemetry_open = false;
        terminal.read(cx).focus_handle().focus(window, cx);
        self.sync_last_local_cwd(cx);
        self.sync_file_drawer(window, cx);
        self.scroll_active_tab_into_view();
        self.sync_agent_bus(cx);
        self.save_session(cx);
        cx.notify();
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
        let pane_id = self.alloc_pane_id();
        self.tabs.push(Tab::single(id, pane_id, pane));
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
        {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let target_id = host.id;
            // Targets typed into Quick Connect are remembered so the palette
            // and the new-tab menu can offer them again.
            let ad_hoc = (host.id == 0 && host.protocol == HostProtocol::Ssh)
                .then(|| host.quick_connect_target());
            let _ = self.settings.update(cx, |store, cx| {
                let _ = store.update(|s| {
                    if let Some(h) = s.hosts.iter_mut().find(|h| h.id == target_id) {
                        h.last_connected = Some(now);
                    }
                    if let Some(target) = ad_hoc {
                        s.remember_connection(target);
                    }
                });
                cx.notify();
            });
        }
        let cfg = self.terminal_config.clone();
        let terminal = cx.new(|cx| TerminalSession::ssh(cfg, resolved, route, window, cx));
        let pane = self.make_pane(terminal.clone(), window, cx);
        let id = self.alloc_tab_id();
        let pane_id = self.alloc_pane_id();
        self.tabs.push(Tab::single(id, pane_id, pane));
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

    fn split_active_pane(
        &mut self,
        axis: SplitAxis,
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
        let target_pane_id = tab.active_pane_id;
        let (host_opt, inherited_cwd) = tab
            .active_pane()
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
        let split_id = self.alloc_pane_id();
        let new_pane_id = self.alloc_pane_id();
        if let Some(tab) = self.tabs.get_mut(self.active)
            && PaneNode::split_at(
                &mut tab.root,
                target_pane_id,
                axis,
                split_id,
                new_pane_id,
                pane,
            )
            .is_ok()
        {
            tab.active_pane_id = new_pane_id;
            tab.zoomed_pane_id = None;
            let broadcast = tab.broadcast_input;
            if broadcast {
                new_term.update(cx, |t, cx| t.set_mirror_input(true, cx));
            }
        }
        new_term.read(cx).focus_handle().focus(window, cx);
        self.sync_last_local_cwd(cx);
        self.sync_agent_bus(cx);
        self.save_session(cx);
        cx.notify();
    }

    fn toggle_broadcast_input(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if tab.is_vault {
            return;
        }
        let next = if tab.leaf_count() > 1 {
            !tab.broadcast_input
        } else {
            false
        };
        tab.broadcast_input = next;
        tab.for_each_pane(|pane| {
            pane.terminal.update(cx, |t, cx| t.set_mirror_input(next, cx));
        });
        cx.notify();
    }

    fn toggle_zoom_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if tab.is_vault || tab.leaf_count() <= 1 {
            return;
        }
        tab.zoomed_pane_id = if tab.zoomed_pane_id.is_some() {
            None
        } else {
            Some(tab.active_pane_id)
        };
        self.restore_active_focus(window, cx);
        cx.notify();
    }

    fn focus_pane_direction(&mut self, dir: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if tab.is_vault || tab.leaf_count() <= 1 {
            return;
        }
        let Some(next_id) = tab
            .root
            .as_ref()
            .and_then(|root| root.navigate(tab.active_pane_id, dir))
        else {
            return;
        };
        self.focus_pane_by_id(next_id, window, cx);
    }

    fn step_pane(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        if tab.is_vault || tab.leaf_count() <= 1 {
            return;
        }
        let Some(next_id) = tab.root.as_ref().and_then(|root| {
            if backward {
                root.prev_leaf(tab.active_pane_id)
            } else {
                root.next_leaf(tab.active_pane_id)
            }
        }) else {
            return;
        };
        self.focus_pane_by_id(next_id, window, cx);
    }

    fn focus_pane_by_id(&mut self, pane_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let Some(pane) = tab.root.as_ref().and_then(|root| root.find(pane_id)) else {
            return;
        };
        tab.active_pane_id = pane_id;
        if tab.zoomed_pane_id.is_some() {
            tab.zoomed_pane_id = Some(pane_id);
        }
        pane.terminal.update(cx, |t, cx| {
            t.clear_attention(cx);
            t.focus_handle().focus(window, cx);
        });
        self.sync_last_local_cwd(cx);
        self.sync_file_drawer(window, cx);
        self.sync_agent_bus(cx);
        self.save_session(cx);
        cx.notify();
    }

    fn equalize_panes(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if let Some(root) = &mut tab.root {
            root.equalize();
            self.save_session(cx);
            cx.notify();
        }
    }

    fn apply_terminal_font_zoom(
        &mut self,
        next_override: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        self.font_size_override = next_override;
        let saved = &self.settings.read(cx).current;
        let mut next_config = TerminalConfig::from_settings(saved);
        if let Some(override_size) = self.font_size_override {
            next_config.font_size = override_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        }
        if self.terminal_config != next_config {
            self.terminal_config = next_config.clone();
            for tab in &self.tabs {
                tab.for_each_pane(|pane| {
                    pane.terminal.update(cx, |terminal, cx| {
                        terminal.set_config(next_config.clone(), cx);
                    });
                });
            }
        }
        cx.notify();
    }

    fn step_terminal_font_zoom(&mut self, delta: i8, cx: &mut Context<Self>) {
        let base = self
            .font_size_override
            .unwrap_or(self.settings.read(cx).current.font_size);
        let next = (i16::from(base) + i16::from(delta))
            .clamp(i16::from(MIN_FONT_SIZE), i16::from(MAX_FONT_SIZE)) as u8;
        self.apply_terminal_font_zoom(Some(next), cx);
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
                let pane_id = if tab.active_pane().is_some_and(matches) {
                    tab.active_pane_id
                } else {
                    tab.leaves()
                        .into_iter()
                        .find(|(_, p)| matches(p))
                        .map(|(id, _)| id)?
                };
                Some((idx, pane_id))
            });
        self.ensure_file_drawer(window, cx)
            .update(cx, |drawer, cx| drawer.show_files(cx));
        self.right_drawer = Some(RightDrawer::Files);
        if let Some((idx, pane_id)) = matching_pane {
            self.tabs[idx].active_pane_id = pane_id;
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
            tab.for_each_pane(|pane| {
                pane.terminal.update(cx, |t, cx| t.trim_ui_cache(cx));
            });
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
            self.tabs.push(Tab::vault(id));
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
                    PreferencesEvent::TakeOverHost(host_name) => {
                        let target_name = host_name.clone();
                        let _ = main_win_handle.update(cx, |_, main_win, cx| {
                            main_win.activate_window();
                            let _ = ws_weak.update(cx, |ws, cx| {
                                let host = ws
                                    .settings
                                    .read(cx)
                                    .current
                                    .hosts
                                    .iter()
                                    .find(|h| h.name == target_name)
                                    .cloned();
                                if let Some(host) = host {
                                    ws.connect_host(host, main_win, cx);
                                }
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
                QuickConnectEvent::SwitchTab(idx) => {
                    if *idx < this.tabs.len() {
                        this.active = *idx;
                        this.telemetry_open = false;
                        this.restore_active_focus(window, cx);
                        this.sync_file_drawer(window, cx);
                        this.scroll_active_tab_into_view();
                    }
                }
                QuickConnectEvent::AttachHerdrAgent { target, label, cwd } => {
                    this.open_herdr_attach_tab(
                        Some(target.clone()),
                        cwd.clone().map(PathBuf::from),
                        Some(label.clone()),
                        window,
                        cx,
                    );
                }
                QuickConnectEvent::ToggleTunnel(id) => {
                    let id = *id;
                    this.ensure_tunnels(window, cx)
                        .update(cx, |t, cx| t.toggle_rule_by_id(id, window, cx));
                }
                QuickConnectEvent::NewLocalTab => this.new_tab(window, cx),
                QuickConnectEvent::NewWindow => {
                    window.dispatch_action(Box::new(crate::NewWindow), cx);
                }
                QuickConnectEvent::NewGitWorktree => this.open_worktree_modal(window, cx),
                QuickConnectEvent::SplitHorizontal => {
                    this.split_active_pane(SplitAxis::Horizontal, None, window, cx);
                }
                QuickConnectEvent::SplitVertical => {
                    this.split_active_pane(SplitAxis::Vertical, None, window, cx);
                }
                QuickConnectEvent::ToggleZoomPane => this.toggle_zoom_pane(window, cx),
                QuickConnectEvent::EqualizePanes => this.equalize_panes(cx),
                QuickConnectEvent::ToggleBroadcastInput => this.toggle_broadcast_input(cx),
                QuickConnectEvent::ClearBuffer => {
                    if let Some(terminal) = this.active_terminal() {
                        terminal.update(cx, |t, cx| t.clear_buffer(cx));
                    }
                }
                QuickConnectEvent::ExportSessionLog => {
                    if let Some(terminal) = this.active_terminal() {
                        terminal.update(cx, |t, cx| t.export_scrollback(window, cx));
                    }
                }
                QuickConnectEvent::ZoomIn => this.step_terminal_font_zoom(1, cx),
                QuickConnectEvent::ZoomOut => this.step_terminal_font_zoom(-1, cx),
                QuickConnectEvent::ResetZoom => this.apply_terminal_font_zoom(None, cx),
                QuickConnectEvent::ToggleFilesDrawer => {
                    this.toggle_right_drawer(RightDrawer::Files, window, cx);
                }
                QuickConnectEvent::ToggleSnippetsDrawer => {
                    this.toggle_right_drawer(RightDrawer::Snippets, window, cx);
                }
                QuickConnectEvent::ToggleHerdrDrawer => {
                    this.toggle_right_drawer(RightDrawer::Herdr, window, cx);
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
                        tab.for_each_pane(|pane| {
                            pane.terminal.update(cx, |t, cx| t.shutdown(cx));
                        });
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
        let Some((tab_idx, pane_id)) = self.tabs.iter().enumerate().find_map(|(t_idx, tab)| {
            tab.leaves()
                .into_iter()
                .find(|(_, pane)| pane.terminal == *terminal)
                .map(|(p_id, _)| (t_idx, p_id))
        }) else {
            return;
        };

        if self.tabs[tab_idx].leaf_count() <= 1 {
            self.close_tab(tab_idx, window, cx);
            return;
        }
        self.close_pane_by_id(tab_idx, pane_id, window, cx);
    }

    fn close_pane_by_id(
        &mut self,
        tab_idx: usize,
        pane_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get_mut(tab_idx) else {
            return;
        };
        let Some((removed, next_focus)) = PaneNode::remove_node(&mut tab.root, pane_id) else {
            return;
        };
        if self
            .docker_logs
            .as_ref()
            .is_some_and(|st| st.session == removed.terminal)
        {
            self.docker_logs = None;
        }
        removed.terminal.update(cx, |t, cx| t.shutdown(cx));

        let remaining_count = tab.leaf_count();
        if remaining_count == 0 {
            self.close_tab(tab_idx, window, cx);
            return;
        }
        if tab.active_pane_id == pane_id {
            tab.active_pane_id = next_focus
                .or_else(|| tab.root.as_ref().map(PaneNode::first_leaf_id))
                .unwrap_or(0);
        }
        if remaining_count <= 1 {
            tab.zoomed_pane_id = None;
            tab.broadcast_input = false;
            if let Some(only) = tab.root.as_ref().and_then(|r| r.find(r.first_leaf_id())) {
                only.terminal.update(cx, |t, cx| t.set_mirror_input(false, cx));
            }
        } else if tab.zoomed_pane_id == Some(pane_id) {
            tab.zoomed_pane_id = None;
        }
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

    fn push_closed_tab(&mut self, tab: &Tab, cx: &Context<Self>) {
        if let Some(saved) = snapshot_tab(tab, cx) {
            self.closed_tabs.push(saved);
            if self.closed_tabs.len() > 20 {
                let drop = self.closed_tabs.len() - 20;
                self.closed_tabs.drain(0..drop);
            }
        }
    }

    fn restore_saved_tab_item(
        &mut self,
        tab: SavedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Tab> {
        let SavedTab::Terminal {
            panes,
            active_pane,
            layout,
            custom_title,
            pinned,
        } = tab
        else {
            return None;
        };
        let terminal_config = self.terminal_config.clone();
        let root = if let Some(saved_node) = layout {
            self.restore_saved_pane_node(&saved_node, &terminal_config, window, cx)
        } else {
            self.restore_flat_panes(&panes, &terminal_config, window, cx)
        }?;
        let id = self.alloc_tab_id();
        let active_pane_id = root
            .leaf_id_at(active_pane)
            .unwrap_or_else(|| root.first_leaf_id());
        Some(Tab {
            id,
            is_vault: false,
            root: Some(root),
            active_pane_id,
            zoomed_pane_id: None,
            broadcast_input: false,
            custom_title,
            pinned,
        })
    }

    fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(saved) = self.closed_tabs.pop() {
            if let Some(tab) = self.restore_saved_tab_item(saved, window, cx) {
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
                self.telemetry_open = false;
                self.restore_active_focus(window, cx);
                self.sync_last_local_cwd(cx);
                self.sync_file_drawer(window, cx);
                self.sync_agent_bus(cx);
                self.save_session(cx);
                self.scroll_active_tab_into_view();
                cx.notify();
                return;
            }
        }
        crate::notify::info(
            self.language
                .text("No recently closed tabs to reopen.", "没有可恢复的已关闭标签页。"),
            window,
            cx,
        );
    }

    fn toggle_pin_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.pinned = !tab.pinned;
            self.save_session(cx);
            cx.notify();
        }
    }

    fn open_rename_tab_modal(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };
        let initial = tab.custom_title.clone().unwrap_or_default();
        let placeholder = self
            .language
            .text("Custom tab title (leave empty to reset)", "自定义标签名称（留空恢复默认）");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |state, cx| {
            state.set_value(initial, window, cx);
            state.focus(window, cx);
        });
        let sub = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.commit_rename_tab(window, cx);
            }
        });
        self.renaming_tab = Some((tab_id, input, sub));
        cx.notify();
    }

    fn commit_rename_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((tab_id, input, _)) = self.renaming_tab.take() else {
            return;
        };
        let title = input.read(cx).value().trim().to_owned();
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.custom_title = (!title.is_empty()).then_some(title);
            self.save_session(cx);
        }
        self.restore_active_focus(window, cx);
        cx.notify();
    }

    fn cancel_rename_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming_tab.take().is_some() {
            self.restore_active_focus(window, cx);
            cx.notify();
        }
    }

    fn render_rename_tab_modal(
        &self,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let (_, input, _) = self.renaming_tab.as_ref()?;
        let lang = self.language;
        Some(
            div()
                .id("rename-tab-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .bg(rgba(0x00000066))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.cancel_rename_tab(window, cx);
                    }),
                )
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.cancel_rename_tab(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(
                    div()
                        .id("rename-tab-card")
                        .w(px(360.))
                        .p(px(16.))
                        .rounded(px(14.))
                        .bg(rgb(colors.panel))
                        .border_1()
                        .border_color(colors.hairline_strong())
                        .shadow_2xl()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(colors.foreground))
                                .child(lang.text("Rename Tab", "重命名标签页")),
                        )
                        .child(Input::new(input).small())
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    Button::new("rename-tab-cancel")
                                        .ghost()
                                        .small()
                                        .label(lang.text("Cancel", "取消"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.cancel_rename_tab(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("rename-tab-save")
                                        .primary()
                                        .small()
                                        .label(lang.text("Save", "保存"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.commit_rename_tab(window, cx);
                                        })),
                                ),
                        ),
                ),
        )
    }

    fn open_save_preset_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = self
            .language
            .text("Preset name (e.g. Prod Debug)", "预设名称（例如 线上排查）");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.commit_save_preset(window, cx);
            }
        });
        self.preset_modal_open = true;
        self.preset_name_input = Some((input, sub));
        cx.notify();
    }

    fn commit_save_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _)) = self.preset_name_input.take() else {
            self.preset_modal_open = false;
            return;
        };
        self.preset_modal_open = false;
        let name = input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.restore_active_focus(window, cx);
            cx.notify();
            return;
        }
        let session = self.snapshot_session(cx);
        if session.tabs.is_empty() {
            self.restore_active_focus(window, cx);
            cx.notify();
            return;
        }
        let saved = self.settings.update(cx, |store, cx| {
            let res = store.update(|s| {
                let id = s.next_preset_id;
                s.next_preset_id = s.next_preset_id.saturating_add(1);
                s.presets.push(WorkspacePreset {
                    id,
                    name: name.clone(),
                    tabs: session.tabs,
                    active: session.active,
                });
            });
            if res.is_ok() {
                cx.notify();
            }
            res
        });
        if saved.is_ok() {
            crate::notify::info(
                match self.language {
                    Language::ChineseSimplified => format!("已保存工作区预设「{name}」"),
                    Language::English => format!("Saved workspace preset \"{name}\""),
                },
                window,
                cx,
            );
        }
        self.restore_active_focus(window, cx);
        cx.notify();
    }

    fn cancel_save_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preset_modal_open || self.preset_name_input.is_some() {
            self.preset_modal_open = false;
            self.preset_name_input = None;
            self.restore_active_focus(window, cx);
            cx.notify();
        }
    }

    fn apply_workspace_preset(
        &mut self,
        preset_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preset) = self
            .settings
            .read(cx)
            .current
            .presets
            .iter()
            .find(|p| p.id == preset_id)
            .cloned()
        else {
            return;
        };
        let start_idx = self.tabs.len();
        let mut restored_count = 0usize;
        for saved in preset.tabs {
            if let Some(tab) = self.restore_saved_tab_item(saved, window, cx) {
                self.tabs.push(tab);
                restored_count += 1;
            }
        }
        if restored_count > 0 {
            self.active = (start_idx + preset.active).min(self.tabs.len() - 1);
            self.telemetry_open = false;
            self.restore_active_focus(window, cx);
            self.sync_last_local_cwd(cx);
            self.sync_file_drawer(window, cx);
            self.sync_agent_bus(cx);
            self.save_session(cx);
            self.scroll_active_tab_into_view();
            cx.notify();
        }
    }

    fn delete_workspace_preset(&mut self, preset_id: u64, cx: &mut Context<Self>) {
        self.settings.update(cx, |store, cx| {
            let _ = store.update(|s| {
                s.presets.retain(|p| p.id != preset_id);
            });
            cx.notify();
        });
        cx.notify();
    }

    fn render_preset_modal(
        &self,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if !self.preset_modal_open {
            return None;
        }
        let (input, _) = self.preset_name_input.as_ref()?;
        let lang = self.language;
        Some(
            div()
                .id("save-preset-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .bg(rgba(0x00000066))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.cancel_save_preset(window, cx);
                    }),
                )
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.cancel_save_preset(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(
                    div()
                        .id("save-preset-card")
                        .w(px(360.))
                        .p(px(16.))
                        .rounded(px(14.))
                        .bg(rgb(colors.panel))
                        .border_1()
                        .border_color(colors.hairline_strong())
                        .shadow_2xl()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(colors.foreground))
                                .child(lang.text("Save Workspace Preset", "保存工作区预设")),
                        )
                        .child(Input::new(input).small())
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    Button::new("save-preset-cancel")
                                        .ghost()
                                        .small()
                                        .label(lang.text("Cancel", "取消"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.cancel_save_preset(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("save-preset-save")
                                        .primary()
                                        .small()
                                        .label(lang.text("Save", "保存"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.commit_save_preset(window, cx);
                                        })),
                                ),
                        ),
                ),
        )
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs[index].pinned {
            crate::notify::info(
                self.language
                    .text("Tab is pinned. Unpin it to close.", "该标签已固定，取消固定后才能关闭。"),
                window,
                cx,
            );
            return;
        }
        self.dragging_tab_id = None;
        self.tab_drop_target = None;
        self.tab_context_menu = None;
        if index == self.active {
            self.telemetry_open = false;
        }
        let removed = self.tabs.remove(index);
        self.push_closed_tab(&removed, cx);
        if removed.is_vault {
            self.release_vault_pages();
        }
        removed.for_each_pane(|pane| {
            if self
                .docker_logs
                .as_ref()
                .is_some_and(|st| st.session == pane.terminal)
            {
                self.docker_logs = None;
            }
            pane.terminal.update(cx, |t, cx| t.shutdown(cx));
        });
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
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        if !tab.is_vault && tab.leaf_count() > 1 {
            let pane_id = tab.active_pane_id;
            self.close_pane_by_id(self.active, pane_id, window, cx);
        } else {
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
        let (host_opt, cwd) = self.tabs[idx]
            .active_pane()
            .map(|p| {
                let t = p.terminal.read(cx);
                (t.host_profile().cloned(), t.cwd().map(PathBuf::from))
            })
            .unwrap_or((None, None));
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
        let pane_id = self.alloc_pane_id();
        let insert_idx = idx + 1;
        self.tabs.insert(insert_idx, Tab::single(id, pane_id, pane));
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

    fn split_tab(
        &mut self,
        tab_id: u64,
        axis: SplitAxis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        self.select_tab(idx, window, cx);
        self.split_active_pane(axis, None, window, cx);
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
        let mut kept_tabs = Vec::with_capacity(self.tabs.len());
        let mut active_id = self.tabs.get(self.active).map(|t| t.id);
        let mut released_vault = false;
        let drained: Vec<Tab> = self.tabs.drain(..).collect();
        for tab in drained {
            if tab.id == keep_id || tab.pinned {
                kept_tabs.push(tab);
            } else {
                self.push_closed_tab(&tab, cx);
                if tab.is_vault {
                    released_vault = true;
                }
                if active_id == Some(tab.id) {
                    active_id = None;
                }
                if let Some(root) = tab.root {
                    for pane in root.into_leaves() {
                        pane.terminal.update(cx, |t, cx| t.shutdown(cx));
                    }
                }
            }
        }
        if released_vault {
            self.release_vault_pages();
        }
        self.tabs = kept_tabs;
        if !self.tabs.is_empty() {
            self.active = active_id
                .and_then(|id| self.tabs.iter().position(|t| t.id == id))
                .or_else(|| self.tabs.iter().position(|t| t.id == keep_id))
                .unwrap_or(0);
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
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        let mut kept = self.tabs.drain(..=idx).collect::<Vec<_>>();
        let right: Vec<Tab> = self.tabs.drain(..).collect();
        for tab in right {
            if tab.pinned {
                kept.push(tab);
                continue;
            }
            self.push_closed_tab(&tab, cx);
            if tab.is_vault {
                self.release_vault_pages();
            }
            if let Some(root) = tab.root {
                for pane in root.into_leaves() {
                    pane.terminal.update(cx, |t, cx| t.shutdown(cx));
                }
            }
        }
        self.tabs = kept;
        self.active = active_id
            .and_then(|id| self.tabs.iter().position(|t| t.id == id))
            .unwrap_or_else(|| active_after_close_right(self.active, idx).min(self.tabs.len().saturating_sub(1)));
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
            tab.for_each_pane(|pane| {
                pane.terminal.update(cx, |t, cx| t.shutdown(cx));
            });
        }
        window.remove_window();
    }

    fn toggle_quick_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_connect_open = !self.quick_connect_open;
        if self.quick_connect_open {
            let lang = self.language;
            let open_tabs: Vec<PaletteTabItem> = self
                .tabs
                .iter()
                .enumerate()
                .filter_map(|(index, tab)| {
                    let term = tab.active_pane()?.terminal.read(cx);
                    let title = tab
                        .custom_title
                        .clone()
                        .unwrap_or_else(|| term.title().to_owned());
                    let subtitle = term
                        .host_profile()
                        .map(|h| h.endpoint())
                        .or_else(|| term.cwd().map(str::to_owned))
                        .unwrap_or_else(|| "Local shell".to_owned());
                    Some(PaletteTabItem {
                        index,
                        title,
                        subtitle,
                        is_ssh: term.is_ssh(),
                    })
                })
                .collect();
            let herdr_agents: Vec<PaletteHerdrAgent> = self
                .herdr
                .snapshot()
                .agents
                .into_iter()
                .map(|a| PaletteHerdrAgent {
                    target: a.target_ref(),
                    label: a.display_name(),
                    status: a.agent_status.label(lang).to_owned(),
                    cwd: a.effective_cwd().map(str::to_owned),
                })
                .collect();
            let pal_ctx = PaletteContext {
                open_tabs,
                herdr_agents,
            };
            self.ensure_quick_connect(window, cx).update(cx, |qc, cx| {
                qc.set_context(pal_ctx, cx);
                qc.focus_input(window, cx);
            });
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
            let tab_id = tab.id;
            let host_profile = active_host_profile.as_ref();
            let telemetry = active_telemetry.as_ref();
            let is_split = tab.leaf_count() > 1;
            let active_id = tab.active_pane_id;
            let zoomed_id = tab.zoomed_pane_id.filter(|&id| {
                is_split && tab.root.as_ref().is_some_and(|r| r.find(id).is_some())
            });

            let panes_inner = if let Some(z_id) = zoomed_id
                && let Some(pane) = tab.root.as_ref().and_then(|r| r.find(z_id))
            {
                let term = pane.terminal.clone();
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(term)
                    .child(
                        div()
                            .id("pane-zoom-pill")
                            .cursor_pointer()
                            .absolute()
                            .top(px(8.))
                            .right(px(12.))
                            .px(px(9.))
                            .py(px(4.))
                            .rounded_full()
                            .bg(colors.popover_bg())
                            .border_1()
                            .border_color(colors.accent_border())
                            .shadow_md()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(colors.foreground))
                            .hover(|s| s.bg(colors.accent_soft()))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_zoom_pane(window, cx);
                            }))
                            .child(Icon::Monitor.render(px(11.5), colors.accent))
                            .child(
                                self.language
                                    .text("Zoomed · ⇧⌘↩", "已最大化 · ⇧⌘↩"),
                            ),
                    )
                    .into_any_element()
            } else if let Some(root) = &tab.root {
                self.render_pane_node(tab_id, root, active_id, is_split, colors, cx)
            } else {
                div().flex_1().into_any_element()
            };

            let panes_area = if tab.broadcast_input && is_split {
                let pane_count = tab.leaf_count();
                let notice = match self.language {
                    Language::English => format!(
                        "Broadcast Input Active — typing sends to all {pane_count} panes in this tab"
                    ),
                    Language::ChineseSimplified => format!(
                        "同步广播输入已开启 — 键入内容将同时发送到当前标签页的 {pane_count} 个窗格"
                    ),
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(12.))
                            .py(px(5.))
                            .bg(colors.warning_soft())
                            .border_b_1()
                            .border_color(colors.warning_border())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .child(Icon::Keyboard.render(px(13.), colors.warning()))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(colors.foreground))
                                            .child(notice),
                                    ),
                            )
                            .child(
                                Button::new("stop-broadcast-input")
                                    .ghost()
                                    .xsmall()
                                    .label(self.language.text("Stop · ⌥⇧⌘I", "停止 · ⌥⇧⌘I"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_broadcast_input(cx);
                                    })),
                            ),
                    )
                    .child(panes_inner)
                    .into_any_element()
            } else {
                panes_inner
            };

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
                .child(panes_area)
                .children(
                    (self.first_run_hint
                        && self.tabs.len() == 1
                        && active_term
                            .as_ref()
                            .is_some_and(|t| t.read(cx).host_profile().is_none()))
                    .then(|| self.first_run_hint(colors, cx)),
                );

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
                Some(RightDrawer::Herdr) => {
                    Some(self.herdr_drawer(colors, window, cx).into_any_element())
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
                if this.first_run_hint {
                    this.first_run_hint = false;
                    cx.notify();
                }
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
            .on_action(cx.listener(|this, _: &ReopenClosedTab, window, cx| {
                this.reopen_closed_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewGitWorktree, window, cx| {
                if let Some(terminal) = this.active_terminal()
                    && terminal.read(cx).is_search_open()
                {
                    terminal.update(cx, |terminal, cx| terminal.step_search_public(true, cx));
                } else {
                    this.open_worktree_modal(window, cx);
                }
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
            .on_action(cx.listener(|this, _: &SplitVertical, window, cx| {
                this.split_active_pane(SplitAxis::Horizontal, None, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &SplitHorizontal, window, cx| {
                this.split_active_pane(SplitAxis::Vertical, None, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ToggleZoomPane, window, cx| {
                this.toggle_zoom_pane(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &FocusPaneLeft, window, cx| {
                this.focus_pane_direction(Direction::Left, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &FocusPaneRight, window, cx| {
                this.focus_pane_direction(Direction::Right, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &FocusPaneUp, window, cx| {
                this.focus_pane_direction(Direction::Up, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &FocusPaneDown, window, cx| {
                this.focus_pane_direction(Direction::Down, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &FocusPrevPane, window, cx| {
                this.step_pane(true, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &FocusNextPane, window, cx| {
                this.step_pane(false, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &EqualizePanes, _, cx| {
                this.equalize_panes(cx);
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
            .on_action(cx.listener(|this, _: &ToggleHerdrDrawer, window, cx| {
                this.toggle_right_drawer(RightDrawer::Herdr, window, cx);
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
            .on_action(cx.listener(|this, _: &FindNext, _, cx| {
                if let Some(terminal) = this.active_terminal()
                    && terminal.read(cx).is_search_open()
                {
                    terminal.update(cx, |terminal, cx| terminal.step_search_public(false, cx));
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| {
                if let Some(terminal) = this.active_terminal()
                    && terminal.read(cx).is_search_open()
                {
                    terminal.update(cx, |terminal, cx| terminal.step_search_public(true, cx));
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &UseSelectionForFind, window, cx| {
                if let Some(terminal) = this.active_terminal() {
                    terminal.update(cx, |terminal, cx| {
                        terminal.use_selection_for_find(window, cx);
                    });
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &CopyLastCommandOutput, window, cx| {
                if let Some(terminal) = this.active_terminal() {
                    terminal.update(cx, |terminal, cx| {
                        terminal.copy_last_command_output(window, cx);
                    });
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &ClearBuffer, _, cx| {
                if let Some(terminal) = this.active_terminal() {
                    terminal.update(cx, |terminal, cx| terminal.clear_buffer(cx));
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleBroadcastInput, _, cx| {
                this.toggle_broadcast_input(cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ExportSessionLog, window, cx| {
                if let Some(terminal) = this.active_terminal() {
                    terminal.update(cx, |terminal, cx| terminal.export_scrollback(window, cx));
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
                this.step_terminal_font_zoom(1, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
                this.step_terminal_font_zoom(-1, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ResetZoom, _, cx| {
                this.apply_terminal_font_zoom(None, cx);
                cx.stop_propagation();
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
        if let Some(rename_modal) = self.render_rename_tab_modal(colors, cx) {
            root = root.child(rename_modal);
        }
        if let Some(preset_modal) = self.render_preset_modal(colors, cx) {
            root = root.child(preset_modal);
        }
        if let Some(logs_modal) = self.render_docker_logs_modal(colors, cx) {
            root = root.child(logs_modal);
        }
        let ws = cx.entity().downgrade();
        root = root.child(
            canvas(
                |_, _, _| (),
                move |_, (), window, _cx| {
                    let ws_move = ws.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        let _ = ws_move.update(cx, |this, cx| {
                            let Some(drag) = this.split_drag else {
                                return;
                            };
                            if event.pressed_button != Some(MouseButton::Left) {
                                this.split_drag = None;
                                this.save_session(cx);
                                cx.notify();
                                return;
                            }
                            if drag.extent <= 10.0 {
                                return;
                            }
                            let coord = match drag.axis {
                                SplitAxis::Horizontal => f32::from(event.position.x),
                                SplitAxis::Vertical => f32::from(event.position.y),
                            };
                            let ratio = (coord - drag.origin) / drag.extent;
                            if let Some(tab) = this.tabs.iter_mut().find(|t| t.id == drag.tab_id)
                                && let Some(root) = &mut tab.root
                                && root.set_ratio(drag.split_id, ratio)
                            {
                                cx.notify();
                            }
                        });
                    });
                    let ws_up = ws.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                            return;
                        }
                        let _ = ws_up.update(cx, |this, cx| {
                            if this.split_drag.take().is_some() {
                                this.save_session(cx);
                                cx.notify();
                            }
                        });
                    });
                },
            )
            .absolute()
            .size_0(),
        );
        root
    }
}

#[cfg(test)]
mod tests;
