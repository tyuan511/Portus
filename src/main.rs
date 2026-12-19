mod agent_bus;
#[cfg(unix)]
mod claude_hooks;
mod file_drawer;
mod file_icons;
mod icons;
mod mcp;
mod mcp_bridge;
mod notify;
mod pane_tree;
mod platform;
mod preferences;
mod protocols;
mod quick_connect;
mod settings;
mod sftp;
#[cfg(unix)]
mod shell_integration;
mod ssh;
mod sync;
mod terminal;
mod theme;
mod tunnel;
mod updater;
mod vault;
mod workspace;

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    Action, AnyWindowHandle, App, AppContext as _, Bounds, Entity, KeyBinding, Menu, MenuItem,
    SharedString, TitlebarOptions, Unbind, WindowBounds, WindowOptions, actions, application,
    point, px, size,
};

use settings::{Language, SettingsStore, ShortcutBinding, display_shortcut_to_gpui};
use workspace::{SharedWorkspaceServices, Workspace};

actions!(
    portus,
    [
        NewTab,
        ReopenClosedTab,
        NewWindow,
        NewGitWorktree,
        CloseTab,
        NextTab,
        PreviousTab,
        JumpNextAttention,
        JumpPrevPrompt,
        JumpNextPrompt,
        ShowHosts,
        ShowSnippets,
        ShowTunnels,
        ShowSettings,
        CheckForUpdates,
        ShowVault,
        SplitVertical,
        SplitHorizontal,
        ToggleZoomPane,
        FocusPaneLeft,
        FocusPaneRight,
        FocusPaneUp,
        FocusPaneDown,
        FocusPrevPane,
        FocusNextPane,
        EqualizePanes,
        ToggleBroadcastInput,
        ClearBuffer,
        ExportSessionLog,
        ToggleQuickConnect,
        ToggleSnippetsDrawer,
        ToggleFilesDrawer,
        FindInTerminal,
        FindNext,
        FindPrevious,
        UseSelectionForFind,
        CopyLastCommandOutput,
        ToggleQuakeTerminal,
        ZoomIn,
        ZoomOut,
        ResetZoom,
        CloseWindow,
        MinimizeWindow,
        ToggleFullscreen,
        Quit,
    ]
);

