mod ime;
mod io;
mod overlays;
mod types;

use std::{
    future,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render,
    Styled as _, Subscription, Window,
    component::{Sizable as _, button::{Button, ButtonVariants as _}, input::InputState},
    div, px, rgb,
};
use gpui_terminal::{
    PtyTransport, ShellMark, TerminalBuilder, TerminalEvent, TerminalProgress, TerminalView,
};
use ime::Composition;

use crate::agent_bus::AgentSessionSnapshot;
use crate::icons::Icon;
use crate::protocols::{SerialTransport, TelnetTransport, spawn_mosh_pty};
use crate::settings::{BellMode, HostProfile, HostProtocol, Language, ShellSettings};
use crate::ssh::{ServerTelemetry, SshControl, SshRoute, SshTransport, SshUiEvent};
use crate::theme::Colors;

pub use types::{
    AgentActivity, SessionTransport, TerminalConfig, TerminalSessionEvent, TerminalStatus,
};
use types::{
    alloc_session_id, build_terminal_style, custom_pty_command, directory_title, now_epoch_ms,
    reconnect_backoff_secs, shell_command, should_auto_reconnect, should_close_protocol_on_exit,
};


pub struct TerminalSession {
    session_id: String,
    terminal: Option<Entity<TerminalView<SessionTransport>>>,
    focus: FocusHandle,
    config: TerminalConfig,
    cached_colors: Colors,
    cached_fg: u32,
    title: String,
    initial_title: String,
    cwd: Option<String>,
    progress: TerminalProgress,
    agent_activity: AgentActivity,
    unread_attention: bool,
    attention_banner: Option<(String, String)>,
    last_output_ms: Arc<AtomicU64>,
    ssh_host: Option<HostProfile>,
    ssh_route: SshRoute,
    ssh_control: Option<SshControl>,
    ssh_clean_exit: Arc<AtomicBool>,
    reconnect_attempt: u32,
    reconnect_countdown: Option<u64>,
    reconnect_seq: u64,
    reconnect_tx: Option<async_channel::Sender<()>>,
    _reconnect_driver: Option<gpui_kit::Task<()>>,
    telemetry_active: Option<tokio::sync::watch::Sender<bool>>,
    connected: bool,
    telemetry: Option<Arc<ServerTelemetry>>,
    status: Option<TerminalStatus>,
    prompt_sub: Option<Subscription>,
    search_open: bool,
    search_input: Option<Entity<InputState>>,
    search_position: Option<(usize, usize)>,
    search_case_sensitive: bool,
    search_regex: bool,
    search_error: Option<String>,
    search_dirty: bool,
    search_seq: u64,
    _search_sub: Option<Subscription>,
    composition: Composition,
    bell_flash: bool,
    bell_seq: u64,
    command_started_at: Option<std::time::Instant>,
    trigger_enabled: Arc<AtomicBool>,
    trigger_set: Arc<std::sync::Mutex<gpui_terminal::TriggerSet>>,
    trigger_tx: async_channel::Sender<(u64, String, bool, bool)>,
    _trigger_task: Option<gpui_kit::Task<()>>,
    context_menu: Option<Point<Pixels>>,
    mirror_input: bool,
    pending_paste: Option<String>,
    paste_confirm_focus: FocusHandle,
    paste_needs_focus: bool,
    copy_feedback: Option<String>,
    copy_feedback_seq: u64,
    _events: Option<Subscription>,
    _shutdown: Option<Subscription>,
}

