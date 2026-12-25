mod hosts;
mod keychain;
mod mcp;
mod sections;
mod snippets;
mod sync;
mod tunnels;
mod widgets;

use std::sync::Arc;

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _,
    PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    component::{
        input::{InputEvent, InputState},
        select::{SelectEvent, SelectState},
        slider::{SliderEvent, SliderState},
    },
    div, px, rgb, transparent_black,
};

use crate::icons::Icon;
use crate::mcp_bridge::McpMonitor;
use crate::platform::{apply_window_style, drag_window, hide_window};
use crate::settings::{
    DEFAULT_FONT_SIZE, Language, MAX_FONT_SIZE, MIN_FONT_SIZE, MIN_OPACITY, ScrollbackLimit,
    Settings, SettingsStore, ShellSettings, default_shortcuts,
};
use crate::sync::SyncManager;
use crate::theme::{Theme, ThemeMode};
use crate::updater::UpdateManager;
use crate::vault::{export_vault, import_vault, merge_vault_into};
use crate::{CloseTab, CloseWindow, MinimizeWindow, ToggleFullscreen};
pub(crate) use hosts::{HostsEvent, HostsPage};
pub(crate) use keychain::KeychainPage;
pub(crate) use mcp::{McpPage, McpPageEvent};
use sections::{format_keystroke, is_executable};
pub(crate) use snippets::{SnippetsEvent, SnippetsPage};
pub(crate) use sync::SyncPage;
pub(crate) use tunnels::TunnelsPage;
#[allow(unused_imports)]
pub(crate) use widgets::{
    SelectChoice, danger_button, group_title, input_field, inset_card, inset_col_row, inset_row,
    primary_button, row_text, secondary_button, seg_item, segmented_control, toggle_switch,
    value_pill,
};
use widgets::{
    connect_timeout_select_items, font_select_items, keep_alive_select_items,
    scrollback_select_items, selected_index,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SettingsTab {
    #[default]
    Appearance,
    Terminal,
    Connection,
    Mcp,
    Sync,
    Security,
    Shortcuts,
    About,
}

impl SettingsTab {
    const ALL: [Self; 8] = [
        Self::Appearance,
        Self::Terminal,
        Self::Connection,
        Self::Mcp,
        Self::Sync,
        Self::Security,
        Self::Shortcuts,
        Self::About,
    ];

    fn label(self, language: Language) -> &'static str {
        match self {
            Self::Appearance => language.text("Appearance", "外观"),
            Self::Terminal => language.text("Terminal & Shell", "终端与 Shell"),
            Self::Connection => language.text("Connection & SFTP", "连接与传输"),
            Self::Mcp => language.text("MCP Server", "MCP 服务"),
            Self::Sync => language.text("Cloud Sync", "云同步"),
            Self::Security => language.text("Security & Vault", "安全与备份"),
            Self::Shortcuts => language.text("Shortcuts", "快捷键"),
            Self::About => language.text("About", "关于"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Appearance => Icon::Palette,
            Self::Terminal => Icon::Terminal,
            Self::Connection => Icon::Network,
            Self::Mcp => Icon::Mcp,
            Self::Sync => Icon::Cloud,
            Self::Security => Icon::Lock,
            Self::Shortcuts => Icon::Keyboard,
            Self::About => Icon::Info,
        }
    }

    fn badge_color(self) -> u32 {
        match self {
            Self::Appearance => 0xaf52de,
            Self::Terminal => 0x2c2c2e,
            Self::Connection => 0x34c759,
            Self::Mcp => 0x5856d6,
            Self::Sync => 0x30b0c7,
            Self::Security => 0xff3b30,
            Self::Shortcuts => 0x636366,
            Self::About => 0x0a84ff,
        }
    }
}


pub enum PreferencesEvent {
    RestartToUpdate,
    TakeOverHost(String),
}

pub struct Preferences {
    focus_handle: FocusHandle,
    active_tab: SettingsTab,
    theme_mode: ThemeMode,
    last_dark: Theme,
    last_light: Theme,
    store: Entity<SettingsStore>,
    shell_path: Entity<InputState>,
    font_fallback: Entity<InputState>,
    osc52_max_bytes_input: Entity<InputState>,
    command_notify_input: Entity<InputState>,
    quake_hotkey_input: Entity<InputState>,
    trigger_pattern_input: Entity<InputState>,
    trigger_new_color: Option<u32>,
    trigger_new_notify: bool,
    trigger_new_bell: bool,
    sftp_download_dir: Entity<InputState>,
    remote_editor_input: Entity<InputState>,
    herdr_socket_input: Entity<InputState>,
    vault_passphrase: Entity<InputState>,
    show_passphrase: bool,
    opacity_slider: Entity<SliderState>,
    font_size_slider: Entity<SliderState>,
    font_select: Entity<SelectState<Vec<SelectChoice<String>>>>,
    scrollback_select: Entity<SelectState<Vec<SelectChoice<ScrollbackLimit>>>>,
    keep_alive_select: Entity<SelectState<Vec<SelectChoice<u16>>>>,
    connect_timeout_select: Entity<SelectState<Vec<SelectChoice<u16>>>>,
    login_shell: bool,
    recording_shortcut_id: Option<String>,
    mcp_monitor: Arc<McpMonitor>,
    updater: Arc<UpdateManager>,
    mcp_page: Entity<McpPage>,
    sync_page: Entity<SyncPage>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<PreferencesEvent> for Preferences {}

impl Focusable for Preferences {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Preferences {
    pub fn new(
        store: Entity<SettingsStore>,
        mcp_monitor: Arc<McpMonitor>,
        updater: Arc<UpdateManager>,
        sync_manager: Arc<SyncManager>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let current = &store.read(cx).current;
        let language = current.language;
        let current_theme = current.theme;
        let theme_mode = current_theme.mode();
        let last_dark = if theme_mode == ThemeMode::Dark {
            current_theme
        } else {
            Theme::Graphite
        };
        let last_light = if theme_mode == ThemeMode::Light {
            current_theme
        } else {
            Theme::Paper
        };
        let current_opacity = current.opacity;
        let current_font_size = current.font_size;
        let current_font_family = current.font_family.clone();
        let current_scrollback = current.scrollback;
        let current_keep_alive = current.keep_alive_secs;
        let current_connect_timeout = current.connect_timeout_secs;
        let current_download_dir = current.sftp_download_dir.clone();
        let current_remote_editor = current.remote_editor.clone();
        let current_herdr_socket = current.herdr_socket_path.clone();
        let current_font_fallback = current.font_fallback.clone();
        let current_osc52_max_bytes = current.osc52_max_bytes.to_string();
        let current_command_notify = current.command_notify_secs.to_string();
        let current_quake_hotkey = current.quake_hotkey.clone();
        let (shell_path, login_shell) = (current.shell.executable.clone(), current.shell.login);

        let shell_path = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(
                    ShellSettings::system_executable()
                        .to_string_lossy()
                        .into_owned(),
                )
                .default_value(shell_path)
        });
        let sftp_download_dir = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("~/Downloads")
                .default_value(current_download_dir)
        });
        let remote_editor_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(language.text("Default OS editor (or code / zed / cursor)", "默认系统编辑器（或填 code / zed / cursor）"))
                .default_value(current_remote_editor)
        });
        let herdr_socket_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("~/.config/herdr/herdr.sock")
                .default_value(current_herdr_socket)
        });
        let font_fallback = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("PingFang SC, Symbols Nerd Font")
                .default_value(current_font_fallback)
        });
        let osc52_max_bytes_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("1048576")
                .default_value(current_osc52_max_bytes)
        });
        let command_notify_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("10")
                .default_value(current_command_notify)
        });
        let quake_hotkey_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(language.text("e.g. ⌥Space or ⌃`", "例如 ⌥Space 或 ⌃`"))
                .default_value(current_quake_hotkey)
        });
        let trigger_pattern_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(language.text("Regex (e.g. ERROR|FATAL)", "正则（例如 ERROR|FATAL）"))
        });
        let vault_passphrase = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(language.text(
                    "Enter master passphrase for export or import…",
                    "输入主密码（用于加密导出或解密导入）…",
                ))
                .masked(true)
        });

        let opacity_slider = cx.new(|_| {
            SliderState::new()
                .min(f32::from(MIN_OPACITY))
                .max(100.)
                .step(1.)
                .default_value(f32::from(current_opacity))
        });
        let font_size_slider = cx.new(|_| {
            SliderState::new()
                .min(f32::from(MIN_FONT_SIZE))
                .max(f32::from(MAX_FONT_SIZE))
                .step(1.)
                .default_value(f32::from(current_font_size))
        });

        let font_items = font_select_items(language);
        let font_ix = selected_index(&font_items, &current_font_family);
        let font_select = cx.new(|cx| SelectState::new(font_items, font_ix, window, cx));

        let sb_items = scrollback_select_items(language);
        let sb_ix = selected_index(&sb_items, &current_scrollback);
        let scrollback_select = cx.new(|cx| SelectState::new(sb_items, sb_ix, window, cx));

        let ka_items = keep_alive_select_items(language);
        let ka_ix = selected_index(&ka_items, &current_keep_alive);
        let keep_alive_select = cx.new(|cx| SelectState::new(ka_items, ka_ix, window, cx));

        let ct_items = connect_timeout_select_items(language);
        let ct_ix = selected_index(&ct_items, &current_connect_timeout);
        let connect_timeout_select = cx.new(|cx| SelectState::new(ct_items, ct_ix, window, cx));

        let opacity_sub = cx.subscribe_in(
            &opacity_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| {
                if let SliderEvent::Change(val) = event {
                    let next = val.end().round().clamp(f32::from(MIN_OPACITY), 100.) as u8;
                    if this.store.read(cx).current.opacity != next {
                        this.save_debounced(move |settings| settings.opacity = next, window, cx);
                    }
                }
            },
        );
        let font_size_sub = cx.subscribe_in(
            &font_size_slider,
            window,
            |this, _, event: &SliderEvent, window, cx| {
                if let SliderEvent::Change(val) = event {
                    let next = val
                        .end()
                        .round()
                        .clamp(f32::from(MIN_FONT_SIZE), f32::from(MAX_FONT_SIZE))
                        as u8;
                    if this.store.read(cx).current.font_size != next {
                        this.save_debounced(move |settings| settings.font_size = next, window, cx);
                    }
                }
            },
        );
        let font_select_sub = cx.subscribe_in(
            &font_select,
            window,
            |this, _, event: &SelectEvent<Vec<SelectChoice<String>>>, window, cx| {
                if let SelectEvent::Confirm(Some(family)) = event
                    && this.store.read(cx).current.font_family != *family
                {
                    let next = family.clone();
                    this.save(move |settings| settings.font_family = next, window, cx);
                }
            },
        );
        let scrollback_sub = cx.subscribe_in(
            &scrollback_select,
            window,
            |this, _, event: &SelectEvent<Vec<SelectChoice<ScrollbackLimit>>>, window, cx| {
                if let SelectEvent::Confirm(Some(limit)) = event
                    && this.store.read(cx).current.scrollback != *limit
                {
                    let next = *limit;
                    this.save(move |settings| settings.scrollback = next, window, cx);
                }
            },
        );
        let keep_alive_sub = cx.subscribe_in(
            &keep_alive_select,
            window,
            |this, _, event: &SelectEvent<Vec<SelectChoice<u16>>>, window, cx| {
                if let SelectEvent::Confirm(Some(secs)) = event
                    && this.store.read(cx).current.keep_alive_secs != *secs
                {
                    let next = *secs;
                    this.save(move |settings| settings.keep_alive_secs = next, window, cx);
                }
            },
        );
        let connect_timeout_sub = cx.subscribe_in(
            &connect_timeout_select,
            window,
            |this, _, event: &SelectEvent<Vec<SelectChoice<u16>>>, window, cx| {
                if let SelectEvent::Confirm(Some(secs)) = event
                    && this.store.read(cx).current.connect_timeout_secs != *secs
                {
                    let next = *secs;
                    this.save(move |settings| settings.connect_timeout_secs = next, window, cx);
                }
            },
        );
        let download_dir_sub = cx.subscribe_in(
            &sftp_download_dir,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let next = state.read(cx).value().trim().to_owned();
                    if !next.is_empty() && this.store.read(cx).current.sftp_download_dir != next {
                        this.save(move |settings| settings.sftp_download_dir = next, window, cx);
                    }
                }
            },
        );
        let font_fallback_sub = cx.subscribe_in(
            &font_fallback,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let next = state.read(cx).value().trim().to_owned();
                    if this.store.read(cx).current.font_fallback != next {
                        this.save(move |settings| settings.font_fallback = next, window, cx);
                    }
                }
            },
        );
        let remote_editor_sub = cx.subscribe_in(
            &remote_editor_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let next = state.read(cx).value().trim().to_owned();
                    if this.store.read(cx).current.remote_editor != next {
                        this.save(move |s| s.remote_editor = next, window, cx);
                    }
                }
            },
        );
        let herdr_socket_sub = cx.subscribe_in(
            &herdr_socket_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let next = state.read(cx).value().trim().to_owned();
                    if this.store.read(cx).current.herdr_socket_path != next {
                        this.save(move |s| s.herdr_socket_path = next, window, cx);
                    }
                }
            },
        );
        let osc52_max_sub = cx.subscribe_in(
            &osc52_max_bytes_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let raw = state.read(cx).value().trim().to_owned();
                    if let Ok(bytes) = raw.parse::<usize>() {
                        let clamped = bytes.clamp(1024, 16 * 1024 * 1024);
                        if this.store.read(cx).current.osc52_max_bytes != clamped {
                            this.save(move |s| s.osc52_max_bytes = clamped, window, cx);
                        }
                    }
                }
            },
        );
        let command_notify_sub = cx.subscribe_in(
            &command_notify_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let raw = state.read(cx).value().trim().to_owned();
                    if let Ok(secs) = raw.parse::<u16>() {
                        let clamped = secs.min(3600);
                        if this.store.read(cx).current.command_notify_secs != clamped {
                            this.save(move |s| s.command_notify_secs = clamped, window, cx);
                        }
                    }
                }
            },
        );
        let quake_hotkey_sub = cx.subscribe_in(
            &quake_hotkey_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    let next = state.read(cx).value().trim().to_owned();
                    if !next.is_empty() && crate::platform::parse_global_hotkey(&next).is_none() {
                        crate::notify::error(
                            this.store.read(cx).current.language.text(
                                "Invalid hotkey format. Try ⌥Space, ⌃`, or ctrl-shift-space.",
                                "全局热键格式无效，请尝试 ⌥Space、⌃` 或 ctrl-shift-space。",
                            ),
                            window,
                            cx,
                        );
                        return;
                    }
                    if this.store.read(cx).current.quake_hotkey != next {
                        this.save(move |s| s.quake_hotkey = next, window, cx);
                    }
                }
            },
        );
        let trigger_enter_sub = cx.subscribe_in(
            &trigger_pattern_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add_trigger_rule(window, cx);
                }
            },
        );
        let passphrase_sub = cx.subscribe_in(
            &vault_passphrase,
            window,
            |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        );

        if let Some(msg) = store.read(cx).load_error() {
            crate::notify::error(msg.to_owned(), window, cx);
        }

        let initial_opacity = current_opacity;
        let initial_dark = current_theme.colors().dark;
        window.defer(cx, move |window, cx| {
            apply_window_style(window, initial_opacity, initial_dark, cx);
        });
        // On macOS, gpui-pre-macos 0.3.7 drops `accesskit_macos::SubclassingAdapter`
        // during `NSWindow` teardown, which resets `contentView`'s isa class while
        // AppKit's `_NSTouchBarFinderObservation` still holds a KVO observer on
        // `nextResponder`, causing an uncatchable `NSRangeException`. Hiding the
        // singleton Settings window via `orderOut:` avoids destroying the NSWindow
        // mid-session and makes reopening `⌘,` instantaneous.
        window.on_window_should_close(cx, |window, _cx| !hide_window(window));
        let style_sub = cx.observe_in(&store, window, |_this, store, window, cx| {
            let saved = &store.read(cx).current;
            apply_window_style(window, saved.opacity, saved.theme.colors().dark, cx);
            cx.notify();
        });

        let mcp_page = cx.new(|cx| McpPage::new(store.clone(), Arc::clone(&mcp_monitor), window, cx));
        let mcp_sub = cx.subscribe(&mcp_page, |_, _, ev: &McpPageEvent, cx| match ev {
            McpPageEvent::TakeOverHost(host) => cx.emit(PreferencesEvent::TakeOverHost(host.clone())),
        });
        let sync_page = cx.new(|cx| SyncPage::new(store.clone(), sync_manager, window, cx));

        Self {
            focus_handle: cx.focus_handle(),
            active_tab: SettingsTab::Appearance,
            theme_mode,
            last_dark,
            last_light,
            store,
            shell_path,
            font_fallback,
            osc52_max_bytes_input,
            command_notify_input,
            quake_hotkey_input,
            trigger_pattern_input,
            trigger_new_color: Some(0xff5f56),
            trigger_new_notify: true,
            trigger_new_bell: false,
            sftp_download_dir,
            remote_editor_input,
            herdr_socket_input,
            vault_passphrase,
            show_passphrase: false,
            opacity_slider,
            font_size_slider,
            font_select,
            scrollback_select,
            keep_alive_select,
            connect_timeout_select,
            login_shell,
            recording_shortcut_id: None,
            mcp_monitor,
            updater,
            mcp_page,
            sync_page,
            _subs: vec![
                style_sub,
                mcp_sub,
                opacity_sub,
                font_size_sub,
                font_select_sub,
                scrollback_sub,
                keep_alive_sub,
                connect_timeout_sub,
                download_dir_sub,
                remote_editor_sub,
                herdr_socket_sub,
                font_fallback_sub,
                osc52_max_sub,
                command_notify_sub,
                quake_hotkey_sub,
                trigger_enter_sub,
                passphrase_sub,
            ],
        }
    }

    pub fn notify_mcp(&mut self, cx: &mut Context<Self>) {
        self.mcp_page.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn add_trigger_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pattern = self.trigger_pattern_input.read(cx).value().trim().to_owned();
        if pattern.is_empty() {
            return;
        }
        let test = gpui_terminal::TriggerSet::compile([(0, pattern.clone(), false, false, None)]);
        if test.is_empty() {
            crate::notify::error(
                self.store.read(cx).current.language.text(
                    "Invalid regular expression pattern.",
                    "正则表达式无效，请检查语法。",
                ),
                window,
                cx,
            );
            return;
        }
        let color = self.trigger_new_color;
        let notify = self.trigger_new_notify;
        let bell = self.trigger_new_bell;
        self.save(
            move |s| {
                let id = s.next_trigger_id;
                s.next_trigger_id = s.next_trigger_id.saturating_add(1);
                s.triggers.push(crate::settings::TriggerRule {
                    id,
                    pattern,
                    enabled: true,
                    notify,
                    bell,
                    color,
                });
            },
            window,
            cx,
        );
        self.trigger_pattern_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
        });
    }

    pub fn notify_sync(&mut self, cx: &mut Context<Self>) {
        self.sync_page.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub fn sync_from_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.store.read(cx).current.clone();
        self.theme_mode = current.theme.mode();
        match self.theme_mode {
            ThemeMode::Dark => self.last_dark = current.theme,
            ThemeMode::Light => self.last_light = current.theme,
        }
        self.login_shell = current.shell.login;
        let shell_exec = current.shell.executable.clone();
        self.shell_path
            .update(cx, |input, cx| input.set_value(shell_exec, window, cx));
        let dl_dir = current.sftp_download_dir.clone();
        self.sftp_download_dir
            .update(cx, |input, cx| input.set_value(dl_dir, window, cx));
        let fallback_fonts = current.font_fallback.clone();
        self.font_fallback
            .update(cx, |input, cx| input.set_value(fallback_fonts, window, cx));
        self.opacity_slider
            .update(cx, |s, cx| s.set_value(f32::from(current.opacity), window, cx));
        self.font_size_slider
            .update(cx, |s, cx| s.set_value(f32::from(current.font_size), window, cx));
        let language = current.language;
        self.font_select.update(cx, |select, cx| {
            select.set_items(font_select_items(language), window, cx);
            select.set_selected_value(&current.font_family, window, cx);
        });
        self.scrollback_select.update(cx, |select, cx| {
            select.set_items(scrollback_select_items(language), window, cx);
            select.set_selected_value(&current.scrollback, window, cx);
        });
        self.keep_alive_select.update(cx, |select, cx| {
            select.set_items(keep_alive_select_items(language), window, cx);
            select.set_selected_value(&current.keep_alive_secs, window, cx);
        });
        self.connect_timeout_select.update(cx, |select, cx| {
            select.set_items(connect_timeout_select_items(language), window, cx);
            select.set_selected_value(&current.connect_timeout_secs, window, cx);
        });
        cx.notify();
    }

    pub fn notify_updater(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    pub fn open_about_tab(&mut self, cx: &mut Context<Self>) {
        self.active_tab = SettingsTab::About;
        self.recording_shortcut_id = None;
        cx.notify();
    }

    pub fn open_mcp_approvals_tab(&mut self, cx: &mut Context<Self>) {
        self.active_tab = SettingsTab::Mcp;
        self.recording_shortcut_id = None;
        self.mcp_page.update(cx, |mcp, cx| mcp.open_sessions_tab(cx));
        cx.notify();
    }

    fn select_theme(&mut self, choice: Theme, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_mode = choice.mode();
        match self.theme_mode {
            ThemeMode::Dark => self.last_dark = choice,
            ThemeMode::Light => self.last_light = choice,
        }
        self.save(|settings| settings.theme = choice, window, cx);
    }

    fn select_theme_mode(&mut self, mode: ThemeMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.theme_mode == mode {
            return;
        }
        self.theme_mode = mode;
        let target = match mode {
            ThemeMode::Dark => self.last_dark,
            ThemeMode::Light => self.last_light,
        };
        self.save(|settings| settings.theme = target, window, cx);
    }

    fn language(&self, cx: &App) -> Language {
        self.store.read(cx).current.language
    }

    /// Updates settings in memory immediately for 120 FPS live slider preview,
    /// coalescing the fsync disk write off the UI thread after 250 ms of idle.
    fn save_debounced(
        &mut self,
        change: impl FnOnce(&mut Settings),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let window_handle = window.window_handle();
        let result = self.store.update(cx, |store, cx| {
            let revision = store.update_in_memory(change)?;
            cx.notify();
            // The workspace retains the store even when it drops Preferences.
            cx.spawn(async move |store, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let Some(write) = store
                    .update(cx, |store, _| store.pending_write(revision))
                    .ok()
                    .flatten()
                else {
                    return;
                };
                if let Err(error) = cx
                    .background_executor()
                    .spawn(async move { write.persist() })
                    .await
                {
                    let _ = window_handle.update(cx, |_, window, cx| {
                        crate::notify::error(error, window, cx);
                    });
                }
            })
            .detach();
            Ok::<_, String>(())
        });
        if let Err(error) = result {
            crate::notify::error(error, window, cx);
        }
        cx.notify();
    }

    fn save(
        &mut self,
        change: impl FnOnce(&mut Settings),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = self.store.update(cx, |store, cx| {
            let result = store.update(change);
            if result.is_ok() {
                cx.notify();
            }
            result
        });
        match result {
            Ok(()) => {
                cx.notify();
                true
            }
            Err(error) => {
                crate::notify::error(error, window, cx);
                cx.notify();
                false
            }
        }
    }

    fn set_language(&mut self, language: Language, window: &mut Window, cx: &mut Context<Self>) {
        if self.save(|settings| settings.language = language, window, cx) {
            let current = self.store.read(cx).current.clone();
            let font_items = font_select_items(language);
            self.font_select.update(cx, |select, cx| {
                select.set_items(font_items, window, cx);
                select.set_selected_value(&current.font_family, window, cx);
            });
            let sb_items = scrollback_select_items(language);
            self.scrollback_select.update(cx, |select, cx| {
                select.set_items(sb_items, window, cx);
                select.set_selected_value(&current.scrollback, window, cx);
            });
            let ka_items = keep_alive_select_items(language);
            self.keep_alive_select.update(cx, |select, cx| {
                select.set_items(ka_items, window, cx);
                select.set_selected_value(&current.keep_alive_secs, window, cx);
            });
            let ct_items = connect_timeout_select_items(language);
            self.connect_timeout_select.update(cx, |select, cx| {
                select.set_items(ct_items, window, cx);
                select.set_selected_value(&current.connect_timeout_secs, window, cx);
            });
            self.vault_passphrase.update(cx, |input, cx| {
                input.set_placeholder(
                    language.text(
                        "Enter master passphrase for export or import…",
                        "输入主密码（用于加密导出或解密导入）…",
                    ),
                    window,
                    cx,
                );
            });
        }
    }

    fn reset_font_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.font_size_slider.update(cx, |slider, cx| {
            slider.set_value(f32::from(DEFAULT_FONT_SIZE), window, cx);
        });
        self.save(|s| s.font_size = DEFAULT_FONT_SIZE, window, cx);
    }

    fn save_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let language = self.language(cx);
        let shell = ShellSettings {
            executable: self.shell_path.read(cx).value().trim().to_owned(),
            login: self.login_shell,
        };
        if !shell.executable.is_empty() && !is_executable(&shell) {
            crate::notify::error(
                language.text(
                    "Enter the absolute path to an executable shell.",
                    "请输入可执行 Shell 的绝对路径。",
                ),
                window,
                cx,
            );
            return;
        }
        if self.save(move |settings| settings.shell = shell, window, cx) {
            crate::notify::success(
                language.text(
                    "Saved for new terminal tabs.",
                    "Shell 设置已保存，将在下次新建终端标签时生效。",
                ),
                window,
                cx,
            );
        }
    }

    fn choose_download_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let language = self.language(cx);
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                language
                    .text("Choose Default Download Folder", "选择默认下载目录")
                    .into(),
            ),
        });
        let window_handle = window.window_handle();
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.first()
            {
                let path_str = path.to_string_lossy().into_owned();
                let _ = window_handle.update(cx, |_, window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        let value = path_str.clone();
                        this.sftp_download_dir.update(cx, |input, cx| {
                            input.set_value(value, window, cx);
                        });
                        this.save(
                            move |s| s.sftp_download_dir = path_str,
                            window,
                            cx,
                        );
                    });
                });
            }
        })
        .detach();
    }

    fn toggle_passphrase_visibility(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_passphrase = !self.show_passphrase;
        let masked = !self.show_passphrase;
        self.vault_passphrase.update(cx, |input, cx| {
            input.set_masked(masked, window, cx);
        });
        cx.notify();
    }

    fn export_vault_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let language = self.language(cx);
        let passphrase = self.vault_passphrase.read(cx).value().to_string();
        if passphrase.is_empty() {
            crate::notify::error(
                language.text(
                    "Enter a master passphrase to encrypt the vault.",
                    "请先输入主密码以加密备份。",
                ),
                window,
                cx,
            );
            return;
        }
        let settings_snapshot = self.store.read(cx).current.clone();
        let default_dir = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&default_dir, Some("portus.portus-vault"));
        let window_handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(path))) = receiver.await {
                // Run Argon2id key derivation + AES-GCM encryption + file write off the UI thread.
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        let bytes = export_vault(&settings_snapshot, &passphrase)?;
                        std::fs::write(&path, bytes).map_err(|e| e.to_string())
                    })
                    .await;
                let _ = window_handle.update(cx, |_, window, cx| match res {
                    Ok(()) => crate::notify::success(
                        language.text("Encrypted vault exported.", "加密备份已导出。"),
                        window,
                        cx,
                    ),
                    Err(err) => crate::notify::error(err, window, cx),
                });
            }
        })
        .detach();
    }

    fn import_vault_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let language = self.language(cx);
        let passphrase = self.vault_passphrase.read(cx).value().to_string();
        if passphrase.is_empty() {
            crate::notify::error(
                language.text("Enter the vault master passphrase first.", "请先输入主密码。"),
                window,
                cx,
            );
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                language
                    .text("Choose an encrypted Portus vault", "选择加密备份文件")
                    .into(),
            ),
        });
        let window_handle = window.window_handle();
        cx.spawn(async move |view, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.into_iter().next()
            {
                // Run disk read + Argon2id key derivation + AES-GCM decryption off the UI thread.
                let res = cx
                    .background_executor()
                    .spawn(async move {
                        std::fs::read(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|bytes| import_vault(&bytes, &passphrase))
                    })
                    .await;
                let _ = window_handle.update(cx, |_, window, cx| match res {
                    Ok(payload) => {
                        let _ = view.update(cx, |this, cx| {
                            let mut counts = (0, 0, 0);
                            if this.save(
                                |settings| counts = merge_vault_into(settings, payload),
                                window,
                                cx,
                            ) {
                                let msg = match language {
                                    Language::English => format!(
                                        "Imported {} hosts, {} snippets, {} tunnels.",
                                        counts.0, counts.1, counts.2
                                    ),
                                    Language::ChineseSimplified => format!(
                                        "已导入 {} 台主机、{} 个片段、{} 条隧道。",
                                        counts.0, counts.1, counts.2
                                    ),
                                };
                                crate::notify::success(msg, window, cx);
                            }
                        });
                    }
                    Err(err) => crate::notify::error(err, window, cx),
                });
            }
        })
        .detach();
    }

    fn reset_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let language = self.language(cx);
        self.recording_shortcut_id = None;
        if self.save(|s| s.shortcuts = default_shortcuts(), window, cx) {
            crate::notify::success(
                language.text("Default shortcuts restored.", "已恢复全部默认快捷键。"),
                window,
                cx,
            );
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let Some(target_id) = self.recording_shortcut_id.clone() else {
            if key == "escape" {
                if !hide_window(window) {
                    window.remove_window();
                }
                cx.stop_propagation();
            }
            return;
        };
        if key == "escape" {
            self.recording_shortcut_id = None;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if matches!(
            key,
            "shift" | "control" | "alt" | "platform" | "meta" | "super"
        ) {
            return;
        }
        let formatted = format_keystroke(event);
        self.recording_shortcut_id = None;
        let language = self.language(cx);
        self.save(
            move |settings| {
                if let Some(binding) = settings.shortcuts.iter_mut().find(|b| b.id == target_id) {
                    binding.keys = formatted.clone();
                } else {
                    settings.shortcuts.push(crate::settings::ShortcutBinding {
                        id: target_id,
                        keys: formatted.clone(),
                    });
                }
            },
            window,
            cx,
        );
        crate::notify::info(
            language.text("Shortcut updated.", "快捷键已更新。"),
            window,
            cx,
        );
        cx.stop_propagation();
    }

    fn open_config_folder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let language = self.language(cx);
        let Some(dir) = self.store.read(cx).config_dir().map(|p| p.to_path_buf()) else {
            crate::notify::error(
                language.text("Config directory unavailable.", "无法定位配置目录。"),
                window,
                cx,
            );
            return;
        };
        if let Err(err) = std::fs::create_dir_all(&dir) {
            crate::notify::error(err.to_string(), window, cx);
            return;
        }
        #[cfg(target_os = "macos")]
        let res = std::process::Command::new("open").arg(&dir).spawn();
        #[cfg(target_os = "linux")]
        let res = std::process::Command::new("xdg-open").arg(&dir).spawn();
        #[cfg(target_os = "windows")]
        let res = std::process::Command::new("explorer").arg(&dir).spawn();
        match res {
            Ok(_) => crate::notify::info(
                language.text("Opened config directory.", "已在文件管理器中打开配置目录。"),
                window,
                cx,
            ),
            Err(err) => crate::notify::error(err.to_string(), window, cx),
        }
    }

    fn export_diagnostics(&self, window: &mut Window, cx: &mut Context<Self>) {
        let language = self.language(cx);
        let saved = &self.store.read(cx).current;
        let report = format!(
            "Portus Diagnostics v{}\nOS: {}\nArch: {}\nTheme: {:?}\nLanguage: {:?}\nHosts: {}\nKeychain entries: {}\nSnippets: {}\nTunnels: {}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            saved.theme,
            saved.language,
            saved.hosts.len(),
            saved.keychain.len(),
            saved.snippets.len(),
            saved.tunnels.len(),
        );
        let default_dir = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&default_dir, Some("portus-diagnostics.txt"));
        let window_handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(path))) = receiver.await {
                let res = std::fs::write(&path, report);
                let _ = window_handle.update(cx, |_, window, cx| match res {
                    Ok(()) => crate::notify::success(
                        language.text("Sanitized diagnostics exported.", "已导出脱敏诊断日志。"),
                        window,
                        cx,
                    ),
                    Err(err) => crate::notify::error(err.to_string(), window, cx),
                });
            }
        })
        .detach();
    }
}