#[derive(Action, Clone, Debug, PartialEq, Eq)]
#[action(namespace = portus, no_json)]
struct SelectTab {
    index: usize,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--mcp-stdio") {
        mcp::run_stdio_server();
        return;
    }
    if let Some(pos) = args.iter().position(|arg| arg == "ctl" || arg == "--ctl") {
        let code = agent_bus::run_cli_subcommand(&args[pos + 1..]);
        std::process::exit(code);
    }
    application().with_assets(icons::Assets).run(|cx: &mut App| {
        gpui_kit::init(cx);
        platform::set_app_icon();
        let settings = cx.new(|_| SettingsStore::open());
        let saved = &settings.read(cx).current;
        let mut language = saved.language;
        let mut active_theme = saved.theme;
        let mut active_opacity = saved.opacity;
        let mut active_shortcuts = saved.shortcuts.clone();
        let mut active_quake_hotkey = saved.quake_hotkey.clone();
        let mut tracked_shortcuts: Vec<(String, SharedString)> = Vec::new();
        let (hotkey_tx, hotkey_rx) = async_channel::bounded::<()>(8);
        if let Err(err) = platform::register_global_hotkey(&active_quake_hotkey, hotkey_tx.clone()) {
            eprintln!("Global hotkey warning: {err}");
        }
        active_theme.colors_for(active_opacity).apply(cx);

        cx.on_action(|_: &Quit, cx| cx.quit());
        bind_static_keybindings(cx);
        apply_portus_keybindings(&active_shortcuts, &mut tracked_shortcuts, cx);
        set_menus(language, cx);

        cx.observe(&settings, move |settings, cx| {
            let saved = &settings.read(cx).current;
            let (next_language, next_theme, next_opacity, next_shortcuts, next_quake_hotkey) = (
                saved.language,
                saved.theme,
                saved.opacity,
                saved.shortcuts.clone(),
                saved.quake_hotkey.clone(),
            );
            if active_quake_hotkey != next_quake_hotkey {
                active_quake_hotkey = next_quake_hotkey;
                if let Err(err) =
                    platform::register_global_hotkey(&active_quake_hotkey, hotkey_tx.clone())
                {
                    eprintln!("Global hotkey warning: {err}");
                }
            }
            let mut refresh_menus = false;
            if language != next_language {
                language = next_language;
                refresh_menus = true;
            }
            if active_shortcuts != next_shortcuts {
                active_shortcuts = next_shortcuts;
                apply_portus_keybindings(&active_shortcuts, &mut tracked_shortcuts, cx);
                refresh_menus = true;
            }
            if refresh_menus {
                set_menus(language, cx);
            }
            if active_theme != next_theme || active_opacity != next_opacity {
                active_theme = next_theme;
                active_opacity = next_opacity;
                active_theme.colors_for(active_opacity).apply(cx);
            }
        })
        .detach();

        let open_windows: Rc<RefCell<Vec<(AnyWindowHandle, Entity<Workspace>)>>> =
            Rc::new(RefCell::new(Vec::new()));
        let quake_window: Rc<RefCell<Option<(AnyWindowHandle, Entity<Workspace>)>>> =
            Rc::new(RefCell::new(None));
        let shared_services: Rc<RefCell<Option<SharedWorkspaceServices>>> =
            Rc::new(RefCell::new(None));

        let target_window = {
            let open_windows = Rc::clone(&open_windows);
            move |cx: &App| -> Option<(AnyWindowHandle, Entity<Workspace>)> {
                let windows = open_windows.borrow();
                if let Some(active) = cx.active_window()
                    && let Some(found) = windows.iter().find(|(handle, _)| *handle == active)
                {
                    return Some(found.clone());
                }
                windows.first().cloned()
            }
        };

        let spawn_window = {
            let settings = settings.clone();
            let open_windows = Rc::clone(&open_windows);
            let shared_services = Rc::clone(&shared_services);
            move |cx: &mut App| -> bool {
                let (initial_opacity, initial_dark) = {
                    let saved = &settings.read(cx).current;
                    (saved.opacity, saved.theme.colors().dark)
                };
                let initial_bg = platform::window_background_appearance(initial_opacity);
                let mut bounds = Bounds::centered(None, size(px(1200.), px(760.)), cx);
                let cascade = open_windows.borrow().len() % 6;
                if cascade > 0 {
                    let delta = px(28. * cascade as f32);
                    bounds.origin.x += delta;
                    bounds.origin.y += delta;
                }
                let shared = shared_services.borrow().clone();
                let settings_clone = settings.clone();
                let result = gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_background: initial_bg,
                        app_id: Some(env!("CARGO_PKG_NAME").into()),
                        titlebar: Some(TitlebarOptions {
                            title: Some("Portus".into()),
                            appears_transparent: cfg!(target_os = "macos"),
                            traffic_light_position: cfg!(target_os = "macos")
                                .then(|| point(px(13.), px(13.))),
                        }),
                        app_owns_titlebar_drag: cfg!(target_os = "macos"),
                        window_min_size: Some(size(px(680.), px(400.))),
                        ..Default::default()
                    },
                    cx,
                    |window, cx| {
                        cx.new(|cx| Workspace::new_with_options(settings_clone, shared, window, cx))
                    },
                );
                match result {
                    Ok((win_handle, ws)) => {
                        if shared_services.borrow().is_none() {
                            *shared_services.borrow_mut() = Some(ws.read(cx).shared_services());
                        }
                        let _ = win_handle.update(cx, |_, window, cx| {
                            platform::apply_window_style(window, initial_opacity, initial_dark, cx);
                            window.activate_window();
                        });
                        open_windows.borrow_mut().push((win_handle, ws));
                        true
                    }
                    Err(error) => {
                        eprintln!("Could not open Portus. {error:#}");
                        false
                    }
                }
            }
        };

        if !spawn_window(cx) {
            cx.quit();
            return;
        }

        let toggle_quake_window = {
            let settings = settings.clone();
            let quake_window = Rc::clone(&quake_window);
            let shared_services = Rc::clone(&shared_services);
            move |cx: &mut App| {
                if let Some((win, ws)) = quake_window.borrow().clone() {
                    let was_visible = win
                        .update(cx, |_, window, _| platform::is_window_visible(window))
                        .unwrap_or(false);
                    if was_visible {
                        let _ = win.update(cx, |_, window, _| {
                            if !platform::hide_window(window) {
                                window.remove_window();
                            }
                        });
                    } else {
                        let _ = win.update(cx, |_, window, cx| {
                            platform::show_window(window);
                            window.activate_window();
                            ws.read(cx).active_terminal().inspect(|t| {
                                t.read(cx).focus_handle().focus(window, cx);
                            });
                        });
                        cx.activate(true);
                    }
                    return;
                }
                let (initial_opacity, initial_dark) = {
                    let saved = &settings.read(cx).current;
                    (saved.opacity, saved.theme.colors().dark)
                };
                let initial_bg = platform::window_background_appearance(initial_opacity);
                let display_bounds = cx
                    .primary_display()
                    .map(|d| d.bounds())
                    .unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.))));
                let w = display_bounds.size.width * 0.80;
                let h = display_bounds.size.height * 0.42;
                let x = display_bounds.origin.x + (display_bounds.size.width - w) * 0.5;
                let y = display_bounds.origin.y + px(28.);
                let bounds = Bounds::new(point(x, y), size(w, h));
                let shared = shared_services.borrow().clone();
                let settings_clone = settings.clone();
                if let Ok((win_handle, ws)) = gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_background: initial_bg,
                        app_id: Some(env!("CARGO_PKG_NAME").into()),
                        titlebar: Some(TitlebarOptions {
                            title: Some("Portus Quake".into()),
                            appears_transparent: cfg!(target_os = "macos"),
                            traffic_light_position: cfg!(target_os = "macos")
                                .then(|| point(px(13.), px(13.))),
                        }),
                        app_owns_titlebar_drag: cfg!(target_os = "macos"),
                        window_min_size: Some(size(px(640.), px(260.))),
                        ..Default::default()
                    },
                    cx,
                    |window, cx| {
                        cx.new(|cx| Workspace::new_with_options(settings_clone, shared, window, cx))
                    },
                ) {
                    let _ = win_handle.update(cx, |_, window, cx| {
                        platform::apply_window_style(window, initial_opacity, initial_dark, cx);
                        window.activate_window();
                    });
                    *quake_window.borrow_mut() = Some((win_handle, ws));
                    cx.activate(true);
                }
            }
        };

        cx.on_action({
            let toggle_quake_window = toggle_quake_window.clone();
            move |_: &ToggleQuakeTerminal, cx| {
                toggle_quake_window(cx);
            }
        });
        cx.spawn(async move |cx| {
            while hotkey_rx.recv().await.is_ok() {
                let _ = cx.update(|cx| toggle_quake_window(cx));
            }
        })
        .detach();

        cx.on_action({
            let spawn_window = spawn_window.clone();
            move |_: &NewWindow, cx| {
                spawn_window(cx);
            }
        });
        cx.on_action({
            let target_window = target_window.clone();
            move |_: &ShowSettings, cx| {
                if let Some((win, ws)) = target_window(cx) {
                    let _ = win.update(cx, |_, window, cx| {
                        ws.update(cx, |ws, cx| ws.open_settings(window, cx));
                    });
                }
            }
        });
        cx.on_action({
            let target_window = target_window.clone();
            move |_: &CheckForUpdates, cx| {
                if let Some((win, ws)) = target_window(cx) {
                    let _ = win.update(cx, |_, window, cx| {
                        ws.update(cx, |ws, cx| ws.open_updates_and_check(window, cx));
                    });
                }
            }
        });
        cx.on_action({
            let target_window = target_window.clone();
            move |_: &ShowHosts, cx| {
                if let Some((win, ws)) = target_window(cx) {
                    let _ = win.update(cx, |_, window, cx| {
                        ws.update(cx, |ws, cx| ws.open_hosts(None, window, cx));
                        window.activate_window();
                    });
                }
            }
        });
        cx.on_action({
            let target_window = target_window.clone();
            move |_: &ShowSnippets, cx| {
                if let Some((win, ws)) = target_window(cx) {
                    let _ = win.update(cx, |_, window, cx| {
                        ws.update(cx, |ws, cx| ws.open_snippets(window, cx));
                        window.activate_window();
                    });
                }
            }
        });
        cx.on_action(move |_: &ShowTunnels, cx| {
            if let Some((win, ws)) = target_window(cx) {
                let _ = win.update(cx, |_, window, cx| {
                    ws.update(cx, |ws, cx| ws.open_tunnels(window, cx));
                    window.activate_window();
                });
            }
        });
        cx.on_window_closed({
            let open_windows = Rc::clone(&open_windows);
            let quake_window = Rc::clone(&quake_window);
            move |cx, id| {
                if quake_window
                    .borrow()
                    .as_ref()
                    .is_some_and(|(h, _)| h.window_id() == id)
                {
                    *quake_window.borrow_mut() = None;
                }
                let mut windows = open_windows.borrow_mut();
                windows.retain(|(handle, _)| handle.window_id() != id);
                if windows.is_empty() && quake_window.borrow().is_none() {
                    cx.quit();
                }
            }
        })
        .detach();
        cx.activate(true);
    });
}

