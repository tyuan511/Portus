use std::{
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use gpui_kit::{EventEmitter, px};
use gpui_terminal::{
    GridSize, PtyCommand, PtyTransport, TerminalStyle, Transport,
};

use crate::protocols::{SerialTransport, TelnetTransport};
use crate::settings::{
    BellMode, CursorStyle, HostKeyPolicy, HostProtocol, Language, LineHeightPreset,
    ScrollbackLimit, Settings,
    ShellSettings, TriggerRule,
};
use crate::ssh::SshTransport;
use crate::theme::Theme;

use super::TerminalSession;

static NEXT_SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) fn alloc_session_id() -> String {
    let seq = NEXT_SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("sess-{}-{seq}", std::process::id())
}

pub(super) fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentActivity {
    #[default]
    Idle,
    Running,
    NeedsAttention,
    Error,
}

impl AgentActivity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::NeedsAttention => "waiting",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug)]
pub enum TerminalSessionEvent {
    Notification {
        title: Option<String>,
        body: String,
    },
    CwdChanged,
    SshConnected,
    StateChanged,
    Exited,
    OpenPath(String),
    UserInput(Vec<u8>),
    ToastInfo(String),
    ToastError(String),
}

impl EventEmitter<TerminalSessionEvent> for TerminalSession {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalConfig {
    pub theme: Theme,
    pub opacity: u8,
    pub font_family: String,
    pub font_fallback: String,
    pub font_size: u8,
    pub font_ligatures: bool,
    pub line_height: LineHeightPreset,
    pub cursor_style: CursorStyle,
    pub cursor_blink: bool,
    pub copy_on_select: bool,
    pub option_as_meta: bool,
    pub paste_protection: bool,
    pub shell_integration: bool,
    pub command_notify_secs: u16,
    pub osc52_clipboard: bool,
    pub osc52_max_bytes: usize,
    pub triggers: Vec<TriggerRule>,
    pub bell: BellMode,
    pub scrollback: ScrollbackLimit,
    pub keep_alive_secs: u16,
    pub connect_timeout_secs: u16,
    pub host_key_policy: HostKeyPolicy,
    pub auto_reconnect: bool,
    pub language: Language,
}

impl TerminalConfig {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            theme: settings.theme,
            opacity: settings.opacity,
            font_family: settings.font_family.clone(),
            font_fallback: settings.font_fallback.clone(),
            font_size: settings.font_size,
            font_ligatures: settings.font_ligatures,
            line_height: settings.line_height,
            cursor_style: settings.cursor_style,
            cursor_blink: settings.cursor_blink,
            copy_on_select: settings.copy_on_select,
            option_as_meta: settings.option_as_meta,
            paste_protection: settings.paste_protection,
            shell_integration: settings.shell_integration,
            command_notify_secs: settings.command_notify_secs,
            osc52_clipboard: settings.osc52_clipboard,
            osc52_max_bytes: settings.osc52_max_bytes,
            triggers: settings.triggers.clone(),
            bell: settings.bell,
            scrollback: settings.scrollback,
            keep_alive_secs: settings.keep_alive_secs,
            connect_timeout_secs: settings.connect_timeout_secs,
            host_key_policy: settings.host_key_policy,
            auto_reconnect: settings.auto_reconnect,
            language: settings.language,
        }
    }
}

pub enum SessionTransport {
    Local(PtyTransport),
    Ssh(SshTransport),
    Telnet(TelnetTransport),
    Serial(SerialTransport),
}

impl Transport for SessionTransport {
    fn write(&mut self, bytes: &[u8]) -> gpui_terminal::Result<()> {
        match self {
            Self::Local(inner) => inner.write(bytes),
            Self::Ssh(inner) => inner.write(bytes),
            Self::Telnet(inner) => inner.write(bytes),
            Self::Serial(inner) => inner.write(bytes),
        }
    }

    fn resize(&mut self, size: GridSize) -> gpui_terminal::Result<()> {
        match self {
            Self::Local(inner) => inner.resize(size),
            Self::Ssh(inner) => inner.resize(size),
            Self::Telnet(inner) => inner.resize(size),
            Self::Serial(inner) => inner.resize(size),
        }
    }

    fn terminate(&mut self) -> gpui_terminal::Result<()> {
        match self {
            Self::Local(inner) => inner.terminate(),
            Self::Ssh(inner) => inner.terminate(),
            Self::Telnet(inner) => inner.terminate(),
            Self::Serial(inner) => inner.terminate(),
        }
    }

    fn process_id(&self) -> Option<u32> {
        match self {
            Self::Local(inner) => inner.process_id(),
            Self::Ssh(inner) => inner.process_id(),
            Self::Telnet(inner) => inner.process_id(),
            Self::Serial(inner) => inner.process_id(),
        }
    }
}

pub enum TerminalStatus {
    Connecting(String),
    DeferredConnect(String),
    StartFailed(String),
    Exited(Option<i32>),
    IoError(String),
    SshError(String),
}