impl Render for Preferences {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let saved = self.store.read(cx).current.clone();
        let colors = saved.theme.colors_for(saved.opacity);
        let language = saved.language;
        let top_safe = if cfg!(target_os = "macos") && !window.is_fullscreen() {
            px(38.)
        } else {
            px(12.)
        };

        let nav = div()
            .w(px(214.))
            .flex_shrink_0()
            .h_full()
            .p(px(8.))
            .pr_0()
            .flex()
            .child(
                div()
                    .size_full()
                    .rounded(px(16.))
                    .bg(colors.glass_island_bg(saved.opacity))
                    .border_1()
                    .border_color(colors.glass_rim())
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(top_safe)
                            .w_full()
                            .flex_shrink_0()
                            .on_mouse_down(MouseButton::Left, drag_window),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .px(px(9.))
                            .pb(px(12.))
                            .flex()
                            .flex_col()
                            .gap(px(2.5))
                            .children(SettingsTab::ALL.into_iter().enumerate().map(|(ix, tab)| {
                                let active = self.active_tab == tab;
                                div()
                                    .id(("settings-nav", ix))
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
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.active_tab = tab;
                                        this.recording_shortcut_id = None;
                                        cx.notify();
                                    }))
                                    .child(tab.icon().badge_with_color(px(20.), tab.badge_color()))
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
                                            .child(tab.label(language)),
                                    )
                                    .children(
                                        (tab == SettingsTab::Mcp)
                                            .then(|| {
                                                let pending = self.mcp_monitor.pending_count();
                                                (pending > 0).then(|| {
                                                    div()
                                                        .px(px(6.))
                                                        .py(px(1.))
                                                        .rounded_full()
                                                        .bg(colors.warning_soft())
                                                        .text_size(px(10.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(colors.warning()))
                                                        .child(pending.to_string())
                                                })
                                            })
                                            .flatten(),
                                    )
                                    .children(
                                        (tab == SettingsTab::About)
                                            .then(|| {
                                                self.updater.status().has_pending_update().then(
                                                    || {
                                                        div()
                                                            .px(px(6.))
                                                            .py(px(1.))
                                                            .rounded_full()
                                                            .bg(colors.accent_soft())
                                                            .text_size(px(10.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(rgb(colors.accent))
                                                            .child("↑")
                                                    },
                                                )
                                            })
                                            .flatten(),
                                    )
                            })),
                    ),
            );

        let pane_header = div()
            .h(px(46.))
            .w_full()
            .flex_shrink_0()
            .px(px(24.))
            .flex()
            .items_center()
            .on_mouse_down(MouseButton::Left, drag_window)
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(colors.foreground))
                    .child(self.active_tab.label(language)),
            );

        let right_body = if self.active_tab == SettingsTab::Mcp {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(self.mcp_page.clone())
                .into_any_element()
        } else if self.active_tab == SettingsTab::Sync {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(self.sync_page.clone())
                .into_any_element()
        } else {
            let pane_content = match self.active_tab {
                SettingsTab::Appearance => self.render_appearance(&saved, colors, language, cx),
                SettingsTab::Terminal => self.render_terminal(&saved, colors, language, cx),
                SettingsTab::Connection => self.render_connection(&saved, colors, language, cx),
                SettingsTab::Security => self.render_security(colors, language, cx),
                SettingsTab::Shortcuts => self.render_shortcuts(&saved, colors, language, cx),
                SettingsTab::About => self.render_about(&saved, colors, language, cx),
                SettingsTab::Mcp | SettingsTab::Sync => unreachable!(),
            };
            div()
                .id("settings-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .px(px(24.))
                .pt(px(18.))
                .pb(px(32.))
                .child(
                    div()
                        .w_full()
                        .max_w(px(660.))
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(pane_content),
                )
                .into_any_element()
        };

        let right_pane = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(pane_header)
            .child(right_body);

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(|_: &CloseTab, window, _| {
                if !hide_window(window) {
                    window.remove_window();
                }
            })
            .on_action(|_: &CloseWindow, window, _| {
                if !hide_window(window) {
                    window.remove_window();
                }
            })
            .on_action(|_: &MinimizeWindow, window, _| window.minimize_window())
            .on_action(|_: &ToggleFullscreen, window, _| window.toggle_fullscreen())
            .size_full()
            .bg(colors.content_bg(saved.opacity))
            .text_color(rgb(colors.foreground))
            .flex()
            .overflow_hidden()
            .child(nav)
            .child(right_pane)
    }
}