fn bind_static_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("secondary-shift-g", NewGitWorktree, None),
        KeyBinding::new("secondary-shift-w", CloseWindow, None),
        KeyBinding::new("secondary-shift-]", NextTab, None),
        KeyBinding::new("secondary-}", NextTab, None),
        KeyBinding::new("secondary-shift-[", PreviousTab, None),
        KeyBinding::new("secondary-{", PreviousTab, None),
        KeyBinding::new("secondary-shift-u", JumpNextAttention, None),
        KeyBinding::new("secondary-up", JumpPrevPrompt, None),
        KeyBinding::new("secondary-down", JumpNextPrompt, None),
        KeyBinding::new("alt-secondary-left", FocusPaneLeft, None),
        KeyBinding::new("alt-secondary-right", FocusPaneRight, None),
        KeyBinding::new("alt-secondary-up", FocusPaneUp, None),
        KeyBinding::new("alt-secondary-down", FocusPaneDown, None),
        KeyBinding::new("secondary-[", FocusPrevPane, None),
        KeyBinding::new("secondary-]", FocusNextPane, None),
        KeyBinding::new("ctrl-secondary-=", EqualizePanes, None),
        KeyBinding::new("ctrl-secondary-+", EqualizePanes, None),
        KeyBinding::new("alt-shift-secondary-i", ToggleBroadcastInput, None),
        KeyBinding::new("secondary-0", ShowVault, None),
        KeyBinding::new("secondary-f", FindInTerminal, None),
        KeyBinding::new("secondary-g", FindNext, None),
        KeyBinding::new("secondary-shift-g", FindPrevious, Some("TerminalSearch")),
        KeyBinding::new("secondary-e", UseSelectionForFind, None),
        KeyBinding::new("secondary-shift-o", CopyLastCommandOutput, None),
        KeyBinding::new("secondary-m", MinimizeWindow, None),
        KeyBinding::new("ctrl-secondary-f", ToggleFullscreen, None),
        KeyBinding::new("secondary-q", Quit, None),
    ]);
    cx.bind_keys((0..9).map(|index| {
        KeyBinding::new(
            &format!("secondary-{}", index + 1),
            SelectTab { index },
            None,
        )
    }));
}