impl TerminalStatus {
    pub(super) fn message(&self, language: Language, is_ssh: bool) -> String {
        match self {
            Self::Connecting(target) => format!(
                "{} {target}…",
                language.text("Connecting to", "正在连接")
            ),
            Self::DeferredConnect(target) => format!(
                "{} {target}",
                language.text("Session restored — click Connect to reach", "会话已恢复 — 点击连接至")
            ),
            Self::StartFailed(error) => format!(
                "{} {error}",
                language.text("Could not start session.", "无法启动会话。")
            ),
            Self::Exited(Some(0)) => {
                if is_ssh {
                    language.text("SSH session closed.", "SSH 会话已关闭。").into()
                } else {
                    language.text("Shell exited.", "Shell 已退出。").into()
                }
            }
            Self::Exited(Some(code)) => match (language, is_ssh) {
                (Language::English, true) => format!("SSH session exited with status {code}."),
                (Language::ChineseSimplified, true) => {
                    format!("SSH 会话已退出，状态码为 {code}。")
                }
                (Language::English, false) => format!("Shell exited with status {code}."),
                (Language::ChineseSimplified, false) => {
                    format!("Shell 已退出，状态码为 {code}。")
                }
            },
            Self::Exited(None) => {
                if is_ssh {
                    language
                        .text("SSH connection closed.", "SSH 连接已断开。")
                        .into()
                } else {
                    language
                        .text("Shell session ended.", "Shell 会话已结束。")
                        .into()
                }
            }
            Self::IoError(error) => format!(
                "{} {error}",
                language.text("Terminal I/O error.", "终端读写失败。")
            ),
            Self::SshError(error) => error.clone(),
        }
    }
}

pub(super) fn reconnect_backoff_secs(attempt: u32) -> u64 {
    const BACKOFF: [u64; 5] = [2, 4, 8, 15, 30];
    BACKOFF[(attempt as usize).min(BACKOFF.len() - 1)]
}

pub(super) fn should_auto_reconnect(
    protocol: Option<HostProtocol>,
    auto_reconnect: bool,
    has_error: bool,
    ssh_clean_exit: bool,
    code: Option<i32>,
    attempt: u32,
) -> bool {
    protocol == Some(HostProtocol::Ssh)
        && auto_reconnect
        && !ssh_clean_exit
        && attempt < 5
        && (has_error || code != Some(0))
}

pub(super) fn should_close_protocol_on_exit(
    protocol: Option<HostProtocol>,
    has_error: bool,
    ssh_clean_exit: bool,
    code: Option<i32>,
) -> bool {
    match protocol {
        None => true,
        Some(HostProtocol::Ssh) => !has_error && ssh_clean_exit,
        Some(HostProtocol::Mosh) => code == Some(0),
        Some(HostProtocol::Telnet | HostProtocol::Serial) => false,
    }
}

pub(super) fn build_terminal_style(config: &TerminalConfig) -> TerminalStyle {
    let family = if config.font_family.trim().is_empty() {
        default_font_family().to_owned()
    } else {
        config.font_family.trim().to_owned()
    };
    let fallbacks: Vec<String> = config
        .font_fallback
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let triggers = gpui_terminal::TriggerSet::compile(
        config
            .triggers
            .iter()
            .filter(|r| r.enabled)
            .map(|r| (r.id, r.pattern.clone(), r.notify, r.bell, r.color)),
    );
    TerminalStyle::new(family, px(f32::from(config.font_size)))
        .line_height(config.line_height.factor())
        .palette(config.theme.palette_for_opacity(config.opacity))
        .background_alpha(0.0)
        .cursor_style(config.cursor_style.to_terminal())
        .cursor_blink(config.cursor_blink)
        .copy_on_select(config.copy_on_select)
        .option_as_meta(config.option_as_meta)
        .paste_protection(config.paste_protection)
        .ligatures(config.font_ligatures)
        .font_fallbacks(fallbacks)
        .triggers(triggers)
}

pub(super) fn default_font_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Menlo"
    } else if cfg!(windows) {
        "Consolas"
    } else {
        "DejaVu Sans Mono"
    }
}


pub(super) fn shell_command(shell: &ShellSettings, shell_integration: bool) -> PtyCommand {
    let executable = shell.executable();
    let mut command = PtyCommand::new(&executable);
    let mut handled_login = false;
    #[cfg(unix)]
    if shell_integration {
        (command, handled_login) = crate::shell_integration::apply(command, &executable, shell);
    }
    if cfg!(unix) && shell.login && !handled_login {
        command = command.arg("-l");
    }
    command
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .env("TERM_PROGRAM", "Portus")
        .env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"))
}

pub(super) fn custom_pty_command(program: &str, args: &[String]) -> PtyCommand {
    let mut command = PtyCommand::new(program);
    for arg in args {
        command = command.arg(arg);
    }
    command
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .env("TERM_PROGRAM", "Portus")
        .env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"))
}

pub(super) fn directory_title(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(relative) = path.strip_prefix(home)
    {
        return if relative.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~/{}", relative.display())
        };
    }
    path.display().to_string()
}