impl TerminalSession {
    pub fn local_with_cwd(
        config: TerminalConfig,
        shell: &ShellSettings,
        preferred_cwd: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let cwd = preferred_cwd
            .filter(|path| path.is_dir())
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .filter(|path| path.parent().is_some())
            })
            .or_else(dirs::home_dir);
        let initial_title = cwd.as_deref().map(directory_title).unwrap_or_default();
        let mut cmd = shell_command(shell, config.shell_integration);
        if let Some(ref cwd) = cwd {
            cmd = cmd.cwd(cwd.clone());
        }
        Self::spawn_local_command(config, cmd, initial_title, cwd, cx)
    }

    pub fn local_with_command(
        config: TerminalConfig,
        program: &str,
        args: &[String],
        preferred_cwd: Option<PathBuf>,
        title: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let cwd = preferred_cwd
            .filter(|path| path.is_dir())
            .or_else(dirs::home_dir);
        let initial_title = title
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| program.to_owned());
        let mut cmd = custom_pty_command(program, args);
        if let Some(ref cwd) = cwd {
            cmd = cmd.cwd(cwd.clone());
        }
        Self::spawn_local_command(config, cmd, initial_title, cwd, cx)
    }

    fn spawn_local_command(
        config: TerminalConfig,
        shell: gpui_terminal::PtyCommand,
        initial_title: String,
        cwd: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let session_id = alloc_session_id();
        let cwd_string = cwd.as_deref().map(|p| p.to_string_lossy().into_owned());
        let last_output_ms = Arc::new(AtomicU64::new(0));
        let trigger_set = Arc::new(std::sync::Mutex::new(compile_config_triggers(&config)));
        let trigger_enabled = Arc::new(AtomicBool::new(
            trigger_set.lock().map_or(false, |t| !t.is_empty()),
        ));
        let (trigger_tx, trigger_rx) = async_channel::bounded::<(u64, String, bool, bool)>(16);
        let output_tracker = Arc::clone(&last_output_ms);
        let out_trigger_enabled = Arc::clone(&trigger_enabled);
        let out_trigger_set = Arc::clone(&trigger_set);
        let out_trigger_tx = trigger_tx.clone();
        let result = TerminalBuilder::new()
            .scrollback(config.scrollback.lines())
            .on_output(move |chunk| {
                output_tracker.store(now_epoch_ms(), Ordering::Relaxed);
                scan_triggers(chunk, &out_trigger_enabled, &out_trigger_set, &out_trigger_tx);
            })
            .connect(|sink| PtyTransport::spawn(&shell, sink).map(SessionTransport::Local));

        let cached_colors = config.theme.colors_for(config.opacity);
        let cached_fg = config.theme.palette_for_opacity(config.opacity).foreground;
        let terminal = match result {
            Ok(terminal) => terminal,
            Err(error) => {
                return Self {
                    session_id,
                    terminal: None,
                    focus: cx.focus_handle(),
                    config,
                    cached_colors,
                    cached_fg,
                    title: initial_title.clone(),
                    initial_title,
                    cwd: cwd_string,
                    progress: TerminalProgress::Hidden,
                    agent_activity: AgentActivity::Error,
                    unread_attention: false,
                    attention_banner: None,
                    last_output_ms,
                    telemetry_active: None,
                    ssh_host: None,
                    ssh_route: SshRoute::default(),
                    ssh_control: None,
                    ssh_clean_exit: Arc::new(AtomicBool::new(false)),
                    reconnect_attempt: 0,
                    reconnect_countdown: None,
                    reconnect_seq: 0,
                    reconnect_tx: None,
                    _reconnect_driver: None,
                    connected: false,
                    telemetry: None,
                    status: Some(TerminalStatus::StartFailed(error.to_string())),
                    prompt_sub: None,
                    search_open: false,
                    search_input: None,
                    search_position: None,
                    search_case_sensitive: false,
                    search_regex: false,
                    search_error: None,
                    search_dirty: false,
                    search_seq: 0,
                    _search_sub: None,
                    composition: Composition::default(),
                    bell_flash: false,
                    bell_seq: 0,
                    command_started_at: None,
                    trigger_enabled,
                    trigger_set,
                    trigger_tx,
                    _trigger_task: None,
                    context_menu: None,
                    mirror_input: false,
                    pending_paste: None,
                    paste_confirm_focus: cx.focus_handle(),
                    paste_needs_focus: false,
                    copy_feedback: None,
                    copy_feedback_seq: 0,
                    _events: None,
                    _shutdown: None,
                };
            }
        };

        let style = build_terminal_style(&config);
        let view = cx.new(|cx| TerminalView::new(terminal, style, cx));
        let focus = view.read(cx).focus_handle(cx);
        let events = subscribe_terminal_events(&view, cx);
        let shutdown = cx.on_app_quit(|this, cx| {
            this.shutdown(cx);
            future::ready(())
        });
        let trigger_task = Some(spawn_trigger_listener(trigger_rx, cx));

        Self {
            session_id,
            terminal: Some(view),
            focus,
            config,
            cached_colors,
            cached_fg,
            title: initial_title.clone(),
            initial_title,
            cwd: cwd_string,
            progress: TerminalProgress::Hidden,
            agent_activity: AgentActivity::Idle,
            unread_attention: false,
            attention_banner: None,
            last_output_ms,
            telemetry_active: None,
            ssh_host: None,
            ssh_route: SshRoute::default(),
            ssh_control: None,
            ssh_clean_exit: Arc::new(AtomicBool::new(false)),
            reconnect_attempt: 0,
            reconnect_countdown: None,
            reconnect_seq: 0,
            reconnect_tx: None,
            _reconnect_driver: None,
            connected: true,
            telemetry: None,
            status: None,
            prompt_sub: None,
            search_open: false,
            search_input: None,
            search_position: None,
            search_case_sensitive: false,
            search_regex: false,
            search_error: None,
            search_dirty: false,
            search_seq: 0,
            _search_sub: None,
            composition: Composition::default(),
            bell_flash: false,
            bell_seq: 0,
            command_started_at: None,
            trigger_enabled,
            trigger_set,
            trigger_tx,
            _trigger_task: trigger_task,
            context_menu: None,
            mirror_input: false,
            pending_paste: None,
            paste_confirm_focus: cx.focus_handle(),
            paste_needs_focus: false,
            copy_feedback: None,
            copy_feedback_seq: 0,
            _events: Some(events),
            _shutdown: Some(shutdown),
        }
    }

    pub fn ssh(
        config: TerminalConfig,
        host: HostProfile,
        route: SshRoute,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::ssh_with_options(config, host, route, true, window, cx)
    }

    pub fn ssh_deferred(
        config: TerminalConfig,
        host: HostProfile,
        route: SshRoute,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::ssh_with_options(config, host, route, false, window, cx)
    }

    fn ssh_with_options(
        mut config: TerminalConfig,
        host: HostProfile,
        route: SshRoute,
        connect_immediately: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if host.is_prod_host() {
            config.paste_protection = true;
        }
        let endpoint = host.endpoint();
        let initial_title = host.name.clone();
        let cached_colors = config.theme.colors_for(config.opacity);
        let cached_fg = config.theme.palette_for_opacity(config.opacity).foreground;
        let (reconnect_tx, reconnect_rx) = async_channel::bounded::<()>(4);
        let reconnect_driver = cx.spawn_in(window, async move |session, cx| {
            while reconnect_rx.recv().await.is_ok() {
                let keep_going = cx
                    .update(|window, cx| {
                        session
                            .update(cx, |this, cx| {
                                if !this.connected && this.ssh_host.is_some() {
                                    this.connect_ssh(window, cx);
                                }
                            })
                            .is_ok()
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        });
        let trigger_set = Arc::new(std::sync::Mutex::new(compile_config_triggers(&config)));
        let trigger_enabled = Arc::new(AtomicBool::new(
            trigger_set.lock().map_or(false, |t| !t.is_empty()),
        ));
        let (trigger_tx, trigger_rx) = async_channel::bounded::<(u64, String, bool, bool)>(16);
        let trigger_task = Some(spawn_trigger_listener(trigger_rx, cx));
        let mut session = Self {
            session_id: alloc_session_id(),
            terminal: None,
            focus: cx.focus_handle(),
            config,
            cached_colors,
            cached_fg,
            title: initial_title.clone(),
            initial_title,
            cwd: None,
            progress: TerminalProgress::Hidden,
            agent_activity: AgentActivity::Idle,
            unread_attention: false,
            attention_banner: None,
            last_output_ms: Arc::new(AtomicU64::new(0)),
            telemetry_active: (host.protocol == HostProtocol::Ssh)
                .then(|| tokio::sync::watch::Sender::new(false)),
            ssh_host: Some(host),
            ssh_route: route,
            ssh_control: None,
            ssh_clean_exit: Arc::new(AtomicBool::new(false)),
            reconnect_attempt: 0,
            reconnect_countdown: None,
            reconnect_seq: 0,
            reconnect_tx: Some(reconnect_tx),
            _reconnect_driver: Some(reconnect_driver),
            connected: false,
            telemetry: None,
            status: None,
            prompt_sub: None,
            search_open: false,
            search_input: None,
            search_position: None,
            search_case_sensitive: false,
            search_regex: false,
            search_error: None,
            search_dirty: false,
            search_seq: 0,
            _search_sub: None,
            composition: Composition::default(),
            bell_flash: false,
            bell_seq: 0,
            command_started_at: None,
            trigger_enabled,
            trigger_set,
            trigger_tx,
            _trigger_task: trigger_task,
            context_menu: None,
            mirror_input: false,
            pending_paste: None,
            paste_confirm_focus: cx.focus_handle(),
            paste_needs_focus: false,
            copy_feedback: None,
            copy_feedback_seq: 0,
            _events: None,
            _shutdown: None,
        };
        if connect_immediately {
            session.connect_ssh(window, cx);
        } else {
            session.status = Some(TerminalStatus::DeferredConnect(endpoint));
        }
        session
    }

    pub fn is_production_host(&self) -> bool {
        self.ssh_host.as_ref().is_some_and(HostProfile::is_prod_host)
    }

    pub fn exec_ssh_command(
        &self,
        command: String,
    ) -> Option<tokio::sync::oneshot::Receiver<Result<String, String>>> {
        self.ssh_control
            .as_ref()
            .filter(|_| self.connected)
            .map(|ctrl| ctrl.exec_command(command))
    }

    pub fn read_scrollback_tail(&self, lines: usize, cx: &App) -> String {
        let Some(view) = &self.terminal else {
            return String::new();
        };
        view.read(cx).terminal().export_tail_text(lines)
    }

    pub fn read_last_command_output(&self, cx: &App) -> Option<String> {
        self.terminal
            .as_ref()
            .and_then(|view| view.read(cx).terminal().with_grid(|g| g.last_command_output()))
    }

    fn connect_ssh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = self.ssh_host.clone() else {
            return;
        };
        self.shutdown(cx);
        self.search_position = None;
        self.prompt_sub = None;
        self.connected = false;
        let endpoint = host.endpoint();
        self.status = Some(TerminalStatus::Connecting(endpoint.clone()));

        let (ui_tx, ui_rx) = async_channel::bounded::<SshUiEvent>(64);
        let protocol = host.protocol;
        let route = self.ssh_route.clone();
        let (control, mut control_rx_opt) = if let Some(active) = &self.telemetry_active {
            let (ctrl, rx) = SshControl::channel();
            (Some(ctrl), Some((rx, active.subscribe())))
        } else {
            (None, None)
        };
        let clean_exit = Arc::new(AtomicBool::new(false));
        self.ssh_clean_exit = Arc::clone(&clean_exit);
        let output_tracker = Arc::clone(&self.last_output_ms);
        let out_trigger_enabled = Arc::clone(&self.trigger_enabled);
        let out_trigger_set = Arc::clone(&self.trigger_set);
        let out_trigger_tx = self.trigger_tx.clone();
        let result = TerminalBuilder::new()
            .scrollback(self.config.scrollback.lines())
            .on_output(move |chunk| {
                output_tracker.store(now_epoch_ms(), Ordering::Relaxed);
                scan_triggers(chunk, &out_trigger_enabled, &out_trigger_set, &out_trigger_tx);
            })
            .connect(|sink| match protocol {
                HostProtocol::Ssh => {
                    let (rx, active) = control_rx_opt.take().expect("ssh control rx");
                    SshTransport::spawn(host, route, sink, ui_tx, rx, active, clean_exit)
                        .map(SessionTransport::Ssh)
                }
                HostProtocol::Telnet => {
                    TelnetTransport::spawn(host.address, host.port, sink)
                        .map(SessionTransport::Telnet)
                }
                HostProtocol::Serial => {
                    SerialTransport::spawn(&host.address, host.baud_rate, sink)
                        .map(SessionTransport::Serial)
                }
                HostProtocol::Mosh => spawn_mosh_pty(&host, sink).map(SessionTransport::Local),
            });

        match result {
            Ok(terminal) => {
                self.ssh_control = control;
                let style = build_terminal_style(&self.config);
                let mirror = self.mirror_input;
                let view = cx.new(|cx| {
                    let mut view = TerminalView::new(terminal, style, cx);
                    view.set_mirror_input(mirror);
                    view
                });
                let focus = view.read(cx).focus_handle(cx);
                let events = subscribe_terminal_events(&view, cx);
                let shutdown = cx.on_app_quit(|this, cx| {
                    this.shutdown(cx);
                    future::ready(())
                });
                self.terminal = Some(view);
                self.focus = focus.clone();
                self._events = Some(events);
                self._shutdown = Some(shutdown);
                if protocol != HostProtocol::Ssh {
                    self.connected = true;
                    self.status = None;
                }
                focus.focus(window, cx);
            }
            Err(error) => {
                let msg = error.to_string();
                self.status = Some(TerminalStatus::StartFailed(msg.clone()));
                crate::notify::error(msg, window, cx);
                self.maybe_schedule_auto_reconnect(None, cx);
                cx.emit(TerminalSessionEvent::StateChanged);
                cx.notify();
                return;
            }
        }

        if protocol != HostProtocol::Ssh {
            cx.emit(TerminalSessionEvent::StateChanged);
            cx.notify();
            return;
        }

        cx.spawn_in(window, async move |session, cx| {
            while let Ok(event) = ui_rx.recv().await {
                let keep_going = cx.update(|window, cx| {
                    session
                        .update(cx, |this, cx| {
                            this.handle_ssh_event(event, window, cx);
                        })
                        .is_ok()
                });
                if !keep_going.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
        cx.emit(TerminalSessionEvent::StateChanged);
        cx.notify();
    }

    fn handle_ssh_event(
        &mut self,
        event: SshUiEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SshUiEvent::Connecting(target) => {
                if !self.connected {
                    self.status = Some(TerminalStatus::Connecting(target));
                    cx.emit(TerminalSessionEvent::StateChanged);
                }
            }
            SshUiEvent::Connected => {
                self.connected = true;
                self.status = None;
                self.prompt_sub = None;
                self.reconnect_attempt = 0;
                self.reconnect_countdown = None;
                self.reconnect_seq = self.reconnect_seq.wrapping_add(1);
                self.focus.focus(window, cx);
                cx.emit(TerminalSessionEvent::SshConnected);
                cx.emit(TerminalSessionEvent::StateChanged);
            }
            SshUiEvent::Telemetry(tele) => {
                self.telemetry = Some(Arc::new(tele));
                cx.emit(TerminalSessionEvent::StateChanged);
            }
            SshUiEvent::Prompt(prompt) => {
                self.prompt_sub =
                    crate::notify::push_ssh_prompt(prompt, self.config.language, window, cx);
            }
            SshUiEvent::Error(error) => {
                self.connected = false;
                self.prompt_sub = None;
                let status = TerminalStatus::SshError(error);
                let msg = status.message(self.config.language, true);
                self.status = Some(status);
                cx.emit(TerminalSessionEvent::StateChanged);
                let session = cx.entity().downgrade();
                let title = self
                    .config
                    .language
                    .text("SSH Connection Failed", "SSH 连接失败");
                let reconnect_label = self.config.language.text("Reconnect", "重新连接");
                crate::notify::error_action(
                    title,
                    msg,
                    reconnect_label,
                    Some(Icon::Refresh),
                    move |window, cx| {
                        let _ = session.update(cx, |this, cx| this.reconnect(window, cx));
                    },
                    window,
                    cx,
                );
            }
        }
        cx.notify();
    }

    pub fn reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ssh_host.is_some() {
            self.reconnect_attempt = 0;
            self.reconnect_countdown = None;
            self.reconnect_seq = self.reconnect_seq.wrapping_add(1);
            self.connect_ssh(window, cx);
        }
    }

    pub fn cancel_auto_reconnect(&mut self, cx: &mut Context<Self>) {
        if self.reconnect_countdown.take().is_some() {
            self.reconnect_seq = self.reconnect_seq.wrapping_add(1);
            cx.notify();
        }
    }

    fn maybe_schedule_auto_reconnect(&mut self, code: Option<i32>, cx: &mut Context<Self>) {
        if self.connected || self.reconnect_countdown.is_some() || self.reconnect_tx.is_none() {
            return;
        }
        let protocol = self.ssh_host.as_ref().map(|h| h.protocol);
        let clean = self.ssh_clean_exit.load(Ordering::Acquire);
        if !should_auto_reconnect(
            protocol,
            self.config.auto_reconnect,
            self.has_error(),
            clean,
            code,
            self.reconnect_attempt,
        ) {
            return;
        }
        let wait = reconnect_backoff_secs(self.reconnect_attempt);
        self.reconnect_seq = self.reconnect_seq.wrapping_add(1);
        let seq = self.reconnect_seq;
        self.reconnect_countdown = Some(wait);
        cx.notify();
        cx.spawn(async move |session, cx| {
            let mut remaining = wait;
            while remaining > 0 {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                remaining -= 1;
                let keep_waiting = session
                    .update(cx, |this, cx| {
                        if this.reconnect_seq != seq || this.connected {
                            return false;
                        }
                        if remaining > 0 {
                            this.reconnect_countdown = Some(remaining);
                            cx.notify();
                            true
                        } else {
                            this.reconnect_countdown = None;
                            this.reconnect_attempt = this.reconnect_attempt.saturating_add(1);
                            if let Some(tx) = &this.reconnect_tx {
                                let _ = tx.try_send(());
                            }
                            cx.notify();
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_waiting {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn cwd(&self) -> Option<&str> {
        self.cwd.as_deref()
    }

    pub fn progress(&self) -> TerminalProgress {
        self.progress
    }

    pub fn agent_activity(&self) -> AgentActivity {
        if self.agent_activity == AgentActivity::Idle {
            let last = self.last_output_ms.load(Ordering::Relaxed);
            if last > 0 && now_epoch_ms().saturating_sub(last) < 1200 {
                return AgentActivity::Running;
            }
        }
        self.agent_activity
    }

    pub fn unread_attention(&self) -> bool {
        self.unread_attention
    }

    pub fn attention_message(&self) -> Option<&str> {
        self.attention_banner.as_ref().map(|(_, body)| body.as_str())
    }

    pub fn clear_attention(&mut self, cx: &mut Context<Self>) {
        if self.unread_attention || self.attention_banner.is_some() {
            self.unread_attention = false;
            self.attention_banner = None;
            if self.agent_activity == AgentActivity::NeedsAttention {
                self.agent_activity = AgentActivity::Idle;
            }
            cx.emit(TerminalSessionEvent::StateChanged);
            cx.notify();
        }
    }

    pub fn apply_agent_notification(
        &mut self,
        title: Option<String>,
        body: String,
        mark_unread: bool,
        cx: &mut Context<Self>,
    ) {
        let resolved_title = title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| self.title.clone());
        self.agent_activity = AgentActivity::NeedsAttention;
        self.attention_banner = Some((resolved_title.clone(), body.clone()));
        if mark_unread {
            self.unread_attention = true;
        }
        cx.emit(TerminalSessionEvent::StateChanged);
        cx.notify();
    }

    pub fn apply_agent_status(
        &mut self,
        state: &str,
        message: Option<String>,
        progress: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        match state.to_ascii_lowercase().as_str() {
            "running" | "busy" | "working" => {
                self.agent_activity = AgentActivity::Running;
                self.unread_attention = false;
                if let Some(pct) = progress {
                    self.progress = TerminalProgress::Normal(pct.min(100));
                } else if self.progress == TerminalProgress::Hidden {
                    self.progress = TerminalProgress::Indeterminate;
                }
            }
            "waiting" | "attention" | "approval" | "needs_attention" => {
                self.agent_activity = AgentActivity::NeedsAttention;
                self.unread_attention = true;
                if let Some(msg) = message {
                    self.attention_banner = Some((self.title.clone(), msg));
                }
                if let Some(pct) = progress {
                    self.progress = TerminalProgress::Paused(Some(pct.min(100)));
                }
            }
            "error" | "failed" => {
                self.agent_activity = AgentActivity::Error;
                self.unread_attention = true;
                if let Some(msg) = message {
                    self.attention_banner = Some((self.title.clone(), msg));
                }
                self.progress = TerminalProgress::Error(progress.map(|p| p.min(100)));
            }
            _ => {
                self.agent_activity = AgentActivity::Idle;
                self.progress = TerminalProgress::Hidden;
                if let Some(msg) = message {
                    self.attention_banner = Some((self.title.clone(), msg));
                }
            }
        }
        cx.emit(TerminalSessionEvent::StateChanged);
        cx.notify();
    }

    pub fn snapshot(&self) -> AgentSessionSnapshot {
        let progress = match self.progress {
            TerminalProgress::Normal(p) => Some(p),
            TerminalProgress::Error(p) | TerminalProgress::Paused(p) => p,
            TerminalProgress::Hidden | TerminalProgress::Indeterminate => None,
        };
        AgentSessionSnapshot {
            session_id: self.session_id.clone(),
            title: self.title.clone(),
            is_ssh: self.is_ssh(),
            host: self.ssh_host.as_ref().map(|h| h.name.clone()),
            cwd: self.cwd.clone(),
            state: self.agent_activity().as_str().to_owned(),
            progress,
            attention_message: self.attention_message().map(str::to_owned),
            unread: self.unread_attention,
        }
    }

    pub fn is_ssh(&self) -> bool {
        self.ssh_host.is_some()
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub(crate) fn connected_ssh_control(&self) -> Option<SshControl> {
        self.ssh_control.clone().filter(|_| self.connected)
    }

    pub fn has_error(&self) -> bool {
        matches!(
            self.status,
            Some(
                TerminalStatus::StartFailed(_)
                    | TerminalStatus::IoError(_)
                    | TerminalStatus::SshError(_)
            )
        )
    }

    pub fn telemetry(&self) -> Option<Arc<ServerTelemetry>> {
        self.telemetry.clone()
    }

    pub fn set_telemetry_active(&self, active: bool) {
        if let Some(visibility) = &self.telemetry_active {
            visibility.send_replace(active);
        }
    }

    pub fn fetch_docker_logs(
        &self,
        container: String,
        tail: usize,
        timestamps: bool,
    ) -> Option<tokio::sync::oneshot::Receiver<Result<String, String>>> {
        self.ssh_control
            .as_ref()
            .map(|ctrl| ctrl.fetch_docker_logs(container, tail, timestamps))
    }

    pub fn stream_docker_logs(
        &self,
        container: String,
        tail: usize,
        timestamps: bool,
    ) -> Option<tokio::sync::mpsc::UnboundedReceiver<Result<String, String>>> {
        self.ssh_control
            .as_ref()
            .map(|ctrl| ctrl.stream_docker_logs(container, tail, timestamps))
    }

    pub fn exec_remote_command(
        &self,
        command: String,
    ) -> Option<tokio::sync::oneshot::Receiver<Result<String, String>>> {
        self.ssh_control
            .as_ref()
            .map(|ctrl| ctrl.exec_command(command))
    }

    pub fn upload_remote_bytes(
        &self,
        remote_path: String,
        data: Vec<u8>,
    ) -> Option<tokio::sync::oneshot::Receiver<Result<String, String>>> {
        self.ssh_control
            .as_ref()
            .map(|ctrl| ctrl.upload_bytes(remote_path, data))
    }

    pub fn host_profile(&self) -> Option<&HostProfile> {
        self.ssh_host.as_ref()
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn send_bytes(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if let Some(view) = &self.terminal {
            view.read(cx).send_input(bytes.to_vec());
        }
    }

    /// Navigates to the previous or next OSC 133 prompt mark in scrollback.
    pub fn jump_to_prompt(&mut self, previous: bool, cx: &mut Context<Self>) -> bool {
        let Some(view) = &self.terminal else {
            return false;
        };
        view.update(cx, |view, cx| {
            let moved = view.terminal().jump_to_prompt(previous);
            if moved {
                cx.notify();
            }
            moved
        })
    }

    /// Clears terminal scrollback and non-alt-screen buffer cleanly.
    pub fn clear_buffer(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.terminal {
            view.update(cx, |view, cx| {
                view.terminal().clear_buffer();
                cx.notify();
            });
        }
        self.search_position = None;
        cx.notify();
    }

    pub fn set_mirror_input(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.mirror_input = enabled;
        if let Some(view) = &self.terminal {
            view.update(cx, |view, _| view.set_mirror_input(enabled));
        }
    }


    pub fn set_config(&mut self, config: TerminalConfig, cx: &mut Context<Self>) {
        let scrollback_changed = self.config.scrollback != config.scrollback;
        if self.config.theme != config.theme || self.config.opacity != config.opacity {
            self.cached_colors = config.theme.colors_for(config.opacity);
            self.cached_fg = config.theme.palette_for_opacity(config.opacity).foreground;
        }
        self.config = config;
        let compiled = compile_config_triggers(&self.config);
        let has_triggers = !compiled.is_empty();
        if let Ok(mut guard) = self.trigger_set.lock() {
            *guard = compiled;
        }
        self.trigger_enabled.store(has_triggers, Ordering::Relaxed);
        self.ssh_route.keep_alive_secs = self.config.keep_alive_secs;
        self.ssh_route.connect_timeout_secs = self.config.connect_timeout_secs;
        self.ssh_route.host_key_policy = self.config.host_key_policy;
        if let Some(view) = &self.terminal {
            if scrollback_changed {
                view.read(cx)
                    .terminal()
                    .set_scrollback(self.config.scrollback.lines());
            }
            let style = build_terminal_style(&self.config);
            view.update(cx, |view, cx| view.set_style(style, cx));
        }
        cx.notify();
    }

    fn trigger_visual_bell(&mut self, cx: &mut Context<Self>) {
        self.bell_flash = true;
        self.bell_seq = self.bell_seq.wrapping_add(1);
        let seq = self.bell_seq;
        cx.spawn(async move |session, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(140))
                .await;
            let _ = session.update(cx, |this, cx| {
                if this.bell_seq == seq {
                    this.bell_flash = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn show_copy_feedback(&mut self, char_count: usize, cx: &mut Context<Self>) {
        let label = match self.config.language {
            Language::ChineseSimplified => format!("已复制 {char_count} 字符"),
            Language::English => format!("Copied {char_count} chars"),
        };
        self.copy_feedback = Some(label);
        self.copy_feedback_seq = self.copy_feedback_seq.wrapping_add(1);
        let seq = self.copy_feedback_seq;
        cx.spawn(async move |session, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1200))
                .await;
            let _ = session.update(cx, |this, cx| {
                if this.copy_feedback_seq == seq {
                    this.copy_feedback = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }


    fn should_close_on_exit(&self, code: Option<i32>) -> bool {
        should_close_protocol_on_exit(
            self.ssh_host.as_ref().map(|h| h.protocol),
            self.has_error(),
            self.ssh_clean_exit.load(Ordering::Acquire),
            code,
        )
    }

    pub fn shutdown(&mut self, cx: &App) {
        self.reconnect_seq = self.reconnect_seq.wrapping_add(1);
        self.reconnect_countdown = None;
        self.ssh_control = None;
        self._events = None;
        if let Some(view) = self.terminal.take()
            && view.read(cx).terminal().exit_report().is_none()
            && let Err(error) = view.read(cx).terminal().terminate()
        {
            eprintln!("Could not close the session. {error}");
        }
    }
}

fn subscribe_terminal_events(
    view: &Entity<TerminalView<SessionTransport>>,
    cx: &mut Context<TerminalSession>,
) -> Subscription {
    cx.subscribe(view, |this, view, event, cx| {
        match event {
            TerminalEvent::Exited(report) => {
                this.connected = false;
                this.ssh_control = None;
                this.progress = TerminalProgress::Hidden;
                this.agent_activity = if report.code.unwrap_or(0) == 0 {
                    AgentActivity::Idle
                } else {
                    AgentActivity::Error
                };
                this.composition = Composition::default();
                if this.status.is_none() || matches!(this.status, Some(TerminalStatus::Connecting(_)))
                {
                    this.status = Some(TerminalStatus::Exited(report.code));
                }
                cx.emit(TerminalSessionEvent::StateChanged);
                if this.should_close_on_exit(report.code) {
                    cx.emit(TerminalSessionEvent::Exited);
                } else {
                    this.maybe_schedule_auto_reconnect(report.code, cx);
                }
            }
            TerminalEvent::TransportFailed(error)
                if view.read(cx).terminal().exit_report().is_none() =>
            {
                this.connected = false;
                this.agent_activity = AgentActivity::Error;
                this.status = Some(TerminalStatus::IoError(error.to_string()));
                cx.emit(TerminalSessionEvent::StateChanged);
            }
            TerminalEvent::Title(title) => {
                let title: String = title
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(256)
                    .collect();
                let next_title = if title.trim().is_empty() {
                    this.initial_title.clone()
                } else {
                    title
                };
                if this.title == next_title {
                    return;
                }
                this.title = next_title;
                cx.emit(TerminalSessionEvent::StateChanged);
            }
            TerminalEvent::ResetTitle => {
                if this.title == this.initial_title {
                    return;
                }
                this.title.clone_from(&this.initial_title);
                cx.emit(TerminalSessionEvent::StateChanged);
            }
            TerminalEvent::ClipboardStore(text) => {
                if this.config.osc52_clipboard
                    && !text.is_empty()
                    && text.len() <= this.config.osc52_max_bytes
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }
                return;
            }
            TerminalEvent::CwdChanged(cwd) => {
                if this.cwd.as_deref() == Some(cwd.as_str()) {
                    return;
                }
                this.cwd = Some(cwd.clone());
                if !this.is_ssh() && this.title == this.initial_title {
                    this.title = directory_title(Path::new(cwd));
                    this.initial_title = this.title.clone();
                }
                cx.emit(TerminalSessionEvent::CwdChanged);
            }
            TerminalEvent::Progress(progress) => {
                let next_activity = match progress {
                    TerminalProgress::Normal(_) | TerminalProgress::Indeterminate => {
                        AgentActivity::Running
                    }
                    TerminalProgress::Error(_) => AgentActivity::Error,
                    TerminalProgress::Paused(_) => AgentActivity::NeedsAttention,
                    TerminalProgress::Hidden => {
                        if this.agent_activity == AgentActivity::Running {
                            AgentActivity::Idle
                        } else {
                            this.agent_activity
                        }
                    }
                };
                if this.progress == *progress && this.agent_activity == next_activity {
                    return;
                }
                this.progress = *progress;
                this.agent_activity = next_activity;
                cx.emit(TerminalSessionEvent::StateChanged);
            }
            TerminalEvent::Notification { title, body } => {
                cx.emit(TerminalSessionEvent::Notification {
                    title: title.clone(),
                    body: body.clone(),
                });
            }
            TerminalEvent::ShellMark(mark) => match mark {
                ShellMark::CommandStart => {
                    this.command_started_at = Some(std::time::Instant::now());
                    if this.agent_activity == AgentActivity::Running {
                        return;
                    }
                    this.agent_activity = AgentActivity::Running;
                    cx.emit(TerminalSessionEvent::StateChanged);
                }
                ShellMark::CommandFinished(code) => {
                    let threshold = this.config.command_notify_secs;
                    if threshold > 0
                        && let Some(started) = this.command_started_at.take()
                        && started.elapsed().as_secs() >= u64::from(threshold)
                    {
                        let elapsed = started.elapsed().as_secs();
                        let exit_code = code.unwrap_or(0);
                        let body = match this.config.language {
                            Language::ChineseSimplified => {
                                if exit_code == 0 {
                                    format!("命令已完成（耗时 {elapsed}s）")
                                } else {
                                    format!("命令失败（退出码 {exit_code}，耗时 {elapsed}s）")
                                }
                            }
                            Language::English => {
                                if exit_code == 0 {
                                    format!("Command finished in {elapsed}s")
                                } else {
                                    format!("Command failed (exit {exit_code}) in {elapsed}s")
                                }
                            }
                        };
                        cx.emit(TerminalSessionEvent::Notification {
                            title: Some(this.title.clone()),
                            body,
                        });
                    } else {
                        this.command_started_at = None;
                    }
                    let next_activity = if code.is_some_and(|c| c != 0) {
                        AgentActivity::Error
                    } else if this.agent_activity == AgentActivity::Running {
                        AgentActivity::Idle
                    } else {
                        this.agent_activity
                    };
                    if this.agent_activity == next_activity {
                        return;
                    }
                    this.agent_activity = next_activity;
                    cx.emit(TerminalSessionEvent::StateChanged);
                }
                ShellMark::PromptStart | ShellMark::PromptEnd => {
                    if this.agent_activity == AgentActivity::Running {
                        this.agent_activity = AgentActivity::Idle;
                        cx.emit(TerminalSessionEvent::StateChanged);
                    } else {
                        return;
                    }
                }
            },
            TerminalEvent::OpenUrl(uri) => {
                if let Some(path) = uri.strip_prefix("file://") {
                    let clean = path.find('/').map(|i| &path[i..]).unwrap_or(path);
                    cx.emit(TerminalSessionEvent::OpenPath(clean.to_owned()));
                } else {
                    crate::platform::open_external_url(uri);
                }
                return;
            }
            TerminalEvent::OpenFilePath { path, line, column } => {
                if !this.is_ssh() {
                    let raw = path.clone();
                    let line = *line;
                    let column = *column;
                    let cwd = this.cwd.clone();
                    cx.background_executor()
                        .spawn(async move {
                            let expanded = if let Some(rest) = raw.strip_prefix("~/")
                                && let Some(home) = dirs::home_dir()
                            {
                                home.join(rest)
                            } else {
                                PathBuf::from(&raw)
                            };
                            let resolved = if expanded.is_absolute() {
                                expanded
                            } else if let Some(base) = cwd {
                                Path::new(&base).join(expanded)
                            } else {
                                expanded
                            };
                            if resolved.exists() {
                                let _ = crate::platform::open_file_at_location(
                                    &resolved, line, column,
                                );
                            }
                        })
                        .detach();
                }
                return;
            }
            TerminalEvent::ImagePasteRequested => {
                this.handle_image_paste(cx);
                return;
            }
            TerminalEvent::PasteConfirmationRequested(text) => {
                this.pending_paste = Some(text.clone());
                this.paste_needs_focus = true;
            }
            TerminalEvent::UserInput(bytes) => {
                cx.emit(TerminalSessionEvent::UserInput(bytes.clone()));
                return;
            }
            TerminalEvent::FilesDropped(paths) => {
                this.handle_dropped_files(paths.clone(), cx);
                return;
            }
            TerminalEvent::SelectionCopied(char_count) => {
                this.show_copy_feedback(*char_count, cx);
                return;
            }
            TerminalEvent::ContextMenuRequested(pos) => {
                this.open_context_menu(*pos, cx);
                return;
            }
            TerminalEvent::Bell => match this.config.bell {
                BellMode::Off => return,
                BellMode::Visual => this.trigger_visual_bell(cx),
                BellMode::Sound => {
                    crate::platform::system_beep();
                    return;
                }
            },
            _ => return,
        }
        cx.notify();
    })
}


impl Render for TerminalSession {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.paste_needs_focus {
            self.paste_needs_focus = false;
            if self.pending_paste.is_some() {
                window.focus(&self.paste_confirm_focus, cx);
            }
        }
        let colors = self.cached_colors;
        let fg = self.cached_fg;
        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_color(rgb(fg))
            .px(px(12.))
            .pt(px(8.))
            .pb(px(10.))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let connecting = matches!(this.status, Some(TerminalStatus::Connecting(_)));
                match event.keystroke.key.as_str() {
                    "escape" if this.reconnect_countdown.is_some() => {
                        this.cancel_auto_reconnect(cx);
                        cx.stop_propagation();
                    }
                    "enter"
                        if this.is_ssh()
                            && !this.connected
                            && !connecting
                            && this.pending_paste.is_none()
                            && !this.search_open =>
                    {
                        this.reconnect(window, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }));

        if let Some(view) = &self.terminal {
            let mut container = div()
                .relative()
                .flex_1()
                .w_full()
                .min_h_0()
                .overflow_hidden()
                .child(view.clone())
                .child(self.ime_overlay(cx));
            if self.bell_flash {
                container = container.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(6.))
                        .bg(rgb(colors.accent).alpha(0.16))
                        .border_1()
                        .border_color(rgb(colors.accent).alpha(0.55)),
                );
            }
            if let Some((title, body)) = self.attention_banner.as_ref().filter(|_| self.unread_attention) {
                let title = title.clone();
                let body = body.clone();
                container = container.child(
                    div()
                        .id("agent-attention-banner")
                        .absolute()
                        .top(px(6.))
                        .left(px(8.))
                        .right(px(8.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .bg(colors.popover_bg())
                        .border_1()
                        .border_color(rgb(colors.warning()).alpha(0.85))
                        .shadow_md()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(
                                    div()
                                        .size(px(7.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(rgb(colors.warning())),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(rgb(colors.foreground))
                                        .flex_shrink_0()
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(11.5))
                                        .text_color(rgb(colors.secondary))
                                        .child(body),
                                ),
                        )
                        .child(
                            Button::new("dismiss-agent-banner")
                                .ghost()
                                .xsmall()
                                .icon(Icon::Close)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_attention(cx);
                                })),
                        ),
                );
            }
            if let Some(search_bar) = self.render_search_bar(colors, cx) {
                container = container.child(search_bar);
            }
            if let Some(feedback) = &self.copy_feedback {
                container = container.child(
                    div()
                        .absolute()
                        .bottom(px(10.))
                        .right(px(12.))
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(999.))
                        .bg(colors.popover_bg())
                        .border_1()
                        .border_color(colors.hairline_strong())
                        .shadow_md()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(11.5))
                        .text_color(rgb(colors.foreground))
                        .child(Icon::Check.render(px(12.5), colors.success))
                        .child(feedback.clone()),
                );
            }
            if let Some(pos) = self.context_menu {
                container = container.child(self.render_context_menu(pos, colors, cx));
            }
            if let Some(pending) = &self.pending_paste {
                container = container.child(self.render_paste_confirm_modal(pending, colors, cx));
            }
            if let Some(banner) = self.render_reconnect_banner(colors, cx) {
                container = container.child(banner);
            }
            root = root.child(container);
        } else {
            root = root.track_focus(&self.focus);
            if let Some(banner) = self.render_reconnect_banner(colors, cx) {
                root = root.child(banner);
            }
        }

        // Notification Ring (cmux-inspired glowing attention border)
        if self.unread_attention {
            let ring_color = if self.agent_activity == AgentActivity::Error {
                colors.danger
            } else {
                colors.warning()
            };
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(4.))
                    .border_2()
                    .border_color(rgb(ring_color).alpha(0.9)),
            );
        }

        // Production host visual guardrail: top danger strip + compact PROD pill
        if self.is_production_host() {
            root = root
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.5))
                        .bg(rgb(colors.danger)),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .right(px(10.))
                        .px(px(6.))
                        .py(px(1.5))
                        .rounded(px(5.))
                        .bg(rgb(colors.danger).alpha(0.18))
                        .border_1()
                        .border_color(rgb(colors.danger).alpha(0.55))
                        .text_size(px(9.5))
                        .font_weight(gpui_kit::FontWeight::BOLD)
                        .text_color(rgb(colors.danger))
                        .child("PROD"),
                );
        }

        // Ultra-thin top progress strip driven by OSC 9;4
        if self.progress.is_active() {
            let (bar_color, pct) = match self.progress {
                TerminalProgress::Normal(p) => (colors.accent, (p as f32).clamp(4.0, 100.0)),
                TerminalProgress::Error(p) => (colors.danger, p.unwrap_or(100) as f32),
                TerminalProgress::Indeterminate => (colors.accent, 35.0),
                TerminalProgress::Paused(p) => (colors.warning(), p.unwrap_or(60) as f32),
                TerminalProgress::Hidden => (colors.accent, 0.0),
            };
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(2.5))
                    .bg(rgb(bar_color).alpha(0.18))
                    .child(
                        div()
                            .h_full()
                            .w(gpui_kit::relative(pct / 100.0))
                            .bg(rgb(bar_color)),
                    ),
            );
        }

        root
    }
}

fn compile_config_triggers(config: &TerminalConfig) -> gpui_terminal::TriggerSet {
    gpui_terminal::TriggerSet::compile(
        config
            .triggers
            .iter()
            .filter(|r| r.enabled)
            .map(|r| (r.id, r.pattern.clone(), r.notify, r.bell, r.color)),
    )
}

fn scan_triggers(
    chunk: &[u8],
    enabled: &AtomicBool,
    set: &std::sync::Mutex<gpui_terminal::TriggerSet>,
    tx: &async_channel::Sender<(u64, String, bool, bool)>,
) {
    if !enabled.load(Ordering::Relaxed) || chunk.is_empty() {
        return;
    }
    let text = String::from_utf8_lossy(chunk);
    let Ok(guard) = set.try_lock() else {
        return;
    };
    for rule in guard.matching_rules(&text) {
        if rule.notify || rule.bell {
            let _ = tx.try_send((rule.id, rule.pattern.clone(), rule.notify, rule.bell));
        }
    }
}

fn spawn_trigger_listener(
    rx: async_channel::Receiver<(u64, String, bool, bool)>,
    cx: &mut Context<TerminalSession>,
) -> gpui_kit::Task<()> {
    cx.spawn(async move |session, cx| {
        let mut last_fired: std::collections::HashMap<u64, std::time::Instant> =
            std::collections::HashMap::new();
        while let Ok((id, pattern, notify, bell)) = rx.recv().await {
            let now = std::time::Instant::now();
            if last_fired
                .get(&id)
                .is_some_and(|prev| now.duration_since(*prev) < Duration::from_secs(3))
            {
                continue;
            }
            last_fired.insert(id, now);
            if session
                .update(cx, |this, cx| {
                    if bell {
                        match this.config.bell {
                            BellMode::Off => {}
                            BellMode::Visual => this.trigger_visual_bell(cx),
                            BellMode::Sound => crate::platform::system_beep(),
                        }
                    }
                    if notify {
                        let body = match this.config.language {
                            Language::ChineseSimplified => format!("触发器命中：{pattern}"),
                            Language::English => format!("Trigger matched: {pattern}"),
                        };
                        cx.emit(TerminalSessionEvent::Notification {
                            title: Some(this.title.clone()),
                            body,
                        });
                    }
                })
                .is_err()
            {
                break;
            }
        }
    })
}

#[cfg(all(test, unix))]
mod tests;