fn push_dynamic_binding<A: Action + Clone>(
    display_keys: &str,
    action: A,
    bindings: &mut Vec<KeyBinding>,
    tracked: &mut Vec<(String, SharedString)>,
) {
    let name: SharedString = action.name().into();
    for spec in display_shortcut_to_gpui(display_keys) {
        bindings.push(KeyBinding::new(&spec, action.clone(), None));
        tracked.push((spec, name.clone()));
    }
}

fn apply_portus_keybindings(
    shortcuts: &[ShortcutBinding],
    prev: &mut Vec<(String, SharedString)>,
    cx: &mut App,
) {
    let mut bindings = Vec::with_capacity(prev.len() + shortcuts.len() * 2);
    for (spec, action_name) in prev.drain(..) {
        if gpui_kit::Keystroke::parse(&spec).is_ok() {
            bindings.push(KeyBinding::new(&spec, Unbind(action_name), None));
        }
    }
    for binding in shortcuts {
        match binding.id.as_str() {
            "cmdk" => {
                push_dynamic_binding(&binding.keys, ToggleQuickConnect, &mut bindings, prev);
            }
            "new_tab" => push_dynamic_binding(&binding.keys, NewTab, &mut bindings, prev),
            "reopen_tab" => {
                push_dynamic_binding(&binding.keys, ReopenClosedTab, &mut bindings, prev);
            }
            "new_window" => push_dynamic_binding(&binding.keys, NewWindow, &mut bindings, prev),
            "split_v" => push_dynamic_binding(&binding.keys, SplitVertical, &mut bindings, prev),
            "split_h" => push_dynamic_binding(&binding.keys, SplitHorizontal, &mut bindings, prev),
            "zoom_pane" => push_dynamic_binding(&binding.keys, ToggleZoomPane, &mut bindings, prev),
            "close_tab" => push_dynamic_binding(&binding.keys, CloseTab, &mut bindings, prev),
            "clear_buffer" => push_dynamic_binding(&binding.keys, ClearBuffer, &mut bindings, prev),
            "drawer_sftp" => {
                push_dynamic_binding(&binding.keys, ToggleFilesDrawer, &mut bindings, prev);
            }
            "drawer_snippets" => {
                push_dynamic_binding(&binding.keys, ToggleSnippetsDrawer, &mut bindings, prev);
            }
            "settings" => push_dynamic_binding(&binding.keys, ShowSettings, &mut bindings, prev),
            "zoom_in" => push_dynamic_binding(&binding.keys, ZoomIn, &mut bindings, prev),
            "zoom_out" => push_dynamic_binding(&binding.keys, ZoomOut, &mut bindings, prev),
            "zoom_reset" => push_dynamic_binding(&binding.keys, ResetZoom, &mut bindings, prev),
            _ => {}
        }
    }
    if !bindings.is_empty() {
        cx.bind_keys(bindings);
    }
}

fn set_menus(language: Language, cx: &mut App) {
    let text = |english, chinese| language.text(english, chinese);
    cx.set_menus(vec![
        Menu {
            name: "Portus".into(),
            disabled: false,
            items: vec![
                MenuItem::action(text("Settings…", "设置…"), ShowSettings),
                MenuItem::action(text("Check for Updates…", "检查更新…"), CheckForUpdates),
                MenuItem::action(text("Quit Portus", "退出 Portus"), Quit),
            ],
        },
        Menu {
            name: text("File", "文件").into(),
            disabled: false,
            items: vec![
                MenuItem::action(text("New Local Tab", "新建本地标签"), NewTab),
                MenuItem::action(text("Reopen Closed Tab", "恢复已关闭标签"), ReopenClosedTab),
                MenuItem::action(text("New Window", "新建窗口"), NewWindow),
                MenuItem::action(text("Toggle Quake Terminal", "切换下拉终端"), ToggleQuakeTerminal),
                MenuItem::action(text("New Git Worktree Tab…", "新建 Git Worktree 标签…"), NewGitWorktree),
                MenuItem::action(text("Quick Connect…", "快速连接…"), ToggleQuickConnect),
                MenuItem::action(text("Next Agent Attention", "跳转待处理 Agent"), JumpNextAttention),
                MenuItem::action(text("Find in Terminal…", "终端内搜索…"), FindInTerminal),
                MenuItem::action(text("Copy Last Command Output", "复制上一条命令输出"), CopyLastCommandOutput),
                MenuItem::action(text("Toggle Broadcast Input", "开关同步广播输入"), ToggleBroadcastInput),
                MenuItem::action(text("Export Session Log…", "导出会话日志…"), ExportSessionLog),
                MenuItem::action(text("SSH Hosts", "SSH 主机"), ShowHosts),
                MenuItem::action(text("Snippets", "命令片段"), ShowSnippets),
                MenuItem::action(text("Port Forwarding", "端口转发"), ShowTunnels),
                MenuItem::action(text("Close Tab", "关闭标签"), CloseTab),
                MenuItem::action(text("Close Window", "关闭窗口"), CloseWindow),
            ],
        },
        Menu {
            name: text("Window", "窗口").into(),
            disabled: false,
            items: vec![
                MenuItem::action(text("Minimize", "最小化"), MinimizeWindow),
                MenuItem::action(text("Toggle Full Screen", "切换全屏"), ToggleFullscreen),
                MenuItem::action(text("Previous Tab", "上一个标签"), PreviousTab),
                MenuItem::action(text("Next Tab", "下一个标签"), NextTab),
            ],
        },
    ]);
}
