use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use async_channel::Sender;
use base64::Engine as _;
use gpui_terminal::{ExitReport, GridSize, TerminalSink, Transport};
use rand::Rng as _;
use russh::keys::known_hosts::{check_known_hosts, learn_known_hosts};
use russh::keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate, load_secret_key};
use russh::{ChannelMsg, Disconnect, client};
use russh_sftp::client::SftpSession;
use tokio::runtime::Runtime;
use tokio::sync::{Notify, mpsc, oneshot, watch};

use crate::settings::{HostProfile, HostProtocol, Settings};

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

pub(crate) fn runtime() -> &'static Runtime {
    RUNTIME.get_or_init(|| {
        let workers = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(2, 4))
            .unwrap_or(2);
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(workers)
            .enable_all()
            .thread_name("portus-ssh")
            .build()
            .expect("failed to start tokio runtime for SSH")
    })
}

#[derive(Clone, Debug)]
pub enum SshPromptKind {
    Password {
        endpoint: String,
    },
    Passphrase {
        key_path: String,
    },
    RelayPassword {
        command: String,
        endpoint: String,
    },
    HostKey {
        host: String,
        port: u16,
        fingerprint: String,
    },
}

#[derive(Debug)]
pub struct SshPrompt {
    pub kind: SshPromptKind,
    pub reply: oneshot::Sender<Option<String>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockerContainer {
    pub name: String,
    pub image: String,
    pub status: String,
    pub running: bool,
    pub ports: String,
    pub cpu_pct: f32,
    pub mem_used: String,
    pub mem_pct: f32,
}

#[derive(Clone, Debug, Default)]
pub struct ServerTelemetry {
    pub cpu_pct: u8,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    pub disk_pct: u8,
    pub disk_used: String,
    pub load_avg: String,
    pub uptime: String,
    pub latency_ms: u32,
    pub containers: Vec<DockerContainer>,
}

#[derive(Debug)]
pub enum SshUiEvent {
    Connecting(String),
    Connected,
    Telemetry(ServerTelemetry),
    Prompt(SshPrompt),
    Error(String),
}

enum SshCommand {
    Data(Vec<u8>),
    Resize(GridSize),
    Terminate,
}

struct CommandState {
    data: Vec<u8>,
    resize: Option<GridSize>,
    terminate: bool,
}

struct CommandQueue {
    state: Mutex<CommandState>,
    notify: Notify,
    closed: AtomicBool,
}

impl CommandQueue {
    fn new() -> Self {
        Self {
            state: Mutex::new(CommandState {
                data: Vec::with_capacity(4096),
                resize: None,
                terminate: false,
            }),
            notify: Notify::new(),
            closed: AtomicBool::new(false),
        }
    }

    fn push_data(&self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return true;
        }
        if self.closed.load(Ordering::Acquire) {
            return false;
        }
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if state.terminate {
            return false;
        }
        state.data.extend_from_slice(bytes);
        drop(state);
        self.notify.notify_one();
        true
    }

    fn push_resize(&self, size: GridSize) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        if let Ok(mut state) = self.state.lock()
            && !state.terminate
        {
            state.resize = Some(size);
        }
        self.notify.notify_one();
    }

    fn terminate(&self) {
        self.closed.store(true, Ordering::Release);
        if let Ok(mut state) = self.state.lock() {
            state.terminate = true;
            state.data.clear();
            state.resize = None;
        }
        self.notify.notify_one();
    }

    async fn recv(&self) -> Option<SshCommand> {
        loop {
            if let Ok(mut state) = self.state.lock() {
                if !state.data.is_empty() {
                    let data = std::mem::take(&mut state.data);
                    return Some(SshCommand::Data(data));
                }
                if let Some(size) = state.resize.take() {
                    return Some(SshCommand::Resize(size));
                }
                if state.terminate || self.closed.load(Ordering::Acquire) {
                    return Some(SshCommand::Terminate);
                }
            }
            self.notify.notified().await;
        }
    }

    fn close(&self) {
        self.terminate();
    }
}

pub struct SshTransport {
    commands: Arc<CommandQueue>,
}

pub struct DockerLogRequest {
    pub container: String,
    pub tail: usize,
    pub timestamps: bool,
    pub reply: oneshot::Sender<Result<String, String>>,
}

pub struct DockerLogStreamRequest {
    pub container: String,
    pub tail: usize,
    pub timestamps: bool,
    /// Chunks of already-cleaned log text; an `Err` ends the stream.
    /// Dropping the receiver tells the sender to close the SSH channel.
    pub events: mpsc::UnboundedSender<Result<String, String>>,
}

pub struct ExecCommandRequest {
    pub command: String,
    pub reply: oneshot::Sender<Result<String, String>>,
}

pub struct UploadBytesRequest {
    pub remote_path: String,
    pub data: Vec<u8>,
    pub reply: oneshot::Sender<Result<String, String>>,
}

pub enum SshControlRequest {
    DockerLogs(DockerLogRequest),
    DockerLogsStream(DockerLogStreamRequest),
    ExecCommand(ExecCommandRequest),
    UploadBytes(UploadBytesRequest),
    OpenSftp(oneshot::Sender<Result<SftpSession, String>>),
}

#[derive(Clone)]
pub struct SshControl {
    tx: mpsc::UnboundedSender<SshControlRequest>,
}

impl SshControl {
    pub fn channel() -> (Self, mpsc::UnboundedReceiver<SshControlRequest>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { tx }, rx)
    }

    pub(crate) fn same_session(&self, other: &Self) -> bool {
        self.tx.same_channel(&other.tx)
    }

    pub(crate) async fn closed(&self) {
        self.tx.closed().await;
    }

    pub(crate) fn open_sftp(&self) -> oneshot::Receiver<Result<SftpSession, String>> {
        let (reply, rx) = oneshot::channel();
        let _ = self.tx.send(SshControlRequest::OpenSftp(reply));
        rx
    }

    pub fn fetch_docker_logs(
        &self,
        container: String,
        tail: usize,
        timestamps: bool,
    ) -> oneshot::Receiver<Result<String, String>> {
        let (reply, rx) = oneshot::channel();
        let req = DockerLogRequest {
            container,
            tail,
            timestamps,
            reply,
        };
        if let Err(err) = self.tx.send(SshControlRequest::DockerLogs(req))
            && let SshControlRequest::DockerLogs(req) = err.0
        {
            let _ = req.reply.send(Err("SSH session is closed".to_owned()));
        }
        rx
    }

    pub fn stream_docker_logs(
        &self,
        container: String,
        tail: usize,
        timestamps: bool,
    ) -> mpsc::UnboundedReceiver<Result<String, String>> {
        let (events, rx) = mpsc::unbounded_channel();
        let req = DockerLogStreamRequest {
            container,
            tail,
            timestamps,
            events,
        };
        if let Err(err) = self.tx.send(SshControlRequest::DockerLogsStream(req))
            && let SshControlRequest::DockerLogsStream(req) = err.0
        {
            let _ = req.events.send(Err("SSH session is closed".to_owned()));
        }
        rx
    }

    pub fn exec_command(&self, command: String) -> oneshot::Receiver<Result<String, String>> {
        let (reply, rx) = oneshot::channel();
        let req = ExecCommandRequest { command, reply };
        if let Err(err) = self.tx.send(SshControlRequest::ExecCommand(req))
            && let SshControlRequest::ExecCommand(req) = err.0
        {
            let _ = req.reply.send(Err("SSH session is closed".to_owned()));
        }
        rx
    }

    pub fn upload_bytes(
        &self,
        remote_path: String,
        data: Vec<u8>,
    ) -> oneshot::Receiver<Result<String, String>> {
        let (reply, rx) = oneshot::channel();
        let req = UploadBytesRequest {
            remote_path,
            data,
            reply,
        };
        if let Err(err) = self.tx.send(SshControlRequest::UploadBytes(req))
            && let SshControlRequest::UploadBytes(req) = err.0
        {
            let _ = req.reply.send(Err("SSH session is closed".to_owned()));
        }
        rx
    }
}

impl SshTransport {
    pub fn spawn(
        host: HostProfile,
        route: SshRoute,
        sink: TerminalSink,
        events: Sender<SshUiEvent>,
        control_rx: mpsc::UnboundedReceiver<SshControlRequest>,
        telemetry_active: watch::Receiver<bool>,
        clean_exit: Arc<AtomicBool>,
    ) -> gpui_terminal::Result<Self> {
        let commands = Arc::new(CommandQueue::new());
        let receiver = Arc::clone(&commands);
        runtime().spawn(async move {
            run_ssh_session(
                host,
                route,
                sink,
                events,
                receiver,
                control_rx,
                telemetry_active,
                clean_exit,
            )
            .await;
        });
        Ok(Self { commands })
    }
}

impl Drop for SshTransport {
    fn drop(&mut self) {
        self.commands.close();
    }
}

impl Transport for SshTransport {
    fn write(&mut self, bytes: &[u8]) -> gpui_terminal::Result<()> {
        if self.commands.push_data(bytes) {
            Ok(())
        } else {
            Err(gpui_terminal::Error::Closed)
        }
    }

    fn resize(&mut self, size: GridSize) -> gpui_terminal::Result<()> {
        self.commands.push_resize(size);
        Ok(())
    }

    fn terminate(&mut self) -> gpui_terminal::Result<()> {
        self.commands.terminate();
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct JumpTarget {
    username: String,
    host: String,
    port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct JumpHop {
    username: String,
    host: String,
    port: u16,
    identity_file: String,
    encrypted_password: String,
}

/// The resolved jump hosts retained for a terminal's initial connection and reconnects.
#[derive(Clone, Default)]
pub(crate) struct SshRoute(Arc<[JumpHop]>);

impl SshRoute {
    pub(crate) fn prepare(host: &HostProfile, settings: &Settings) -> (HostProfile, Self) {
        let host = settings.resolve_host_auth(host);
        let route = if host.protocol == HostProtocol::Ssh {
            let jumps = resolve_jump_chain_with_auth(&host, &settings.hosts, |hop| {
                let hop = settings.resolve_host_auth(hop);
                (hop.identity_file, hop.password)
            });
            Self(jumps.into())
        } else {
            Self::default()
        };
        (host, route)
    }
}

fn resolve_jump_chain(host: &HostProfile, all_hosts: &[HostProfile]) -> Vec<JumpHop> {
    resolve_jump_chain_with_auth(host, all_hosts, |hop| {
        (hop.identity_file.clone(), hop.password.clone())
    })
}

fn resolve_jump_chain_with_auth(
    host: &HostProfile,
    all_hosts: &[HostProfile],
    auth: impl Fn(&HostProfile) -> (String, String),
) -> Vec<JumpHop> {
    if host.jump_host_id.is_none() && host.jump_host.trim().is_empty() {
        return Vec::new();
    }
    let mut visited = HashSet::new();
    if host.id != 0 {
        visited.insert(host.id);
    }
    let mut hops = Vec::new();
    collect_jump_hops(host, all_hosts, &auth, &mut visited, &mut hops);
    hops
}

fn collect_jump_hops(
    host: &HostProfile,
    all_hosts: &[HostProfile],
    auth: &impl Fn(&HostProfile) -> (String, String),
    visited: &mut HashSet<u64>,
    hops: &mut Vec<JumpHop>,
) {
    if let Some(jid) = host.jump_host_id
        && visited.insert(jid)
        && let Some(jump_profile) = all_hosts
            .iter()
            .find(|h| h.id == jid && h.protocol == HostProtocol::Ssh)
    {
        collect_jump_hops(jump_profile, all_hosts, auth, visited, hops);
        let (identity_file, encrypted_password) = auth(jump_profile);
        hops.push(JumpHop {
            username: if jump_profile.username.is_empty() {
                host.username.clone()
            } else {
                jump_profile.username.clone()
            },
            host: jump_profile.address.clone(),
            port: jump_profile.port,
            identity_file,
            encrypted_password,
        });
        return;
    }

    for target in parse_jump_targets(&host.jump_host, &host.username) {
        let matched = all_hosts.iter().find(|h| {
            h.protocol == HostProtocol::Ssh
                && !visited.contains(&h.id)
                && h.address == target.host
                && h.port == target.port
                && (h.username.is_empty() || h.username == target.username)
        });
        if let Some(jump_profile) = matched {
            if jump_profile.id != 0 {
                visited.insert(jump_profile.id);
            }
            let (identity_file, encrypted_password) = auth(jump_profile);
            hops.push(JumpHop {
                username: target.username,
                host: target.host,
                port: target.port,
                identity_file,
                encrypted_password,
            });
        } else {
            hops.push(JumpHop {
                username: target.username,
                host: target.host,
                port: target.port,
                identity_file: auth(host).0,
                encrypted_password: String::new(),
            });
        }
    }
}

fn relay_command_lines(raw: &str) -> impl Iterator<Item = &str> {
    raw.split(['\n', '\r'])
        .flat_map(|line| line.split(";;"))
        .map(str::trim)
        .filter(|cmd| !cmd.is_empty())
}

/// Checks the configured route. The server's SFTP subsystem is checked at connection time.
pub(crate) fn supports_sftp(host: &HostProfile, all_hosts: &[HostProfile]) -> bool {
    host.protocol == HostProtocol::Ssh
        && (relay_command_lines(&host.jump_relay_command).next().is_none()
            || resolve_jump_chain(host, all_hosts).is_empty())
}

fn strip_ansi(bytes: &[u8]) -> Cow<'_, str> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        let text = String::from_utf8_lossy(bytes);
        return Cow::Owned(strip_ansi_text(&text));
    };
    if !text.as_bytes().contains(&0x1b) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(strip_ansi_text(text))
}

fn strip_ansi_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if ('@'..='~').contains(&next) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(next) = chars.next() {
                        if next == '\x07' {
                            break;
                        }
                        if next == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn trailing_line(text: &str) -> &str {
    let after_nl = text.rsplit('\n').next().unwrap_or(text);
    let after_cr = after_nl.rsplit('\r').next().unwrap_or(after_nl);
    after_cr.trim()
}

fn is_password_prompt(text: &str) -> bool {
    let line = trailing_line(text);
    if !(line.ends_with(':') || line.ends_with('：')) {
        return false;
    }
    let lower = line.to_ascii_lowercase();
    if ["verification", "otp", "2fa", "token", "passphrase", "pin"]
        .iter()
        .any(|blocked| lower.contains(blocked))
    {
        return false;
    }
    lower.contains("password")
        || lower.contains("passwd")
        || line.contains("密码")
        || line.contains("口令")
}

fn is_host_key_prompt(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("are you sure you want to continue connecting")
        || lower.contains("continue connecting (yes/no")
}

fn is_ssh_connect_failure(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "could not resolve hostname",
        "connection refused",
        "connection timed out",
        "no route to host",
        "host key verification failed",
        "network is unreachable",
        "ssh: connect to host",
        "temporary failure in name resolution",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_relay_auth_failure(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "authentication failure",
        "incorrect password",
        "sorry, try again",
        "su: sorry",
        "permission denied",
        "not in the sudoers",
        "认证失败",
        "鉴定故障",
        "密码错误",
        "对不起，请重试",
    ]
    .iter()
    .any(|needle| lower.contains(needle) || text.contains(needle))
}

fn is_shell_prompt(text: &str) -> bool {
    let line = trailing_line(text);
    if line.is_empty() || is_password_prompt(text) {
        return false;
    }
    line.ends_with('$')
        || line.ends_with('#')
        || line.ends_with('%')
        || line.ends_with('>')
        || line.ends_with('❯')
        || line.ends_with('➜')
        || line.starts_with('➜')
        || line.starts_with('❯')
}

fn strip_echoed_command<'a>(text: &'a str, command: &str) -> &'a str {
    let trimmed_cmd = command.trim();
    if trimmed_cmd.is_empty() {
        return text;
    }
    if let Some((first, rest)) = text.split_once('\n') {
        let first_clean = first.trim_matches(['\r', ' ', '\t']);
        if first_clean == trimmed_cmd || first_clean.ends_with(trimmed_cmd) {
            return rest;
        }
    }
    let clean = text.trim_matches(['\r', ' ', '\t']);
    if clean == trimmed_cmd {
        return "";
    }
    text
}

fn build_target_ssh_command(host: &HostProfile) -> String {
    let address = host
        .address
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&host.address);
    let destination = format!("{}@{address}", host.username);
    shell_words::join([
        "ssh".to_string(),
        "-p".to_string(),
        host.port.to_string(),
        destination,
    ])
}

fn append_tail(buf: &mut String, chunk: &str, max_bytes: usize) {
    buf.push_str(chunk);
    if buf.len() > max_bytes {
        let mut cut = buf.len() - max_bytes;
        while cut < buf.len() && !buf.is_char_boundary(cut) {
            cut += 1;
        }
        buf.drain(..cut);
    }
}

fn parse_jump_targets(jump_host: &str, default_user: &str) -> Vec<JumpTarget> {
    jump_host
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|item| {
            let item = item.strip_prefix("ssh://").unwrap_or(item);
            let (username, endpoint) = match item.split_once('@') {
                Some((user, rest)) if !user.is_empty() => (user.to_string(), rest),
                _ => (default_user.to_string(), item),
            };
            let (host, port) = if let Some(rest) = endpoint.strip_prefix('[') {
                if let Some((addr, after)) = rest.split_once(']') {
                    let port = after
                        .strip_prefix(':')
                        .and_then(|p| p.parse::<u16>().ok())
                        .unwrap_or(22);
                    (addr.to_string(), port)
                } else {
                    return None;
                }
            } else if endpoint.matches(':').count() == 1 {
                let (addr, port_str) = endpoint.rsplit_once(':')?;
                let port = port_str.parse::<u16>().ok().unwrap_or(22);
                (addr.to_string(), port)
            } else {
                (endpoint.to_string(), 22)
            };
            Some(JumpTarget {
                username,
                host,
                port,
            })
        })
        .collect()
}

pub(crate) fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(relative) = raw.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(relative);
    }
    PathBuf::from(raw)
}

async fn request_prompt(events: &Sender<SshUiEvent>, kind: SshPromptKind) -> Option<String> {
    let (reply_tx, reply_rx) = oneshot::channel();
    if events
        .send(SshUiEvent::Prompt(SshPrompt {
            kind,
            reply: reply_tx,
        }))
        .await
        .is_err()
    {
        return None;
    }
    reply_rx.await.ok().flatten()
}

pub(crate) struct ClientHandler {
    host: String,
    port: u16,
    events: Sender<SshUiEvent>,
    key_error: Arc<Mutex<Option<String>>>,
    forwarded_tx: Option<mpsc::UnboundedSender<russh::Channel<russh::client::Msg>>>,
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<russh::client::Msg>,
        _connected_address: &str,
        _connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: russh::client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        if let Some(tx) = &self.forwarded_tx {
            let _ = tx.send(channel);
        }
        Ok(())
    }

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let pubkey: Cow<'_, russh::keys::PublicKey> = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => Cow::Borrowed(key),
            PublicKeyOrCertificate::Certificate(cert) => {
                Cow::Owned(russh::keys::PublicKey::new(cert.public_key().clone(), ""))
            }
        };

        match check_known_hosts(&self.host, self.port, pubkey.as_ref()) {
            Ok(true) => Ok(true),
            Ok(false) | Err(russh::keys::Error::IO(_)) => {
                let fingerprint = pubkey.fingerprint(Default::default()).to_string();
                let answer = request_prompt(
                    &self.events,
                    SshPromptKind::HostKey {
                        host: self.host.clone(),
                        port: self.port,
                        fingerprint,
                    },
                )
                .await;
                if matches!(answer.as_deref(), Some("trust" | "yes")) {
                    if let Some(home) = dirs::home_dir() {
                        let _ = std::fs::create_dir_all(home.join(".ssh"));
                    }
                    let _ = learn_known_hosts(&self.host, self.port, pubkey.as_ref());
                    Ok(true)
                } else {
                    *self.key_error.lock().unwrap() = Some(format!(
                        "Host key verification rejected for {}:{}",
                        self.host, self.port
                    ));
                    Ok(false)
                }
            }
            Err(russh::keys::Error::KeyChanged { line }) => {
                *self.key_error.lock().unwrap() = Some(format!(
                    "WARNING: Host key for {}:{} has changed (known_hosts line {line}). Connection aborted.",
                    self.host, self.port
                ));
                Ok(false)
            }
            Err(error) => {
                *self.key_error.lock().unwrap() = Some(format!("Host key check failed: {error}"));
                Ok(false)
            }
        }
    }
}

fn client_config() -> Arc<client::Config> {
    static CONFIG: OnceLock<Arc<client::Config>> = OnceLock::new();
    Arc::clone(CONFIG.get_or_init(|| {
        Arc::new(client::Config {
            // Balance high throughput with bounded per-channel memory across
            // terminal, SFTP, telemetry, Docker logs, and port-forwarding channels.
            window_size: 2 * 1024 * 1024,
            maximum_packet_size: 64 * 1024,
            channel_buffer_size: 64,
            inactivity_timeout: Some(Duration::from_secs(3600)),
            keepalive_interval: Some(Duration::from_secs(30)),
            keepalive_max: 3,
            nodelay: true,
            ..Default::default()
        })
    }))
}

async fn authenticate_session(
    session: &mut client::Handle<ClientHandler>,
    username: &str,
    identity_file: &str,
    password: Option<&str>,
    endpoint: &str,
    events: &Sender<SshUiEvent>,
) -> Result<(), String> {
    // 1. Explicit identity file
    if !identity_file.trim().is_empty() {
        let path = expand_tilde(identity_file.trim());
        let key_pair = load_key_with_prompt(&path, events).await?;
        let rsa_hash = session
            .best_supported_rsa_hash()
            .await
            .map_err(|error| error.to_string())?
            .flatten();
        let res = session
            .authenticate_publickey(
                username,
                PrivateKeyWithHashAlg::new(Arc::new(key_pair), rsa_hash),
            )
            .await
            .map_err(|e| e.to_string())?;
        if res.success() {
            return Ok(());
        }
    }

    // 2. Saved password (if configured)
    if let Some(pw) = password.filter(|pw| !pw.is_empty())
        && let Ok(res) = session.authenticate_password(username, pw).await
        && res.success()
    {
        return Ok(());
    }

    if identity_file.trim().is_empty() {
        // 3. Try SSH agent on Unix
        #[cfg(unix)]
        if let Ok(sock) = std::env::var("SSH_AUTH_SOCK")
            && !sock.is_empty()
            && let Ok(mut agent) =
                russh::keys::agent::client::AgentClient::connect_uds(sock).await
            && let Ok(identities) = agent.request_identities().await
        {
            let rsa_hash = session
                .best_supported_rsa_hash()
                .await
                .ok()
                .flatten()
                .flatten();
            for identity in identities {
                if let Ok(res) = session
                    .authenticate_publickey_with(
                        username,
                        identity.public_key().into_owned(),
                        rsa_hash,
                        &mut agent,
                    )
                    .await
                    && res.success()
                {
                    return Ok(());
                }
            }
        }

        // 3. Try default keys in ~/.ssh/
        if let Some(home) = dirs::home_dir() {
            let ssh_dir = home.join(".ssh");
            let rsa_hash = session
                .best_supported_rsa_hash()
                .await
                .ok()
                .flatten()
                .flatten();
            for name in ["id_ed25519", "id_ecdsa", "id_rsa"] {
                let candidate = ssh_dir.join(name);
                if candidate.is_file()
                    && let Ok(key_pair) = load_secret_key(&candidate, None)
                {
                    if let Ok(res) = session
                        .authenticate_publickey(
                            username,
                            PrivateKeyWithHashAlg::new(Arc::new(key_pair), rsa_hash),
                        )
                        .await
                        && res.success()
                    {
                        return Ok(());
                    }
                }
            }
        }
    }

    // 4. Fallback to interactive password authentication
    for _ in 0..3 {
        let Some(password) = request_prompt(
            events,
            SshPromptKind::Password {
                endpoint: endpoint.to_string(),
            },
        )
        .await
        else {
            return Err("Authentication cancelled.".into());
        };
        let res = session
            .authenticate_password(username, password)
            .await
            .map_err(|e| e.to_string())?;
        if res.success() {
            return Ok(());
        }
    }

    Err(format!("Authentication failed for {endpoint}"))
}

async fn load_key_with_prompt(
    path: &Path,
    events: &Sender<SshUiEvent>,
) -> Result<russh::keys::PrivateKey, String> {
    match load_secret_key(path, None) {
        Ok(key) => Ok(key),
        Err(first_err) => {
            let err_msg = first_err.to_string();
            let lower_err = err_msg.to_ascii_lowercase();
            let maybe_encrypted = ["encrypt", "passphrase", "decrypt"]
                .iter()
                .any(|needle| lower_err.contains(needle));
            if !maybe_encrypted {
                return Err(format!("Failed to load key {}: {first_err}", path.display()));
            }
            let key_path = path.display().to_string();
            let Some(passphrase) =
                request_prompt(events, SshPromptKind::Passphrase { key_path }).await
            else {
                return Err("Key passphrase prompt cancelled.".into());
            };
            load_secret_key(path, Some(&passphrase))
                .map_err(|e| format!("Failed to decrypt key {}: {e}", path.display()))
        }
    }
}

async fn connect_jump_chain(
    jumps: &[JumpHop],
    fallback_identity: &str,
    config: &Arc<client::Config>,
    events: &Sender<SshUiEvent>,
) -> Result<Option<(client::Handle<ClientHandler>, String)>, String> {
    let mut current_session: Option<client::Handle<ClientHandler>> = None;
    let mut last_endpoint = String::new();
    for jump in jumps {
        let endpoint = format!("{}@{}:{}", jump.username, jump.host, jump.port);
        let _ = events
            .send(SshUiEvent::Connecting(format!("Jump: {endpoint}")))
            .await;

        let key_error = Arc::new(Mutex::new(None));
        let handler = ClientHandler {
            host: jump.host.clone(),
            port: jump.port,
            events: events.clone(),
            key_error: Arc::clone(&key_error),
            forwarded_tx: None,
        };
        let mut session = match current_session.take() {
            None => client::connect(
                Arc::clone(config),
                (jump.host.as_str(), jump.port),
                handler,
            )
            .await
            .map_err(|e| {
                key_error
                    .lock()
                    .unwrap()
                    .take()
                    .unwrap_or_else(|| e.to_string())
            })?,
            Some(prev) => {
                let channel = prev
                    .channel_open_direct_tcpip(jump.host.clone(), u32::from(jump.port), "127.0.0.1", 0)
                    .await
                    .map_err(|e| format!("Jump tunnel to {endpoint} failed: {e}"))?;
                client::connect_stream(Arc::clone(config), channel.into_stream(), handler)
                    .await
                    .map_err(|e| {
                        key_error
                            .lock()
                            .unwrap()
                            .take()
                            .unwrap_or_else(|| e.to_string())
                    })?
            }
        };
        let identity = if jump.identity_file.trim().is_empty() {
            fallback_identity
        } else {
            jump.identity_file.as_str()
        };
        let saved_password = crate::vault::decrypt_secret(&jump.encrypted_password);
        authenticate_session(
            &mut session,
            &jump.username,
            identity,
            saved_password.as_deref(),
            &endpoint,
            events,
        )
        .await?;
        current_session = Some(session);
        last_endpoint = endpoint;
    }
    Ok(current_session.map(|session| (session, last_endpoint)))
}

pub(crate) struct RelayExecOutput {
    pub(crate) exit_code: Option<u32>,
    pub(crate) output: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RelayDirEntry {
    pub(crate) name: String,
    pub(crate) is_dir: bool,
    pub(crate) size: u64,
    pub(crate) permissions: Option<u32>,
}

pub(crate) struct RelaySession {
    jump_ssh: Arc<client::Handle<ClientHandler>>,
    relay_commands: Vec<String>,
    relay_password: Option<String>,
    target_cmd: String,
    target_password: Option<String>,
    channel: tokio::sync::Mutex<Option<russh::Channel<russh::client::Msg>>>,
}

#[derive(Clone)]
pub(crate) enum McpSshSession {
    Direct(Arc<client::Handle<ClientHandler>>),
    Relay(Arc<RelaySession>),
}

impl McpSshSession {
    pub(crate) fn mode(&self) -> &'static str {
        match self {
            Self::Direct(_) => "direct",
            Self::Relay(_) => "relay",
        }
    }

    pub(crate) async fn disconnect(&self) {
        match self {
            Self::Direct(ssh) => {
                let _ = ssh.disconnect(Disconnect::ByApplication, "", "en").await;
            }
            Self::Relay(relay) => {
                relay.disconnect().await;
            }
        }
    }
}

pub(crate) async fn connect_mcp_target(
    host: &HostProfile,
    settings: &Settings,
    events: &Sender<SshUiEvent>,
) -> Result<McpSshSession, String> {
    let (resolved, route) = SshRoute::prepare(host, settings);
    let relay_commands: Vec<String> = relay_command_lines(&resolved.jump_relay_command)
        .map(str::to_owned)
        .collect();
    let use_relay = !route.0.is_empty() && !relay_commands.is_empty();

    if !use_relay {
        let handle = connect_target_through(&resolved, &route.0, events, None).await?;
        return Ok(McpSshSession::Direct(Arc::new(handle)));
    }

    let config = client_config();
    let (jump_ssh, _) = connect_jump_chain(&route.0, &resolved.identity_file, &config, events)
        .await?
        .ok_or_else(|| "No jump host configured for relay.".to_owned())?;

    let relay_password =
        crate::vault::decrypt_secret(&resolved.jump_relay_password).filter(|pw| !pw.is_empty());
    let target_password =
        crate::vault::decrypt_secret(&resolved.password).filter(|pw| !pw.is_empty());
    let target_cmd = build_target_ssh_command(&resolved);

    let ch = open_relay_target_shell(
        &jump_ssh,
        &relay_commands,
        relay_password.as_deref(),
        &target_cmd,
        target_password.as_deref(),
    )
    .await?;

    Ok(McpSshSession::Relay(Arc::new(RelaySession {
        jump_ssh: Arc::new(jump_ssh),
        relay_commands,
        relay_password,
        target_cmd,
        target_password,
        channel: tokio::sync::Mutex::new(Some(ch)),
    })))
}

pub(crate) async fn connect_target(
    host: &HostProfile,
    all_hosts: &[HostProfile],
    events: &Sender<SshUiEvent>,
) -> Result<client::Handle<ClientHandler>, String> {
    connect_target_with_forwarding(host, all_hosts, events, None).await
}

pub(crate) async fn connect_target_with_forwarding(
    host: &HostProfile,
    all_hosts: &[HostProfile],
    events: &Sender<SshUiEvent>,
    forwarded_tx: Option<mpsc::UnboundedSender<russh::Channel<russh::client::Msg>>>,
) -> Result<client::Handle<ClientHandler>, String> {
    let jumps = resolve_jump_chain(host, all_hosts);
    if !jumps.is_empty() && relay_command_lines(&host.jump_relay_command).next().is_some() {
        return Err(
            "Jump relay commands are only supported in interactive SSH terminal sessions, not SFTP or port forwarding."
                .into(),
        );
    }

    connect_target_through(host, &jumps, events, forwarded_tx).await
}

async fn connect_target_through(
    host: &HostProfile,
    jumps: &[JumpHop],
    events: &Sender<SshUiEvent>,
    forwarded_tx: Option<mpsc::UnboundedSender<russh::Channel<russh::client::Msg>>>,
) -> Result<client::Handle<ClientHandler>, String> {
    let config = client_config();
    let current_session = connect_jump_chain(jumps, &host.identity_file, &config, events)
        .await?
        .map(|(session, _)| session);

    let endpoint = host.endpoint();
    let _ = events.send(SshUiEvent::Connecting(endpoint.clone())).await;

    let key_error = Arc::new(Mutex::new(None));
    let handler = ClientHandler {
        host: host.address.clone(),
        port: host.port,
        events: events.clone(),
        key_error: Arc::clone(&key_error),
        forwarded_tx,
    };

    let mut session = match current_session {
        None => client::connect(
            config,
            (host.address.as_str(), host.port),
            handler,
        )
        .await
        .map_err(|e| {
            key_error
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| e.to_string())
        })?,
        Some(prev) => {
            let channel = prev
                .channel_open_direct_tcpip(
                    host.address.clone(),
                    u32::from(host.port),
                    "127.0.0.1",
                    0,
                )
                .await
                .map_err(|e| format!("Jump tunnel to {endpoint} failed: {e}"))?;
            client::connect_stream(config, channel.into_stream(), handler)
                .await
                .map_err(|e| {
                    key_error
                        .lock()
                        .unwrap()
                        .take()
                        .unwrap_or_else(|| e.to_string())
                })?
        }
    };

    let saved_password = crate::vault::decrypt_secret(&host.password);
    authenticate_session(
        &mut session,
        &host.username,
        &host.identity_file,
        saved_password.as_deref(),
        &endpoint,
        events,
    )
    .await?;

    Ok(session)
}

enum RelayOutcome {
    Completed,
    UserTakeover,
    Closed(Option<i32>),
    Terminated,
}

enum TargetHandoff {
    Ready { remaining_pw: Option<String> },
    Closed(Option<i32>),
    Terminated,
}

/// Suppresses the echoed `ssh ...` command line and any automated target password
/// prompt so the terminal starts cleanly with the final target host's output.
async fn wait_for_target_handoff(
    target_cmd: &str,
    saved_target_pw: Option<&str>,
    channel: &mut russh::Channel<russh::client::Msg>,
    sink: &TerminalSink,
    rx: &CommandQueue,
) -> TargetHandoff {
    let mut raw_buf = Vec::new();
    let mut text_buf = String::new();
    let mut echo_skipped = false;
    let mut pw_to_send = saved_target_pw.map(str::to_owned);
    let mut waiting_after_pw = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);

    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                if !raw_buf.is_empty() {
                    sink.output(&raw_buf);
                }
                return TargetHandoff::Ready { remaining_pw: pw_to_send };
            }
            cmd = rx.recv() => {
                match cmd {
                    Some(SshCommand::Data(bytes)) => {
                        if !raw_buf.is_empty() {
                            sink.output(&raw_buf);
                        }
                        if channel.data_bytes(bytes).await.is_err() {
                            return TargetHandoff::Closed(None);
                        }
                        return TargetHandoff::Ready { remaining_pw: None };
                    }
                    Some(SshCommand::Resize(size)) => {
                        let _ = channel
                            .window_change(
                                u32::try_from(size.columns.max(1)).unwrap_or(u32::MAX),
                                u32::try_from(size.rows.max(1)).unwrap_or(u32::MAX),
                                0,
                                0,
                            )
                            .await;
                    }
                    Some(SshCommand::Terminate) | None => {
                        return TargetHandoff::Terminated;
                    }
                }
            }
            msg = channel.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        raw_buf.extend_from_slice(&data);
                        append_tail(&mut text_buf, &strip_ansi(&data), 4096);

                        if !echo_skipped {
                            // Wait until the echoed `ssh ...` command line ends with a newline.
                            if let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                                raw_buf.drain(..=nl);
                                let cleaned = strip_echoed_command(&text_buf, target_cmd).to_owned();
                                text_buf = cleaned;
                                echo_skipped = true;
                            } else {
                                continue;
                            }
                        }

                        if waiting_after_pw {
                            // Discard the newline echoed right after sending the password.
                            if let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                                raw_buf.drain(..=nl);
                                text_buf.clear();
                                waiting_after_pw = false;
                            } else {
                                continue;
                            }
                        }

                        if is_password_prompt(&text_buf) {
                            if let Some(pw) = pw_to_send.take() {
                                let payload = format!("{pw}\r");
                                if channel.data_bytes(payload.into_bytes()).await.is_err() {
                                    return TargetHandoff::Closed(None);
                                }
                                raw_buf.clear();
                                text_buf.clear();
                                waiting_after_pw = true;
                                continue;
                            } else {
                                // Manual password required: reveal prompt immediately.
                                if !raw_buf.is_empty() {
                                    sink.output(&raw_buf);
                                }
                                return TargetHandoff::Ready { remaining_pw: None };
                            }
                        }

                        // Once real target output (banner, prompt, or host-key question) arrives,
                        // flush it cleanly and hand off to the live interactive loop.
                        let has_visible = !text_buf.trim().is_empty();
                        if echo_skipped && has_visible {
                            // If we still have a saved password, wait briefly for a possible password prompt
                            // only if the visible text looks like a partial SSH preamble rather than a shell prompt.
                            if pw_to_send.is_some()
                                && !is_shell_prompt(&text_buf)
                                && !text_buf.to_lowercase().contains("yes/no")
                                && !text_buf.contains("Last login")
                            {
                                continue;
                            }
                            if !raw_buf.is_empty() {
                                sink.output(&raw_buf);
                            }
                            return TargetHandoff::Ready { remaining_pw: pw_to_send };
                        }
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        if !raw_buf.is_empty() {
                            sink.output(&raw_buf);
                        }
                        return TargetHandoff::Closed(i32::try_from(exit_status).ok());
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        if !raw_buf.is_empty() {
                            sink.output(&raw_buf);
                        }
                        return TargetHandoff::Closed(None);
                    }
                    _ => {}
                }
            }
        }
    }
}

const MAX_MUTED_BUF: usize = 65_536;

fn push_muted(buf: &mut Vec<u8>, data: &[u8]) {
    if buf.len() + data.len() > MAX_MUTED_BUF {
        let excess = (buf.len() + data.len()).saturating_sub(MAX_MUTED_BUF);
        let drain = excess.min(buf.len());
        buf.drain(..drain);
    }
    buf.extend_from_slice(data);
}

async fn wait_for_initial_shell(
    channel: &mut russh::Channel<russh::client::Msg>,
    muted_buf: &mut Vec<u8>,
    rx: &CommandQueue,
) -> RelayOutcome {
    let mut buf = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    let mut saw_output = false;

    loop {
        let idle_duration = if is_shell_prompt(&buf) {
            Duration::from_millis(180)
        } else if saw_output {
            Duration::from_millis(900)
        } else {
            Duration::from_secs(4)
        };
        let sleep_until = (tokio::time::Instant::now() + idle_duration).min(deadline);

        tokio::select! {
            _ = tokio::time::sleep_until(sleep_until) => {
                return RelayOutcome::Completed;
            }
            cmd = rx.recv() => {
                match cmd {
                    Some(SshCommand::Data(bytes)) => {
                        if channel.data_bytes(bytes).await.is_err() {
                            return RelayOutcome::Closed(None);
                        }
                        return RelayOutcome::UserTakeover;
                    }
                    Some(SshCommand::Resize(size)) => {
                        let _ = channel
                            .window_change(
                                u32::try_from(size.columns.max(1)).unwrap_or(u32::MAX),
                                u32::try_from(size.rows.max(1)).unwrap_or(u32::MAX),
                                0,
                                0,
                            )
                            .await;
                    }
                    Some(SshCommand::Terminate) | None => {
                        return RelayOutcome::Terminated;
                    }
                }
            }
            msg = channel.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        saw_output = true;
                        push_muted(muted_buf, &data);
                        append_tail(&mut buf, &strip_ansi(&data), 4096);
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        return RelayOutcome::Closed(i32::try_from(exit_status).ok());
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        return RelayOutcome::Closed(None);
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn run_relay_step(
    command: &str,
    jump_endpoint: &str,
    saved_relay_password: Option<&str>,
    saved_pw_used: &mut bool,
    resolved_relay_pw: &mut Option<String>,
    channel: &mut russh::Channel<russh::client::Msg>,
    muted_buf: &mut Vec<u8>,
    events: &Sender<SshUiEvent>,
    rx: &CommandQueue,
) -> RelayOutcome {
    let _ = events
        .send(SshUiEvent::Connecting(format!("Relay: {command}")))
        .await;
    let line = format!("{command}\r");
    if channel.data_bytes(line.into_bytes()).await.is_err() {
        return RelayOutcome::Closed(None);
    }

    let mut step_buf = String::new();
    let mut awaiting_post_auth = false;
    let mut prompt_attempts = 0u8;
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(12);

    loop {
        let effective = strip_echoed_command(&step_buf, command);

        if is_password_prompt(effective) {
            if prompt_attempts >= 3 {
                return RelayOutcome::UserTakeover;
            }
            prompt_attempts += 1;

            let password = if !*saved_pw_used
                && let Some(saved) = saved_relay_password.filter(|pw| !pw.is_empty())
            {
                *saved_pw_used = true;
                saved.to_owned()
            } else {
                let Some(pw) = request_prompt(
                    events,
                    SshPromptKind::RelayPassword {
                        command: command.to_owned(),
                        endpoint: jump_endpoint.to_owned(),
                    },
                )
                .await
                else {
                    return RelayOutcome::UserTakeover;
                };
                pw
            };
            *resolved_relay_pw = Some(password.clone());

            let payload = format!("{password}\r");
            if channel.data_bytes(payload.into_bytes()).await.is_err() {
                return RelayOutcome::Closed(None);
            }
            step_buf.clear();
            awaiting_post_auth = true;
            deadline = tokio::time::Instant::now() + Duration::from_secs(12);
            continue;
        }

        if awaiting_post_auth && is_relay_auth_failure(effective) {
            return RelayOutcome::UserTakeover;
        }

        let ready_to_settle = is_shell_prompt(effective);
        let sleep_until = if ready_to_settle {
            (tokio::time::Instant::now() + Duration::from_millis(200)).min(deadline)
        } else {
            deadline
        };

        tokio::select! {
            _ = tokio::time::sleep_until(sleep_until) => {
                if ready_to_settle {
                    return RelayOutcome::Completed;
                }
                return RelayOutcome::UserTakeover;
            }
            cmd = rx.recv() => {
                match cmd {
                    Some(SshCommand::Data(bytes)) => {
                        if channel.data_bytes(bytes).await.is_err() {
                            return RelayOutcome::Closed(None);
                        }
                        return RelayOutcome::UserTakeover;
                    }
                    Some(SshCommand::Resize(size)) => {
                        let _ = channel
                            .window_change(
                                u32::try_from(size.columns.max(1)).unwrap_or(u32::MAX),
                                u32::try_from(size.rows.max(1)).unwrap_or(u32::MAX),
                                0,
                                0,
                            )
                            .await;
                    }
                    Some(SshCommand::Terminate) | None => {
                        return RelayOutcome::Terminated;
                    }
                }
            }
            msg = channel.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        push_muted(muted_buf, &data);
                        append_tail(&mut step_buf, &strip_ansi(&data), 8192);
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        return RelayOutcome::Closed(i32::try_from(exit_status).ok());
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        return RelayOutcome::Closed(None);
                    }
                    _ => {}
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChannelLoopStep {
    Continue,
    WaitForClose,
    Break,
}

#[derive(Default)]
struct ChannelExitTracker {
    exit_code: Option<i32>,
    remote_closed: bool,
    terminated_locally: bool,
}

impl ChannelExitTracker {
    fn on_channel_msg(&mut self, msg: Option<&ChannelMsg>) -> ChannelLoopStep {
        match msg {
            Some(ChannelMsg::ExitStatus { exit_status }) => {
                self.exit_code = i32::try_from(*exit_status).ok();
                self.remote_closed = true;
                ChannelLoopStep::Continue
            }
            Some(ChannelMsg::ExitSignal { .. }) => {
                self.remote_closed = true;
                ChannelLoopStep::Continue
            }
            Some(ChannelMsg::Eof) => {
                self.remote_closed = true;
                ChannelLoopStep::WaitForClose
            }
            Some(ChannelMsg::Close) => {
                self.remote_closed = true;
                ChannelLoopStep::Break
            }
            None => ChannelLoopStep::Break,
            Some(_) => ChannelLoopStep::Continue,
        }
    }

    fn mark_terminated(&mut self) {
        self.terminated_locally = true;
    }

    fn is_clean_remote_exit(&self) -> bool {
        self.remote_closed && !self.terminated_locally
    }
}

async fn run_ssh_session(
    host: HostProfile,
    route: SshRoute,
    sink: TerminalSink,
    events: Sender<SshUiEvent>,
    rx: Arc<CommandQueue>,
    mut control_rx: mpsc::UnboundedReceiver<SshControlRequest>,
    telemetry_active: watch::Receiver<bool>,
    clean_exit: Arc<AtomicBool>,
) {
    let jumps = &route.0;
    let relay_commands: Vec<String> = relay_command_lines(&host.jump_relay_command)
        .map(str::to_owned)
        .collect();
    let use_relay = !jumps.is_empty() && !relay_commands.is_empty();

    let (session, jump_endpoint) = if use_relay {
        let config = client_config();
        match connect_jump_chain(jumps, &host.identity_file, &config, &events).await {
            Ok(Some((session, endpoint))) => (session, Some(endpoint)),
            Ok(None) => {
                let _ = events
                    .send(SshUiEvent::Error("No jump host configured for relay.".into()))
                    .await;
                sink.exited(ExitReport::new(None));
                return;
            }
            Err(error) => {
                let _ = events.send(SshUiEvent::Error(error)).await;
                sink.exited(ExitReport::new(None));
                return;
            }
        }
    } else {
        match connect_target_through(&host, jumps, &events, None).await {
            Ok(session) => (session, None),
            Err(error) => {
                let _ = events.send(SshUiEvent::Error(error)).await;
                sink.exited(ExitReport::new(None));
                return;
            }
        }
    };

    let mut channel = match session.channel_open_session().await {
        Ok(channel) => channel,
        Err(error) => {
            let _ = events
                .send(SshUiEvent::Error(format!("Could not open SSH channel: {error}")))
                .await;
            sink.exited(ExitReport::new(None));
            return;
        }
    };

    let size = sink.size();
    if let Err(error) = channel
        .request_pty(
            true,
            "xterm-256color",
            u32::try_from(size.columns.max(1)).unwrap_or(u32::MAX),
            u32::try_from(size.rows.max(1)).unwrap_or(u32::MAX),
            0,
            0,
            &[],
        )
        .await
    {
        let _ = events
            .send(SshUiEvent::Error(format!("PTY request failed: {error}")))
            .await;
        sink.exited(ExitReport::new(None));
        return;
    }

    if let Err(error) = channel.request_shell(true).await {
        let _ = events
            .send(SshUiEvent::Error(format!("Shell request failed: {error}")))
            .await;
        sink.exited(ExitReport::new(None));
        return;
    }

    let mut pending_target_password: Option<(String, Instant)> = None;
    let mut target_tail = String::new();
    let mut relay_ok = false;
    let mut resolved_relay_pw: Option<String> = None;
    let mut relay_target_cmd = String::new();
    let mut relay_target_pw: Option<String> = None;

    if use_relay {
        let jump_ep = jump_endpoint.unwrap_or_default();
        let saved_relay_pw = crate::vault::decrypt_secret(&host.jump_relay_password);
        resolved_relay_pw = saved_relay_pw.clone().filter(|pw| !pw.is_empty());
        let mut saved_pw_used = false;
        relay_ok = true;
        let mut muted_buf = Vec::new();

        match wait_for_initial_shell(&mut channel, &mut muted_buf, &rx).await {
            RelayOutcome::Completed => {}
            RelayOutcome::UserTakeover => {
                relay_ok = false;
            }
            RelayOutcome::Closed(code) => {
                if !muted_buf.is_empty() {
                    sink.output(&muted_buf);
                }
                sink.exited(ExitReport::new(code));
                return;
            }
            RelayOutcome::Terminated => {
                let _ = channel.eof().await;
                let _ = channel.close().await;
                let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                sink.exited(ExitReport::new(None));
                return;
            }
        }

        if relay_ok {
            for cmd in &relay_commands {
                match run_relay_step(
                    cmd,
                    &jump_ep,
                    saved_relay_pw.as_deref(),
                    &mut saved_pw_used,
                    &mut resolved_relay_pw,
                    &mut channel,
                    &mut muted_buf,
                    &events,
                    &rx,
                )
                .await
                {
                    RelayOutcome::Completed => {}
                    RelayOutcome::UserTakeover => {
                        relay_ok = false;
                        break;
                    }
                    RelayOutcome::Closed(code) => {
                        if !muted_buf.is_empty() {
                            sink.output(&muted_buf);
                        }
                        sink.exited(ExitReport::new(code));
                        return;
                    }
                    RelayOutcome::Terminated => {
                        let _ = channel.eof().await;
                        let _ = channel.close().await;
                        let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                        sink.exited(ExitReport::new(None));
                        return;
                    }
                }
            }
        }

        if !relay_ok && !muted_buf.is_empty() {
            // Relay paused or user took over: reveal buffered context so user can interact.
            sink.output(&muted_buf);
        }

        if relay_ok {
            let target_cmd = build_target_ssh_command(&host);
            relay_target_cmd = target_cmd.clone();
            let _ = events
                .send(SshUiEvent::Connecting(host.endpoint()))
                .await;
            let payload = format!("{target_cmd}\r");
            if channel.data_bytes(payload.into_bytes()).await.is_err() {
                sink.exited(ExitReport::new(None));
                return;
            }
            let saved_target_pw = crate::vault::decrypt_secret(&host.password)
                .filter(|pw| !pw.is_empty());
            relay_target_pw = saved_target_pw.clone();
            match wait_for_target_handoff(
                &target_cmd,
                saved_target_pw.as_deref(),
                &mut channel,
                &sink,
                &rx,
            )
            .await
            {
                TargetHandoff::Ready { remaining_pw } => {
                    if let Some(pw) = remaining_pw {
                        pending_target_password =
                            Some((pw, Instant::now() + Duration::from_secs(12)));
                    }
                }
                TargetHandoff::Closed(code) => {
                    sink.exited(ExitReport::new(code));
                    return;
                }
                TargetHandoff::Terminated => {
                    let _ = channel.eof().await;
                    let _ = channel.close().await;
                    let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                    sink.exited(ExitReport::new(None));
                    return;
                }
            }
        }
    }

    let _ = events.send(SshUiEvent::Connected).await;

    // Keep channel writes independent from channel reads. A large PTY paste can
    // fill the remote window while the shell is consuming input, and awaiting
    // the whole payload in the read loop would prevent window updates and
    // remote output from being processed.
    let (mut channel_read, channel_write) = channel.split();
    let (write_tx, mut write_rx) = mpsc::channel::<SshCommand>(8);
    let mut writer_task = tokio::spawn(async move {
        while let Some(command) = write_rx.recv().await {
            let result = match command {
                SshCommand::Data(bytes) => channel_write.data_bytes(bytes).await,
                SshCommand::Resize(size) => channel_write
                    .window_change(
                        u32::try_from(size.columns.max(1)).unwrap_or(u32::MAX),
                        u32::try_from(size.rows.max(1)).unwrap_or(u32::MAX),
                        0,
                        0,
                    )
                    .await,
                SshCommand::Terminate => {
                    let _ = channel_write.eof().await;
                    let _ = channel_write.close().await;
                    break;
                }
            };
            if result.is_err() {
                break;
            }
        }
    });

    let session = Arc::new(session);
    let mut control_task = None;
    let telemetry_task = if !use_relay {
        let ctrl_session = Arc::clone(&session);
        control_task = Some(tokio::spawn(async move {
            while let Some(req) = control_rx.recv().await {
                match req {
                    SshControlRequest::DockerLogs(log_req) => {
                        let s = Arc::clone(&ctrl_session);
                        tokio::spawn(async move {
                            let res = exec_docker_logs(
                                &s,
                                &log_req.container,
                                log_req.tail,
                                log_req.timestamps,
                            )
                            .await;
                            let _ = log_req.reply.send(res);
                        });
                    }
                    SshControlRequest::DockerLogsStream(stream_req) => {
                        let s = Arc::clone(&ctrl_session);
                        tokio::spawn(async move {
                            stream_docker_logs(
                                &s,
                                &stream_req.container,
                                stream_req.tail,
                                stream_req.timestamps,
                                stream_req.events,
                            )
                            .await;
                        });
                    }
                    SshControlRequest::ExecCommand(exec_req) => {
                        let s = Arc::clone(&ctrl_session);
                        tokio::spawn(async move {
                            let res = exec_remote_command(&s, &exec_req.command).await;
                            let _ = exec_req.reply.send(res);
                        });
                    }
                    SshControlRequest::UploadBytes(up_req) => {
                        let s = Arc::clone(&ctrl_session);
                        tokio::spawn(async move {
                            let res = upload_remote_bytes(&s, &up_req.remote_path, &up_req.data).await;
                            let _ = up_req.reply.send(res);
                        });
                    }
                    SshControlRequest::OpenSftp(reply) => {
                        if !reply.is_closed() {
                            let session = Arc::clone(&ctrl_session);
                            tokio::spawn(async move {
                                let _ = reply.send(open_sftp_session(&session).await);
                            });
                        }
                    }
                }
            }
        }));
        let tele_session = Arc::clone(&session);
        let tele_events = events.clone();
        Some(tokio::spawn(async move {
            poll_telemetry_loop(tele_session, tele_events, telemetry_active).await;
        }))
    } else if relay_ok && !relay_target_cmd.is_empty() {
        let tele_session = Arc::clone(&session);
        let tele_events = events.clone();
        Some(tokio::spawn(async move {
            poll_relay_telemetry_loop(
                tele_session,
                relay_commands,
                resolved_relay_pw,
                relay_target_cmd,
                relay_target_pw,
                tele_events,
                control_rx,
                telemetry_active,
            )
            .await;
        }))
    } else {
        control_task = Some(tokio::spawn(async move {
            while let Some(req) = control_rx.recv().await {
                match req {
                    SshControlRequest::DockerLogs(log_req) => {
                        let _ = log_req.reply.send(Err(
                            "Docker logs are unavailable on this relay session.".to_owned(),
                        ));
                    }
                    SshControlRequest::DockerLogsStream(stream_req) => {
                        let _ = stream_req.events.send(Err(
                            "Docker logs are unavailable on this relay session.".to_owned(),
                        ));
                    }
                    SshControlRequest::ExecCommand(exec_req) => {
                        let _ = exec_req.reply.send(Err(
                            "Remote command execution is unavailable on this relay session."
                                .to_owned(),
                        ));
                    }
                    SshControlRequest::UploadBytes(up_req) => {
                        let _ = up_req.reply.send(Err(
                            "Remote file upload is unavailable on this relay session.".to_owned(),
                        ));
                    }
                    SshControlRequest::OpenSftp(reply) => {
                        let _ = reply.send(Err("SFTP is unavailable on relay sessions.".to_owned()));
                    }
                }
            }
        }));
        None
    };

    let mut exit_tracker = ChannelExitTracker::default();
    let mut writer_done = false;
    let mut close_deadline: Option<tokio::time::Instant> = None;
    let arm_close_deadline = |deadline: &mut Option<tokio::time::Instant>| {
        deadline.get_or_insert_with(|| tokio::time::Instant::now() + Duration::from_millis(250));
    };
    loop {
        tokio::select! {
            _ = async {
                match close_deadline {
                    Some(deadline) => tokio::time::sleep_until(deadline).await,
                    None => std::future::pending().await,
                }
            } => {
                break;
            }
            result = &mut writer_task, if !writer_done => {
                let _ = result;
                writer_done = true;
                arm_close_deadline(&mut close_deadline);
            }
            cmd = rx.recv() => {
                match cmd {
                    Some(SshCommand::Data(bytes)) => {
                        pending_target_password = None;
                        if write_tx.send(SshCommand::Data(bytes)).await.is_err() {
                            writer_done = true;
                            arm_close_deadline(&mut close_deadline);
                        }
                    }
                    Some(SshCommand::Resize(size)) => {
                        if write_tx.send(SshCommand::Resize(size)).await.is_err() {
                            writer_done = true;
                            arm_close_deadline(&mut close_deadline);
                        }
                    }
                    Some(SshCommand::Terminate) | None => {
                        exit_tracker.mark_terminated();
                        if let Some(task) = telemetry_task.as_ref() {
                            task.abort();
                        }
                        if let Some(task) = control_task.as_ref() {
                            task.abort();
                        }
                        let _ = write_tx.try_send(SshCommand::Terminate);
                        let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                        break;
                    }
                }
            }
            msg = channel_read.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) |
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        sink.output(&data);
                        if let Some((pw, deadline)) = pending_target_password.take() {
                            if Instant::now() <= deadline {
                                append_tail(&mut target_tail, &strip_ansi(&data), 2048);
                                if is_password_prompt(&target_tail) {
                                    let payload = format!("{pw}\r");
                                    if write_tx
                                        .send(SshCommand::Data(payload.into_bytes()))
                                        .await
                                        .is_err()
                                    {
                                        writer_done = true;
                                        arm_close_deadline(&mut close_deadline);
                                    }
                                    target_tail.clear();
                                } else {
                                    pending_target_password = Some((pw, deadline));
                                }
                            }
                        }
                    }
                    other => match exit_tracker.on_channel_msg(other.as_ref()) {
                        ChannelLoopStep::Continue => {}
                        ChannelLoopStep::WaitForClose => arm_close_deadline(&mut close_deadline),
                        ChannelLoopStep::Break => break,
                    }
                }
            }
        }
    }

    if let Some(task) = telemetry_task {
        task.abort();
    }
    if let Some(task) = control_task {
        task.abort();
    }
    writer_task.abort();
    if exit_tracker.is_clean_remote_exit() {
        clean_exit.store(true, Ordering::Release);
    }
    sink.exited(ExitReport::new(exit_tracker.exit_code));
}

const TELEMETRY_FAST_PROBE_CMD: &str = "L=$(cut -d' ' -f1-3 /proc/loadavg 2>/dev/null); \
    M=$(free -m 2>/dev/null | awk 'NR==2 {print $3, $2}'); \
    D=$(df -h / 2>/dev/null | awk 'NR==2 {print $5, $3}'); \
    U=$(uptime -p 2>/dev/null | sed 's/^up //'); \
    C=$(awk '/^cpu / {u=$2+$4; t=u+$5; if(t>0) printf \"%d\", (u*100)/t}' /proc/stat 2>/dev/null); \
    printf '%s|%s|%s|%s|%s\\n' \"$C\" \"$M\" \"$D\" \"$L\" \"$U\"";

const TELEMETRY_PROBE_CMD: &str = "L=$(cut -d' ' -f1-3 /proc/loadavg 2>/dev/null); \
    M=$(free -m 2>/dev/null | awk 'NR==2 {print $3, $2}'); \
    D=$(df -h / 2>/dev/null | awk 'NR==2 {print $5, $3}'); \
    U=$(uptime -p 2>/dev/null | sed 's/^up //'); \
    C=$(awk '/^cpu / {u=$2+$4; t=u+$5; if(t>0) printf \"%d\", (u*100)/t}' /proc/stat 2>/dev/null); \
    printf '%s|%s|%s|%s|%s\\n' \"$C\" \"$M\" \"$D\" \"$L\" \"$U\"; \
    DK=''; \
    if command -v docker >/dev/null 2>&1; then \
      if docker ps >/dev/null 2>&1; then DK='docker'; \
      elif sudo -n docker ps >/dev/null 2>&1; then DK='sudo -n docker'; fi; \
    fi; \
    if [ -n \"$DK\" ]; then \
      echo '===DOCKER_PS==='; \
      $DK ps -a --format '{{.Names}}\\t{{.Image}}\\t{{.Status}}\\t{{.State}}\\t{{.Ports}}' 2>/dev/null | head -n 30; \
      echo '===DOCKER_STATS==='; \
      $DK stats --no-stream --format '{{.Name}}\\t{{.CPUPerc}}\\t{{.MemUsage}}\\t{{.MemPerc}}' 2>/dev/null | head -n 30; \
    fi";

const TELEMETRY_FRAME_BEGIN: &str = "__BWK_TELE_B__";
const TELEMETRY_FRAME_END: &str = "__BWK_TELE_E__";
const DOCKER_LOG_FRAME_BEGIN: &str = "__BWK_LOG_B__";
const DOCKER_LOG_FRAME_END: &str = "__BWK_LOG_E__";
const MAX_DOCKER_LOG_BYTES: usize = 512 * 1024;

fn build_docker_logs_cmd(container: &str, tail: usize, timestamps: bool) -> String {
    let quoted = shell_words::quote(container);
    let ts_flag = if timestamps { " --timestamps" } else { "" };
    format!(
        "DK=''; \
        if command -v docker >/dev/null 2>&1; then \
          if docker ps >/dev/null 2>&1; then DK='docker'; \
          elif sudo -n docker ps >/dev/null 2>&1; then DK='sudo -n docker'; fi; \
        fi; \
        if [ -z \"$DK\" ]; then \
          echo 'Docker is not available or permission denied.'; \
        else \
          $DK logs --tail {tail}{ts_flag} -- {quoted} 2>&1; \
        fi"
    )
}

async fn exec_docker_logs(
    session: &client::Handle<ClientHandler>,
    container: &str,
    tail: usize,
    timestamps: bool,
) -> Result<String, String> {
    let mut ch = session
        .channel_open_session()
        .await
        .map_err(|e| format!("Failed to open SSH channel: {e}"))?;
    let cmd = build_docker_logs_cmd(container, tail, timestamps);
    ch.exec(true, cmd)
        .await
        .map_err(|e| format!("Failed to execute docker logs: {e}"))?;

    let mut out = Vec::with_capacity(16384);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                return Err("Timed out fetching Docker logs.".to_owned());
            }
            msg = ch.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        if out.len() < MAX_DOCKER_LOG_BYTES {
                            let remaining = MAX_DOCKER_LOG_BYTES - out.len();
                            out.extend_from_slice(&data[..data.len().min(remaining)]);
                        }
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => break,
                    _ => {}
                }
            }
        }
    }
    Ok(strip_ansi(&out).into_owned())
}

const DOCKER_LOG_STREAM_END: &str = "__BWK_STREAM_E__";

fn build_docker_logs_follow_cmd(container: &str, tail: usize, timestamps: bool) -> String {
    let quoted = shell_words::quote(container);
    let ts_flag = if timestamps { " --timestamps" } else { "" };
    format!(
        "DK=''; \
        if command -v docker >/dev/null 2>&1; then \
          if docker ps >/dev/null 2>&1; then DK='docker'; \
          elif sudo -n docker ps >/dev/null 2>&1; then DK='sudo -n docker'; fi; \
        fi; \
        if [ -z \"$DK\" ]; then \
          printf '\\n{DOCKER_LOG_STREAM_END}127\\n'; \
        else \
          $DK logs --follow --tail {tail}{ts_flag} -- {quoted} 2>&1; \
          printf '\\n{DOCKER_LOG_STREAM_END}%s\\n' \"$?\"; \
        fi"
    )
}

/// Incrementally turns raw SSH bytes into clean log text.
///
/// Holds back bytes that would be misinterpreted across chunk boundaries:
/// incomplete UTF-8 sequences, unterminated ANSI escapes, and (for relay
/// shells) text before the begin marker or a partial end marker.
struct LogStreamAssembler {
    pending: Vec<u8>,
    buf: String,
    started: bool,
    finished: bool,
    end_code: Option<i64>,
}

impl LogStreamAssembler {
    fn new(needs_begin: bool) -> Self {
        Self {
            pending: Vec::new(),
            buf: String::new(),
            started: !needs_begin,
            finished: false,
            end_code: None,
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        let mut all = std::mem::take(&mut self.pending);
        all.extend_from_slice(bytes);
        let (text, held) = split_incomplete_utf8(&all);
        self.pending = all[all.len() - held..].to_vec();
        let owned = text.into_owned();
        let (complete, tail) = split_incomplete_escape(&owned);
        if let Some(tail) = tail {
            self.pending.extend_from_slice(tail.as_bytes());
        }
        self.buf.push_str(&strip_ansi(complete.as_bytes()));
    }

    /// Returns cleaned text ready to emit, or `None` when nothing new can be
    /// emitted yet. After the end marker is consumed, always returns `None`;
    /// the exit code is read with [`Self::take_end_code`].
    fn drain(&mut self) -> Option<String> {
        if self.finished {
            return None;
        }
        if !self.started {
            match self.buf.find(DOCKER_LOG_FRAME_BEGIN) {
                Some(idx) => {
                    self.started = true;
                    self.buf.drain(..idx + DOCKER_LOG_FRAME_BEGIN.len());
                    let trim = self.buf.len()
                        - self.buf.trim_start_matches(['\r', '\n']).len();
                    self.buf.drain(..trim);
                }
                None => {
                    // Nothing can be emitted before the begin marker; keep a
                    // suffix in case the marker spans chunks.
                    let keep = marker_prefix_len(&self.buf, DOCKER_LOG_FRAME_BEGIN) + 2;
                    let start = snap_char_boundary(
                        &self.buf,
                        self.buf.len().saturating_sub(keep),
                    );
                    self.buf.drain(..start);
                    return None;
                }
            }
        }
        if let Some(idx) = self.buf.find(DOCKER_LOG_STREAM_END) {
            let emitted = self.buf[..idx].to_owned();
            // Keep whatever follows the marker (possibly just "__", with the
            // digits still in flight) so the exit code can be parsed later.
            let after = self.buf[idx + DOCKER_LOG_STREAM_END.len()..].to_owned();
            self.finished = true;
            self.buf = after;
            return Some(emitted);
        }
        // Hold back a suffix that could be the start of the end marker.
        let hold = marker_prefix_len(&self.buf, DOCKER_LOG_STREAM_END);
        let safe_end = snap_char_boundary(&self.buf, self.buf.len() - hold);
        let emitted = self.buf[..safe_end].to_owned();
        self.buf.drain(..safe_end);
        (!emitted.is_empty()).then_some(emitted)
    }

    /// Emits everything left, without holding back a possible partial marker.
    fn flush(&mut self) -> Option<String> {
        if self.finished {
            return None;
        }
        if let Some(idx) = self.buf.find(DOCKER_LOG_STREAM_END) {
            let emitted = self.buf[..idx].to_owned();
            let after = self.buf[idx + DOCKER_LOG_STREAM_END.len()..].to_owned();
            self.finished = true;
            self.buf = after;
            return (!emitted.is_empty()).then_some(emitted);
        }
        self.finished = true;
        let rest = std::mem::take(&mut self.buf);
        (!rest.is_empty()).then_some(rest)
    }

    /// Parses (once) the exit code that followed the end marker.
    fn take_end_code(&mut self) -> Option<i64> {
        if self.end_code.is_none() && self.finished {
            let digits: String = self
                .buf
                .trim_start_matches(['\r', '\n'])
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            self.end_code = digits.parse().ok();
        }
        self.end_code
    }
}

fn marker_prefix_len(buf: &str, marker: &str) -> usize {
    let max = marker.len().min(buf.len());
    let bytes = buf.as_bytes();
    (1..=max)
        .rev()
        .find(|len| marker.as_bytes().starts_with(&bytes[bytes.len() - len..]))
        .unwrap_or(0)
}

/// Snaps a byte index forward to the next char boundary of `buf`.
fn snap_char_boundary(buf: &str, mut idx: usize) -> usize {
    while idx < buf.len() && !buf.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

/// Splits a trailing UTF-8 sequence that is missing continuation bytes.
/// Returns the decodable prefix and how many trailing bytes were held back.
fn split_incomplete_utf8(bytes: &[u8]) -> (Cow<'_, str>, usize) {
    let mut held = 0usize;
    for i in 1..=bytes.len().min(4) {
        let b = bytes[bytes.len() - i];
        if b & 0xC0 == 0x80 {
            continue;
        }
        let expected = if b & 0xE0 == 0xC0 {
            2
        } else if b & 0xF0 == 0xE0 {
            3
        } else if b & 0xF8 == 0xF0 {
            4
        } else {
            1
        };
        held = if expected > i { i } else { 0 };
        break;
    }
    let split = bytes.len() - held;
    (String::from_utf8_lossy(&bytes[..split]), held)
}

/// Splits a trailing ANSI escape sequence that has not been terminated yet.
fn split_incomplete_escape(text: &str) -> (&str, Option<&str>) {
    let Some(pos) = text.rfind('\x1b') else {
        return (text, None);
    };
    let rest = &text[pos..];
    let terminated = match rest.as_bytes().get(1) {
        Some(b'[') => rest
            .as_bytes()[2..]
            .iter()
            .any(|b| (0x40..=0x7e).contains(b)),
        Some(b']') => {
            rest.as_bytes()[2..].contains(&0x07) || rest.contains("\x1b\\")
        }
        _ => true,
    };
    if terminated {
        (text, None)
    } else {
        (&text[..pos], Some(rest))
    }
}

async fn stream_docker_logs(
    session: &client::Handle<ClientHandler>,
    container: &str,
    tail: usize,
    timestamps: bool,
    events: mpsc::UnboundedSender<Result<String, String>>,
) {
    let Ok(ch) = session.channel_open_session().await else {
        let _ = events.send(Err("Failed to open SSH channel.".to_owned()));
        return;
    };
    let cmd = build_docker_logs_follow_cmd(container, tail, timestamps);
    if ch.exec(true, cmd).await.is_err() {
        let _ = events.send(Err("Failed to execute docker logs.".to_owned()));
        return;
    }
    stream_docker_logs_channel(ch, LogStreamAssembler::new(false), events).await;
}

#[allow(clippy::too_many_arguments)]
async fn stream_relay_docker_logs(
    session: Arc<client::Handle<ClientHandler>>,
    relay_commands: Vec<String>,
    relay_password: Option<String>,
    target_cmd: String,
    target_password: Option<String>,
    container: &str,
    tail: usize,
    timestamps: bool,
    events: mpsc::UnboundedSender<Result<String, String>>,
) {
    let Ok(ch) = open_relay_target_shell(
        &session,
        &relay_commands,
        relay_password.as_deref(),
        &target_cmd,
        target_password.as_deref(),
    )
    .await
    else {
        let _ = events.send(Err("Failed to open the relay target shell.".to_owned()));
        return;
    };
    let command = build_docker_logs_follow_cmd(container, tail, timestamps);
    let framed = format!("printf '{}\\n'; {command}", DOCKER_LOG_FRAME_BEGIN);
    if ch.data_bytes(framed.into_bytes()).await.is_err() {
        let _ = events.send(Err("Failed to start docker logs on the relay target.".to_owned()));
        return;
    }
    stream_docker_logs_channel(ch, LogStreamAssembler::new(true), events).await;
}

async fn stream_docker_logs_channel(
    mut ch: russh::Channel<russh::client::Msg>,
    mut assembler: LogStreamAssembler,
    events: mpsc::UnboundedSender<Result<String, String>>,
) {
    let report_end = |assembler: &mut LogStreamAssembler,
                      events: &mpsc::UnboundedSender<Result<String, String>>| {
        match assembler.take_end_code() {
            None | Some(0) => {}
            Some(127) => {
                let _ =
                    events.send(Err("Docker is not available or permission denied.".to_owned()));
            }
            Some(code) => {
                let _ = events.send(Err(format!("Docker logs exited with code {code}.")));
            }
        }
    };
    loop {
        tokio::select! {
            biased;
            // The UI stopped following: tear the command down.
            _ = events.closed() => {
                let _ = ch.close().await;
                return;
            }
            msg = ch.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data })
                    | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        assembler.feed(&data);
                        while let Some(text) = assembler.drain() {
                            if events.send(Ok(text)).is_err() {
                                let _ = ch.close().await;
                                return;
                            }
                        }
                        if assembler.finished {
                            report_end(&mut assembler, &events);
                            return;
                        }
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        if let Some(text) = assembler.flush()
                            && events.send(Ok(text)).is_err()
                        {
                            return;
                        }
                        report_end(&mut assembler, &events);
                        // Channel ended without the exit marker (connection
                        // dropped, or the command was killed): end quietly so
                        // the UI can reconnect.
                        return;
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn exec_remote_command(
    session: &client::Handle<ClientHandler>,
    command: &str,
) -> Result<String, String> {
    const MAX_EXEC_OUTPUT_BYTES: usize = 512 * 1024;
    let mut ch = session
        .channel_open_session()
        .await
        .map_err(|e| format!("Failed to open SSH channel: {e}"))?;
    ch.exec(true, command)
        .await
        .map_err(|e| format!("Failed to execute remote command: {e}"))?;

    let mut out = Vec::with_capacity(16384);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                return Err("Timed out running remote command.".to_owned());
            }
            msg = ch.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        if out.len() < MAX_EXEC_OUTPUT_BYTES {
                            let remaining = MAX_EXEC_OUTPUT_BYTES - out.len();
                            out.extend_from_slice(&data[..data.len().min(remaining)]);
                        }
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => break,
                    _ => {}
                }
            }
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

pub(crate) async fn open_sftp_session(
    session: &client::Handle<ClientHandler>,
) -> Result<SftpSession, String> {
    let channel = session
        .channel_open_session()
        .await
        .map_err(|err| format!("Open channel failed: {err}"))?;
    if let Err(err) = channel.request_subsystem(true, "sftp").await {
        let _ = channel.close().await;
        return Err(format!("SFTP subsystem failed: {err}"));
    }

    SftpSession::new(channel.into_stream())
        .await
        .map_err(|err| format!("SFTP init failed: {err}"))
}

async fn upload_remote_bytes(
    session: &client::Handle<ClientHandler>,
    remote_path: &str,
    data: &[u8],
) -> Result<String, String> {
    let mut ch = session
        .channel_open_session()
        .await
        .map_err(|e| format!("Failed to open SSH channel for upload: {e}"))?;
    let parent = remote_path
        .rsplit_once('/')
        .map(|(dir, _)| if dir.is_empty() { "/" } else { dir })
        .unwrap_or("/tmp");
    let cmd = format!(
        "mkdir -p -- {} && cat > {}",
        shell_words::quote(parent),
        shell_words::quote(remote_path),
    );
    ch.exec(true, cmd)
        .await
        .map_err(|e| format!("Failed to start remote upload: {e}"))?;

    for chunk in data.chunks(32 * 1024) {
        ch.data(chunk)
            .await
            .map_err(|e| format!("Failed writing upload payload: {e}"))?;
    }
    ch.eof()
        .await
        .map_err(|e| format!("Failed finalizing upload: {e}"))?;

    let mut exit_status: Option<u32> = None;
    let mut err_buf = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                return Err("Timed out uploading file over SSH.".to_owned());
            }
            msg = ch.wait() => {
                match msg {
                    Some(ChannelMsg::ExitStatus { exit_status: code }) => {
                        exit_status = Some(code);
                    }
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        if err_buf.len() < 4096 {
                            err_buf.extend_from_slice(&data);
                        }
                    }
                    Some(ChannelMsg::Close) | None => break,
                    _ => {}
                }
            }
        }
    }

    if exit_status.unwrap_or(0) != 0 {
        let msg = String::from_utf8_lossy(&err_buf).trim().to_owned();
        return Err(if msg.is_empty() {
            format!("Remote upload failed with exit code {}", exit_status.unwrap_or(1))
        } else {
            msg
        });
    }
    Ok(remote_path.to_owned())
}

async fn next_telemetry_probe(
    visible: &mut watch::Receiver<bool>,
    cadence: &mut tokio::time::Interval,
) -> bool {
    while visible.wait_for(|active| *active).await.is_ok() {
        tokio::select! {
            biased;
            changed = visible.changed() => {
                if changed.is_err() {
                    return false;
                }
            }
            _ = cadence.tick() => {
                if *visible.borrow() {
                    return true;
                }
            }
        }
    }
    false
}

async fn poll_telemetry_loop(
    session: Arc<client::Handle<ClientHandler>>,
    events: Sender<SshUiEvent>,
    mut telemetry_active: watch::Receiver<bool>,
) {
    const MAX_PROBE_BYTES: usize = 16384;
    const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
    let cadence = Duration::from_secs(6);
    let mut interval = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(1),
        cadence,
    );
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut out = Vec::new();
    let mut tick: u64 = 0;
    let mut cached_containers: Vec<DockerContainer> = Vec::new();
    while next_telemetry_probe(&mut telemetry_active, &mut interval).await {
        let include_docker = tick.is_multiple_of(3);
        tick = tick.wrapping_add(1);
        let probe_cmd = if include_docker {
            TELEMETRY_PROBE_CMD
        } else {
            TELEMETRY_FAST_PROBE_CMD
        };
        let started = Instant::now();
        let Ok(mut ch) = session.channel_open_session().await else {
            break;
        };
        if ch.exec(true, probe_cmd).await.is_err() {
            break;
        }
        out.clear();
        let read_res = tokio::time::timeout(PROBE_TIMEOUT, async {
            while let Some(msg) = ch.wait().await {
                match msg {
                    ChannelMsg::Data { data } => {
                        if out.len() < MAX_PROBE_BYTES {
                            let remaining = MAX_PROBE_BYTES - out.len();
                            out.extend_from_slice(&data[..data.len().min(remaining)]);
                        }
                    }
                    ChannelMsg::Eof | ChannelMsg::Close => break,
                    _ => {}
                }
            }
        })
        .await;
        if read_res.is_err() {
            let _ = ch.close().await;
            continue;
        }
        let latency_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        if let Ok(text) = std::str::from_utf8(&out)
            && let Some(mut tele) = parse_telemetry(text.trim(), latency_ms)
        {
            if include_docker {
                cached_containers = tele.containers.clone();
            } else {
                tele.containers = cached_containers.clone();
            }
            if events.send(SshUiEvent::Telemetry(tele)).await.is_err() {
                break;
            }
        }
    }
}

async fn run_framed_relay_cmd(
    ch: &mut russh::Channel<russh::client::Msg>,
    cmd: &str,
    begin_marker: &str,
    end_marker: &str,
    max_bytes: usize,
    timeout: Duration,
) -> Result<Option<String>, ()> {
    let framed = format!("printf '{begin_marker}\\n'; {cmd}; printf '{end_marker}\\n'\r");
    if ch.data_bytes(framed.into_bytes()).await.is_err() {
        return Err(());
    }
    let mut text_buf = String::with_capacity(max_bytes.min(16384));
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Ok(None);
        }
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                return Ok(None);
            }
            msg = ch.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        append_tail(&mut text_buf, &strip_ansi(&data), max_bytes);
                        if let Some(payload) = extract_framed_block(&text_buf, begin_marker, end_marker) {
                            return Ok(Some(payload.to_owned()));
                        }
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        return Err(());
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn open_relay_target_shell(
    session: &client::Handle<ClientHandler>,
    relay_commands: &[String],
    relay_password: Option<&str>,
    target_cmd: &str,
    target_password: Option<&str>,
) -> Result<russh::Channel<russh::client::Msg>, String> {
    let mut ch = session
        .channel_open_session()
        .await
        .map_err(|error| format!("Failed to open relay SSH channel: {error}"))?;
    ch.request_pty(true, "dumb", 200, 40, 0, 0, &[])
        .await
        .map_err(|error| format!("Failed to request relay PTY: {error}"))?;
    ch.request_shell(true)
        .await
        .map_err(|error| format!("Failed to open relay shell: {error}"))?;

    wait_headless_prompt_result(&mut ch, None, None, Duration::from_secs(5))
        .await
        .map_err(|reason| format!("Relay shell did not become ready: {reason}"))?;
    for command in relay_commands {
        let line = format!("{command}\r");
        ch.data_bytes(line.into_bytes())
            .await
            .map_err(|error| format!("Failed to run relay command: {error}"))?;
        wait_headless_prompt_result(
            &mut ch,
            Some(command),
            relay_password,
            Duration::from_secs(10),
        )
        .await
        .map_err(|reason| format!("Relay command '{command}' failed: {reason}"))?;
    }

    let line = format!("{target_cmd}\r");
    ch.data_bytes(line.into_bytes())
        .await
        .map_err(|error| format!("Failed to connect to target host: {error}"))?;
    wait_headless_prompt_result(
        &mut ch,
        Some(target_cmd),
        target_password,
        Duration::from_secs(12),
    )
    .await
    .map_err(|reason| format!("Target shell did not become ready through the relay: {reason}"))?;

    let _ = ch.data_bytes(b"stty -echo 2>/dev/null\r".to_vec()).await;
    drain_headless_briefly(&mut ch, Duration::from_millis(250)).await;
    Ok(ch)
}

enum RelayExecError {
    ChannelClosed,
    Message(String),
}

impl RelayExecError {
    fn into_message(self) -> String {
        match self {
            Self::ChannelClosed => "Relay SSH channel closed unexpectedly.".to_owned(),
            Self::Message(msg) => msg,
        }
    }
}

struct RelayFrameParser {
    begin_marker: String,
    end_prefix: String,
    max_bytes: usize,
    started: bool,
    pending_line: String,
    body: String,
    truncated: bool,
}

impl RelayFrameParser {
    fn new(nonce: &str, max_bytes: usize) -> Self {
        Self {
            begin_marker: format!("__PORTUS_BEGIN_{nonce}__"),
            end_prefix: format!("__PORTUS_END_{nonce}__:"),
            max_bytes,
            started: false,
            pending_line: String::new(),
            body: String::with_capacity(max_bytes.min(16384)),
            truncated: false,
        }
    }

    fn push(&mut self, chunk: &str) -> Option<RelayExecOutput> {
        self.pending_line.push_str(chunk);
        while let Some(nl_idx) = self.pending_line.find('\n') {
            let line = self.pending_line[..nl_idx]
                .strip_suffix('\r')
                .unwrap_or(&self.pending_line[..nl_idx])
                .to_owned();
            self.pending_line.drain(..=nl_idx);

            if !self.started {
                let trimmed = line.trim();
                if trimmed == self.begin_marker || trimmed.ends_with(&self.begin_marker) {
                    self.started = true;
                }
                continue;
            }

            if let Some(rc_str) = line.trim().strip_prefix(&self.end_prefix) {
                let exit_code = rc_str.trim().parse::<u32>().ok();
                let mut output = std::mem::take(&mut self.body);
                if !self.truncated && output.ends_with('\n') {
                    output.pop();
                }
                return Some(RelayExecOutput { exit_code, output });
            }

            self.append_body_line(&line);
        }

        // Bound pending_line if a remote command prints a massive line without newlines.
        if !self.started {
            if self.pending_line.len() > 8192 {
                let mut cut = self.pending_line.len() - 4096;
                while cut < self.pending_line.len() && !self.pending_line.is_char_boundary(cut) {
                    cut += 1;
                }
                self.pending_line.drain(..cut);
            }
        } else if self.pending_line.len() > 8192
            && !self.pending_line.trim_start().starts_with(&self.end_prefix)
            && !self.end_prefix.starts_with(self.pending_line.trim_start())
        {
            let flushed = std::mem::take(&mut self.pending_line);
            self.append_body_fragment(&flushed);
        }

        None
    }

    fn append_body_line(&mut self, line: &str) {
        if self.truncated {
            return;
        }
        self.append_body_fragment(line);
        if !self.truncated {
            if self.body.len() < self.max_bytes {
                self.body.push('\n');
            } else {
                self.truncated = true;
            }
        }
    }

    fn append_body_fragment(&mut self, fragment: &str) {
        if self.truncated || fragment.is_empty() {
            return;
        }
        let remaining = self.max_bytes.saturating_sub(self.body.len());
        if remaining == 0 {
            self.truncated = true;
            return;
        }
        if fragment.len() <= remaining {
            self.body.push_str(fragment);
        } else {
            let mut end = remaining;
            while end > 0 && !fragment.is_char_boundary(end) {
                end -= 1;
            }
            self.body.push_str(&fragment[..end]);
            self.truncated = true;
        }
    }
}

fn gen_relay_nonce() -> String {
    let mut bytes = [0u8; 8];
    rand::rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

const MAX_RELAY_WRITE_BYTES: usize = 2 * 1024 * 1024;

fn build_relay_exec_payload(command: &str, nonce: &str) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(command.as_bytes());
    if b64.len() <= 2048 {
        format!(
            "printf '\\n__PORTUS_BEGIN_%s__\\n' '{nonce}'; ( eval \"$(printf '%s' '{b64}' | (base64 -d 2>/dev/null || base64 -D 2>/dev/null))\" ) </dev/null 2>&1; __portus_rc=$?; printf '\\n__PORTUS_END_%s__:%d\\n' '{nonce}' \"$__portus_rc\"\r"
        )
    } else {
        let eof = format!("__PORTUS_EOF_{nonce}__");
        let mut wrapped = String::with_capacity(b64.len() + b64.len() / 76 + 16);
        for chunk in b64.as_bytes().chunks(76) {
            if let Ok(line) = std::str::from_utf8(chunk) {
                wrapped.push_str(line);
                wrapped.push('\r');
            }
        }
        format!(
            "__portus_cmd=$( (base64 -d 2>/dev/null || base64 -D 2>/dev/null) <<'{eof}'\r{wrapped}{eof}\r)\rprintf '\\n__PORTUS_BEGIN_%s__\\n' '{nonce}'; ( eval \"$__portus_cmd\" ) </dev/null 2>&1; __portus_rc=$?; unset __portus_cmd; printf '\\n__PORTUS_END_%s__:%d\\n' '{nonce}' \"$__portus_rc\"\r"
        )
    }
}

fn build_relay_list_dir_command(path: &str) -> String {
    let quoted = shell_words::quote(path);
    let script = r#"
if [ ! -e "$p" ]; then echo "No such file or directory: $p" >&2; exit 2; fi
if [ ! -d "$p" ]; then echo "Not a directory: $p" >&2; exit 20; fi
if command -v python3 >/dev/null 2>&1; then
  python3 - "$p" <<'__PORTUS_PY__'
import json, os, stat, sys
p = sys.argv[1]
out = []
for name in sorted(os.listdir(p)):
    full = os.path.join(p, name)
    try:
        st = os.stat(full)
    except OSError:
        st = os.lstat(full)
    out.append({"name": name, "is_dir": stat.S_ISDIR(st.st_mode), "size": st.st_size, "permissions": st.st_mode})
print("JSON:" + json.dumps(out))
__PORTUS_PY__
else
  ls -A -- "$p" | while IFS= read -r name; do
    [ -z "$name" ] && continue
    full="$p/$name"
    is_dir=0
    [ -d "$full" ] && is_dir=1
    meta=$(stat -L -c '%f %s' -- "$full" 2>/dev/null || stat -c '%f %s' -- "$full" 2>/dev/null || stat -L -f '%Xp %z' "$full" 2>/dev/null || stat -f '%Xp %z' "$full" 2>/dev/null || printf 'none 0')
    mode_hex=$(printf '%s' "$meta" | awk '{print $1}')
    size=$(printf '%s' "$meta" | awk '{print $2}')
    [ -z "$size" ] && size=0
    printf 'TSV:%s\t%s\t%s\t%s\n' "$is_dir" "$size" "$mode_hex" "$name"
  done
fi"#;
    format!("p={quoted}{script}")
}

fn parse_relay_dir_listing(raw: &str) -> Result<Vec<RelayDirEntry>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(json_str) = trimmed.strip_prefix("JSON:") {
        let items: Vec<serde_json::Value> = serde_json::from_str(json_str)
            .map_err(|e| format!("Failed to parse relay directory listing: {e}"))?;
        let entries = items
            .into_iter()
            .filter_map(|item| {
                let name = item.get("name")?.as_str()?.to_owned();
                if name == "." || name == ".." {
                    return None;
                }
                let is_dir = item.get("is_dir").and_then(|v| v.as_bool()).unwrap_or(false);
                let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                let permissions = item
                    .get("permissions")
                    .and_then(|v| v.as_u64())
                    .and_then(|v| u32::try_from(v).ok());
                Some(RelayDirEntry {
                    name,
                    is_dir,
                    size,
                    permissions,
                })
            })
            .collect();
        return Ok(entries);
    }

    let mut entries = Vec::new();
    for line in raw.lines() {
        let Some(rest) = line.strip_prefix("TSV:") else {
            continue;
        };
        let mut parts = rest.splitn(4, '\t');
        let Some(is_dir_str) = parts.next() else {
            continue;
        };
        let Some(size_str) = parts.next() else {
            continue;
        };
        let Some(mode_hex) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        if name == "." || name == ".." || name.is_empty() {
            continue;
        }
        let permissions = u32::from_str_radix(mode_hex.trim(), 16).ok();
        entries.push(RelayDirEntry {
            name: name.to_owned(),
            is_dir: is_dir_str.trim() == "1",
            size: size_str.trim().parse::<u64>().unwrap_or(0),
            permissions,
        });
    }
    Ok(entries)
}

fn build_relay_read_file_command(path: &str, max_bytes: usize) -> String {
    let safe_path = if path.starts_with('-') {
        format!("./{path}")
    } else {
        path.to_owned()
    };
    let quoted = shell_words::quote(&safe_path);
    let blocks = max_bytes.div_ceil(8192).max(1);
    format!(
        "p={quoted}\n\
         if [ ! -e \"$p\" ]; then echo \"No such file or directory: $p\" >&2; exit 2; fi\n\
         if [ -d \"$p\" ]; then echo \"Is a directory: $p\" >&2; exit 21; fi\n\
         if [ ! -r \"$p\" ]; then echo \"Permission denied: $p\" >&2; exit 13; fi\n\
         if head -c 0 /dev/null >/dev/null 2>&1; then\n\
           head -c {max_bytes} \"$p\" | base64\n\
         else\n\
           dd if=\"$p\" bs=8192 count={blocks} 2>/dev/null | base64\n\
         fi"
    )
}

fn build_relay_write_file_payload(path: &str, content: &[u8], nonce: &str) -> String {
    let quoted = shell_words::quote(path);
    if content.is_empty() {
        return format!(
            "printf '\\n__PORTUS_BEGIN_%s__\\n' '{nonce}'; ( : > {quoted} ) </dev/null 2>&1; __portus_rc=$?; printf '\\n__PORTUS_END_%s__:%d\\n' '{nonce}' \"$__portus_rc\"\r"
        );
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(content);
    let eof = format!("__PORTUS_WEOF_{nonce}__");
    let mut wrapped = String::with_capacity(b64.len() + b64.len() / 76 + 16);
    for chunk in b64.as_bytes().chunks(76) {
        if let Ok(line) = std::str::from_utf8(chunk) {
            wrapped.push_str(line);
            wrapped.push('\r');
        }
    }
    format!(
        "printf '\\n__PORTUS_BEGIN_%s__\\n' '{nonce}'\r( (base64 -d 2>/dev/null || base64 -D 2>/dev/null) > {quoted} <<'{eof}'\r{wrapped}{eof}\r) 2>&1; __portus_rc=$?; printf '\\n__PORTUS_END_%s__:%d\\n' '{nonce}' \"$__portus_rc\"\r"
    )
}

impl RelaySession {
    async fn open_shell(&self) -> Result<russh::Channel<russh::client::Msg>, String> {
        open_relay_target_shell(
            &self.jump_ssh,
            &self.relay_commands,
            self.relay_password.as_deref(),
            &self.target_cmd,
            self.target_password.as_deref(),
        )
        .await
    }

    pub(crate) async fn exec_command(
        &self,
        command: &str,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<RelayExecOutput, String> {
        self.exec_framed_with(
            |nonce| build_relay_exec_payload(command, nonce),
            max_bytes,
            timeout,
        )
        .await
    }

    pub(crate) async fn list_dir(
        &self,
        path: &str,
        timeout: Duration,
    ) -> Result<Vec<RelayDirEntry>, String> {
        let cmd = build_relay_list_dir_command(path);
        let res = self.exec_command(&cmd, 512 * 1024, timeout).await?;
        if res.exit_code != Some(0) {
            let detail = res.output.trim();
            return Err(if detail.is_empty() {
                format!("sftp_list failed (exit {:?})", res.exit_code)
            } else {
                format!("sftp_list failed: {detail}")
            });
        }
        parse_relay_dir_listing(&res.output)
    }

    pub(crate) async fn read_file(
        &self,
        path: &str,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        let cmd = build_relay_read_file_command(path, max_bytes);
        let b64_budget = (max_bytes * 4 / 3) + (max_bytes / 40) + 4096;
        let res = self.exec_command(&cmd, b64_budget, timeout).await?;
        if res.exit_code != Some(0) {
            let detail = res.output.trim();
            return Err(if detail.is_empty() {
                format!("sftp_read failed (exit {:?})", res.exit_code)
            } else {
                format!("sftp_read failed: {detail}")
            });
        }
        let cleaned: String = res
            .output
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        let mut bytes = base64::engine::general_purpose::STANDARD
            .decode(cleaned.as_bytes())
            .map_err(|e| format!("sftp_read failed to decode remote file payload: {e}"))?;
        if bytes.len() > max_bytes {
            bytes.truncate(max_bytes);
        }
        Ok(bytes)
    }

    pub(crate) async fn write_file(
        &self,
        path: &str,
        content: &[u8],
        timeout: Duration,
    ) -> Result<(), String> {
        if content.len() > MAX_RELAY_WRITE_BYTES {
            return Err(format!(
                "sftp_write failed: payload exceeds {} bytes relay limit",
                MAX_RELAY_WRITE_BYTES
            ));
        }
        let res = self
            .exec_framed_with(
                |nonce| build_relay_write_file_payload(path, content, nonce),
                16 * 1024,
                timeout,
            )
            .await?;
        if res.exit_code != Some(0) {
            let detail = res.output.trim();
            return Err(if detail.is_empty() {
                format!("sftp_write failed (exit {:?})", res.exit_code)
            } else {
                format!("sftp_write failed: {detail}")
            });
        }
        Ok(())
    }

    async fn exec_framed_with(
        &self,
        build_payload: impl Fn(&str) -> String,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<RelayExecOutput, String> {
        let mut guard = self.channel.lock().await;
        let had_existing = guard.is_some();
        if guard.is_none() {
            let ch = self.open_shell().await?;
            *guard = Some(ch);
        }

        match self
            .exec_on_locked(&mut guard, &build_payload, max_bytes, timeout)
            .await
        {
            Ok(output) => Ok(output),
            Err(RelayExecError::ChannelClosed) if had_existing => {
                let ch = self.open_shell().await?;
                *guard = Some(ch);
                self.exec_on_locked(&mut guard, &build_payload, max_bytes, timeout)
                    .await
                    .map_err(RelayExecError::into_message)
            }
            Err(err) => Err(err.into_message()),
        }
    }

    async fn exec_on_locked(
        &self,
        guard: &mut Option<russh::Channel<russh::client::Msg>>,
        build_payload: &impl Fn(&str) -> String,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<RelayExecOutput, RelayExecError> {
        let ch = guard.as_mut().ok_or(RelayExecError::ChannelClosed)?;
        let nonce = gen_relay_nonce();
        let payload = build_payload(&nonce);

        for chunk in payload.as_bytes().chunks(4096) {
            if ch.data_bytes(chunk.to_vec()).await.is_err() {
                if let Some(old) = guard.take() {
                    let _ = old.close().await;
                }
                return Err(RelayExecError::ChannelClosed);
            }
        }

        let mut parser = RelayFrameParser::new(&nonce, max_bytes);
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if tokio::time::Instant::now() >= deadline {
                if let Some(old) = guard.take() {
                    let _ = old.close().await;
                }
                return Err(RelayExecError::Message(format!(
                    "Command timed out after {}s on relay session (channel reset for subsequent commands).",
                    timeout.as_secs()
                )));
            }
            tokio::select! {
                _ = tokio::time::sleep_until(deadline) => {
                    if let Some(old) = guard.take() {
                        let _ = old.close().await;
                    }
                    return Err(RelayExecError::Message(format!(
                        "Command timed out after {}s on relay session (channel reset for subsequent commands).",
                        timeout.as_secs()
                    )));
                }
                msg = ch.wait() => {
                    match msg {
                        Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                            let stripped = strip_ansi(&data);
                            if let Some(result) = parser.push(&stripped) {
                                return Ok(result);
                            }
                        }
                        Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                            let _ = guard.take();
                            return Err(RelayExecError::ChannelClosed);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    pub(crate) async fn disconnect(&self) {
        let mut guard = self.channel.lock().await;
        if let Some(ch) = guard.take() {
            let _ = ch.eof().await;
            let _ = ch.close().await;
        }
        drop(guard);
        let _ = self
            .jump_ssh
            .disconnect(Disconnect::ByApplication, "", "en")
            .await;
    }
}

async fn exec_relay_docker_logs(
    session: Arc<client::Handle<ClientHandler>>,
    relay_commands: Vec<String>,
    relay_password: Option<String>,
    target_cmd: String,
    target_password: Option<String>,
    container: String,
    tail: usize,
    timestamps: bool,
) -> Result<String, String> {
    let mut ch = open_relay_target_shell(
        &session,
        &relay_commands,
        relay_password.as_deref(),
        &target_cmd,
        target_password.as_deref(),
    )
    .await?;
    let command = build_docker_logs_cmd(&container, tail, timestamps);
    match run_framed_relay_cmd(
        &mut ch,
        &command,
        DOCKER_LOG_FRAME_BEGIN,
        DOCKER_LOG_FRAME_END,
        MAX_DOCKER_LOG_BYTES,
        Duration::from_secs(15),
    )
    .await
    {
        Ok(Some(payload)) => {
            let _ = ch.close().await;
            Ok(payload)
        }
        Ok(None) => {
            let _ = ch.close().await;
            Err("Timed out fetching Docker logs.".to_owned())
        }
        Err(()) => Err("Relay SSH channel closed while fetching Docker logs.".to_owned()),
    }
}

async fn poll_relay_telemetry_loop(
    session: Arc<client::Handle<ClientHandler>>,
    relay_commands: Vec<String>,
    relay_password: Option<String>,
    target_cmd: String,
    target_password: Option<String>,
    events: Sender<SshUiEvent>,
    mut control_rx: mpsc::UnboundedReceiver<SshControlRequest>,
    mut telemetry_active: watch::Receiver<bool>,
) {
    let monitor = async {
        if telemetry_active.wait_for(|active| *active).await.is_err() {
            return;
        }
        let Ok(mut ch) = open_relay_target_shell(
            &session,
            &relay_commands,
            relay_password.as_deref(),
            &target_cmd,
            target_password.as_deref(),
        )
        .await
        else {
            return;
        };

        let mut interval = tokio::time::interval(Duration::from_secs(6));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        while next_telemetry_probe(&mut telemetry_active, &mut interval).await {
            let started = Instant::now();
            match run_framed_relay_cmd(
                &mut ch,
                TELEMETRY_PROBE_CMD,
                TELEMETRY_FRAME_BEGIN,
                TELEMETRY_FRAME_END,
                24576,
                Duration::from_secs(10),
            )
            .await
            {
                Ok(Some(payload)) => {
                    let latency_ms =
                        u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
                    if let Some(tele) = parse_telemetry(&payload, latency_ms)
                        && events.send(SshUiEvent::Telemetry(tele)).await.is_err()
                    {
                        break;
                    }
                }
                Ok(None) => {}
                Err(()) => break,
            }
        }
        let _ = ch.close().await;
    };

    let controls = async {
        while let Some(req) = control_rx.recv().await {
            match req {
                SshControlRequest::DockerLogs(log_req) => {
                    let log_session = Arc::clone(&session);
                    let log_relay_commands = relay_commands.clone();
                    let log_relay_password = relay_password.clone();
                    let log_target_cmd = target_cmd.clone();
                    let log_target_password = target_password.clone();
                    tokio::spawn(async move {
                        let result = exec_relay_docker_logs(
                            log_session,
                            log_relay_commands,
                            log_relay_password,
                            log_target_cmd,
                            log_target_password,
                            log_req.container,
                            log_req.tail,
                            log_req.timestamps,
                        )
                        .await;
                        let _ = log_req.reply.send(result);
                    });
                }
                SshControlRequest::DockerLogsStream(stream_req) => {
                    let log_session = Arc::clone(&session);
                    let log_relay_commands = relay_commands.clone();
                    let log_relay_password = relay_password.clone();
                    let log_target_cmd = target_cmd.clone();
                    let log_target_password = target_password.clone();
                    tokio::spawn(async move {
                        stream_relay_docker_logs(
                            log_session,
                            log_relay_commands,
                            log_relay_password,
                            log_target_cmd,
                            log_target_password,
                            &stream_req.container,
                            stream_req.tail,
                            stream_req.timestamps,
                            stream_req.events,
                        )
                        .await;
                    });
                }
                SshControlRequest::ExecCommand(exec_req) => {
                    let _ = exec_req.reply.send(Err(
                        "Remote command execution is unavailable on relay sessions.".to_owned(),
                    ));
                }
                SshControlRequest::UploadBytes(up_req) => {
                    let _ = up_req.reply.send(Err(
                        "Remote file upload is unavailable on relay sessions.".to_owned(),
                    ));
                }
                SshControlRequest::OpenSftp(reply) => {
                    let _ = reply.send(Err("SFTP is unavailable on relay sessions.".to_owned()));
                }
            }
        }
    };
    tokio::join!(monitor, controls);
}

async fn wait_headless_prompt_result(
    ch: &mut russh::Channel<russh::client::Msg>,
    sent_cmd: Option<&str>,
    password: Option<&str>,
    timeout: Duration,
) -> Result<(), String> {
    let mut buf = String::new();
    let mut pw_sent = false;
    let mut saw_output = false;
    let deadline = tokio::time::Instant::now() + timeout;

    loop {
        let effective = match sent_cmd {
            Some(cmd) => strip_echoed_command(&buf, cmd),
            None => buf.as_str(),
        };

        if sent_cmd.is_some() && is_host_key_prompt(effective) {
            return Err(
                "remote host key is not yet trusted on the jump host; connect once in an interactive Portus terminal to trust it, then retry"
                    .to_owned(),
            );
        }

        if is_password_prompt(effective) {
            if pw_sent {
                return Err("authentication failed (saved password was rejected)".to_owned());
            }
            let Some(pw) = password.filter(|p| !p.is_empty()) else {
                return Err(
                    "password prompt encountered, but no saved password is configured".to_owned(),
                );
            };
            pw_sent = true;
            let payload = format!("{pw}\r");
            if ch.data_bytes(payload.into_bytes()).await.is_err() {
                return Err("relay channel closed while sending password".to_owned());
            }
            buf.clear();
            continue;
        }

        if sent_cmd.is_some() && is_relay_auth_failure(effective) {
            return Err(
                "authentication failed (check saved relay/target credentials or key permissions)"
                    .to_owned(),
            );
        }

        if sent_cmd.is_some() && is_ssh_connect_failure(effective) {
            let detail = effective
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && is_ssh_connect_failure(line))
                .unwrap_or("SSH connection failed");
            return Err(detail.to_owned());
        }

        let prompt_ready = is_shell_prompt(effective);
        let idle = if prompt_ready {
            Duration::from_millis(200)
        } else if saw_output && sent_cmd.is_none() {
            Duration::from_millis(900)
        } else {
            timeout
        };
        let sleep_until = (tokio::time::Instant::now() + idle).min(deadline);

        tokio::select! {
            _ = tokio::time::sleep_until(sleep_until) => {
                if prompt_ready || (sent_cmd.is_none() && saw_output) {
                    return Ok(());
                }
                return Err(format!("timed out after {}s waiting for shell prompt", timeout.as_secs()));
            }
            msg = ch.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        saw_output = true;
                        append_tail(&mut buf, &strip_ansi(&data), 4096);
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        return Err("relay SSH channel closed unexpectedly".to_owned());
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn drain_headless_briefly(
    ch: &mut russh::Channel<russh::client::Msg>,
    duration: Duration,
) {
    let deadline = tokio::time::Instant::now() + duration;
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            msg = ch.wait() => {
                if matches!(msg, Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None) {
                    break;
                }
            }
        }
    }
}

fn extract_framed_block<'a>(raw: &'a str, begin_marker: &str, end_marker: &str) -> Option<&'a str> {
    let mut start_offset = None;
    let mut offset = 0;
    for line in raw.split_inclusive('\n') {
        let trimmed = line.trim();
        if start_offset.is_none() {
            if trimmed == begin_marker {
                start_offset = Some(offset + line.len());
            }
        } else if trimmed == end_marker {
            let start = start_offset?;
            if offset >= start {
                return Some(raw[start..offset].trim());
            }
        }
        offset += line.len();
    }
    None
}

#[cfg(test)]
fn extract_framed_telemetry(raw: &str) -> Option<&str> {
    extract_framed_block(raw, TELEMETRY_FRAME_BEGIN, TELEMETRY_FRAME_END)
}

fn parse_telemetry(text: &str, latency_ms: u32) -> Option<ServerTelemetry> {
    let mut lines = text.lines();
    let line = lines.next()?;
    let (cpu, rest) = line.split_once('|')?;
    let (memory, rest) = rest.split_once('|')?;
    let (disk, rest) = rest.split_once('|')?;
    let (load, uptime) = rest.split_once('|')?;

    let cpu_pct = cpu.trim().parse::<u8>().unwrap_or(0).min(100);
    let mut mem_parts = memory.split_whitespace();
    let mem_used_mb = mem_parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mem_total_mb = mem_parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut disk_parts = disk.split_whitespace();
    let disk_pct = disk_parts
        .next()
        .and_then(|s| s.trim_end_matches('%').parse::<u8>().ok())
        .unwrap_or(0)
        .min(100);
    let disk_used = disk_parts.next().unwrap_or("—").to_owned();
    let load_avg = load.trim().to_owned();
    let uptime = uptime.trim().to_owned();
    if mem_total_mb == 0 && load_avg.is_empty() && disk_pct == 0 {
        return None;
    }

    let mut containers = Vec::new();
    let mut stats_by_name = std::collections::HashMap::<String, (f32, String, f32)>::new();
    let mut section = 0u8;
    for raw in lines {
        let trimmed = raw.trim();
        if trimmed == "===DOCKER_PS===" {
            section = 1;
            continue;
        }
        if trimmed == "===DOCKER_STATS===" {
            section = 2;
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if section == 1 {
            let mut cols = raw.split('\t');
            let name = cols.next().unwrap_or("").trim().to_owned();
            if name.is_empty() {
                continue;
            }
            let image = cols.next().unwrap_or("").trim().to_owned();
            let status = cols.next().unwrap_or("").trim().to_owned();
            let state = cols.next().unwrap_or("").trim();
            let ports = cols.next().unwrap_or("").trim().to_owned();
            containers.push(DockerContainer {
                name,
                image,
                status,
                running: state.eq_ignore_ascii_case("running"),
                ports,
                cpu_pct: 0.0,
                mem_used: "—".into(),
                mem_pct: 0.0,
            });
        } else if section == 2 {
            let mut cols = raw.split('\t');
            let name = cols.next().unwrap_or("").trim().to_owned();
            let cpu_str = cols.next().unwrap_or("0%").trim().trim_end_matches('%');
            let mem_usage = cols.next().unwrap_or("—").trim();
            let mem_pct_str = cols.next().unwrap_or("0%").trim().trim_end_matches('%');
            let cpu_val = cpu_str.parse::<f32>().unwrap_or(0.0);
            let mem_used = mem_usage
                .split('/')
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("—")
                .to_owned();
            let mem_pct = mem_pct_str.parse::<f32>().unwrap_or(0.0).clamp(0.0, 100.0);
            if !name.is_empty() {
                stats_by_name.insert(name, (cpu_val, mem_used, mem_pct));
            }
        }
    }

    for c in &mut containers {
        if let Some((cpu_pct, mem_used, mem_pct)) = stats_by_name.get(&c.name) {
            c.cpu_pct = *cpu_pct;
            c.mem_used = mem_used.clone();
            c.mem_pct = *mem_pct;
        }
    }

    Some(ServerTelemetry {
        cpu_pct,
        mem_used_mb,
        mem_total_mb,
        disk_pct,
        disk_used,
        load_avg,
        uptime,
        latency_ms,
        containers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::HostIcon;
    use gpui_terminal::{Terminal, TerminalBuilder};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread;

    #[test]
    fn telemetry_waits_for_visibility_and_resumes_after_an_idle_interval() {
        runtime().block_on(async {
            let (visibility, mut active) = watch::channel(false);
            let mut cadence = tokio::time::interval(Duration::from_millis(10));
            cadence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let pause = Duration::from_millis(30);
            let resume = Duration::from_secs(2);

            // Hidden at startup, and again after a successful foreground probe.
            for _ in 0..2 {
                assert!(
                    tokio::time::timeout(pause, next_telemetry_probe(&mut active, &mut cadence))
                        .await
                        .is_err()
                );
                visibility.send_replace(true);
                assert!(
                    tokio::time::timeout(resume, next_telemetry_probe(&mut active, &mut cadence))
                        .await
                        .unwrap()
                );
                visibility.send_replace(false);
            }

            // The last published value can still be true when the terminal closes.
            visibility.send_replace(true);
            drop(visibility);
            assert!(!next_telemetry_probe(&mut active, &mut cadence).await);
        });
    }

    #[test]
    fn command_queue_coalesces_input_and_keeps_latest_resize() {
        let queue = CommandQueue::new();
        assert!(queue.push_data(b"printf "));
        assert!(queue.push_data(b"ready\n"));
        queue.push_resize(GridSize {
            columns: 80,
            rows: 24,
        });
        queue.push_resize(GridSize {
            columns: 120,
            rows: 40,
        });

        assert!(matches!(
            runtime().block_on(queue.recv()),
            Some(SshCommand::Data(bytes)) if bytes == b"printf ready\n"
        ));
        assert!(matches!(
            runtime().block_on(queue.recv()),
            Some(SshCommand::Resize(GridSize { columns: 120, rows: 40 }))
        ));
    }

    fn sample_host(id: u64, name: &str, address: &str, user: &str, port: u16) -> HostProfile {
        HostProfile {
            id,
            name: name.into(),
            protocol: HostProtocol::Ssh,
            icon: HostIcon::Server,
            address: address.into(),
            username: user.into(),
            port,
            baud_rate: 115200,
            keychain_id: None,
            identity_file: String::new(),
            password: String::new(),
            jump_host: String::new(),
            jump_host_id: None,
            jump_relay_command: String::new(),
            jump_relay_keychain_id: None,
            jump_relay_password: String::new(),
            group: String::new(),
            tags: Vec::new(),
            last_connected: None,
        }
    }

    #[test]
    fn terminal_route_keeps_linked_credentials_on_each_hop() {
        use crate::settings::{KeychainEntry, KeychainKind};

        let mut host = sample_host(1, "Target", "target.example", "deploy", 22);
        let mut jump = sample_host(2, "Bastion", "jump.example", "relay", 2200);
        host.jump_host_id = Some(jump.id);
        host.jump_relay_keychain_id = Some(8);
        jump.jump_host = "edge.example:3000".into();
        jump.keychain_id = Some(7);
        jump.identity_file = "/keys/old".into();
        let settings = Settings {
            hosts: vec![jump],
            keychain: vec![
                KeychainEntry {
                    id: 7,
                    name: "Bastion key".into(),
                    kind: KeychainKind::SshKey,
                    key_path: "/keys/bastion".into(),
                    secret: String::new(),
                    notes: String::new(),
                },
                KeychainEntry {
                    id: 8,
                    name: "Relay password".into(),
                    kind: KeychainKind::Password,
                    key_path: String::new(),
                    secret: "relay-secret".into(),
                    notes: String::new(),
                },
            ],
            ..Settings::default()
        };

        let (host, route) = SshRoute::prepare(&host, &settings);
        assert_eq!(host.jump_relay_password, "relay-secret");
        assert_eq!(route.0.len(), 2);
        assert_eq!(route.0[0].host, "edge.example");
        assert_eq!(route.0[0].port, 3000);
        assert_eq!(route.0[0].identity_file, "/keys/bastion");
        assert_eq!(route.0[1].host, "jump.example");
        assert_eq!(route.0[1].identity_file, "/keys/bastion");
    }

    #[test]
    fn sftp_requires_ssh_without_an_interactive_jump_relay() {
        let mut host = sample_host(1, "Target", "target.example", "deploy", 22);
        assert!(supports_sftp(&host, &[]));
        for protocol in [HostProtocol::Mosh, HostProtocol::Telnet, HostProtocol::Serial] {
            host.protocol = protocol;
            assert!(!supports_sftp(&host, &[]));
        }

        host.protocol = HostProtocol::Ssh;
        host.jump_host = "relay@jump.example".into();
        host.jump_relay_command = " ;; \n ".into();
        assert!(supports_sftp(&host, &[]));
        host.jump_relay_command = "su - admin".into();
        assert!(!supports_sftp(&host, &[]));

        host.jump_host.clear();
        assert!(supports_sftp(&host, &[]));
        let jump = sample_host(2, "Bastion", "jump.example", "relay", 22);
        host.jump_host_id = Some(jump.id);
        assert!(!supports_sftp(&host, &[jump]));
    }

    struct PtyBenchCapture {
        count_output: AtomicBool,
        output_x: AtomicUsize,
        total: AtomicUsize,
        tail: Mutex<Vec<u8>>,
        armed: AtomicBool,
        echoed: Sender<Instant>,
    }

    struct PtyBenchTerminal {
        terminal: Terminal<SshTransport>,
        capture: Arc<PtyBenchCapture>,
        prompt_task: tokio::task::JoinHandle<()>,
        echoed: Receiver<Instant>,
        _telemetry_active: watch::Sender<bool>,
    }

    fn wait_for_output(capture: &PtyBenchCapture, marker: &[u8], timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if capture
                .tail
                .lock()
                .map(|tail| tail.windows(marker.len()).any(|window| window == marker))
                .unwrap_or(false)
            {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn require_output(capture: &PtyBenchCapture, marker: &[u8], timeout: Duration, label: &str) {
        if wait_for_output(capture, marker, timeout) {
            return;
        }
        let tail = capture
            .tail
            .lock()
            .map(|tail| String::from_utf8_lossy(&tail).into_owned())
            .unwrap_or_default();
        panic!(
            "PTY benchmark {label} marker timeout, bytes={}, tail={tail:?}",
            capture.total.load(Ordering::Relaxed)
        );
    }

    fn start_pty_bench_terminal(host: HostProfile, all_hosts: Vec<HostProfile>) -> PtyBenchTerminal {
        let (echoed_tx, echoed_rx) = mpsc::channel();
        let capture = Arc::new(PtyBenchCapture {
            count_output: AtomicBool::new(false),
            output_x: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            tail: Mutex::new(Vec::with_capacity(16 * 1024)),
            armed: AtomicBool::new(false),
            echoed: echoed_tx,
        });
        let hook_capture = Arc::clone(&capture);
        let (events, event_rx) = async_channel::bounded(64);
        let prompt_task = runtime().spawn(async move {
            while let Ok(event) = event_rx.recv().await {
                if let SshUiEvent::Prompt(prompt) = event {
                    let answer = match prompt.kind {
                        SshPromptKind::HostKey { .. } => Some("trust".to_owned()),
                        _ => None,
                    };
                    let _ = prompt.reply.send(answer);
                } else if let SshUiEvent::Error(error) = event {
                    eprintln!("pty benchmark SSH error: {error}");
                }
            }
        });
        let (_, control_rx) = SshControl::channel();
        let route = SshRoute(resolve_jump_chain(&host, &all_hosts).into());
        let (telemetry_active, visibility) = watch::channel(true);
        let terminal = TerminalBuilder::new()
            .size(GridSize {
                columns: 120,
                rows: 40,
            })
            .on_output(move |bytes| {
                hook_capture.total.fetch_add(bytes.len(), Ordering::Relaxed);
                if hook_capture.count_output.load(Ordering::Acquire) {
                    let count = bytes.iter().filter(|&&b| b == b'X').count();
                    hook_capture.output_x.fetch_add(count, Ordering::Relaxed);
                }
                if hook_capture.armed.load(Ordering::Acquire)
                    && bytes.contains(&b'Q')
                {
                    let _ = hook_capture.echoed.send(Instant::now());
                }
                if let Ok(mut tail) = hook_capture.tail.lock() {
                    tail.extend_from_slice(bytes);
                    if tail.len() > 16 * 1024 {
                        let drain = tail.len() - 16 * 1024;
                        tail.drain(..drain);
                    }
                }
            })
            .connect(|sink| {
                SshTransport::spawn(
                    host,
                    route,
                    sink,
                    events,
                    control_rx,
                    visibility,
                    Arc::new(AtomicBool::new(false)),
                )
            })
            .expect("PTY benchmark transport");
        PtyBenchTerminal {
            terminal,
            capture,
            prompt_task,
            echoed: echoed_rx,
            _telemetry_active: telemetry_active,
        }
    }

    fn write_shell_command(terminal: &Terminal<SshTransport>, command: &str) {
        terminal
            .write(format!("{command}\r").as_bytes())
            .expect("PTY benchmark command write");
    }

    fn prepare_pty_shell(bench: &PtyBenchTerminal) {
        write_shell_command(
            &bench.terminal,
            "printf '\\n\\137\\137PORTUS_PTY_READY\\137\\137\\n'",
        );
        let ready = wait_for_output(
            &bench.capture,
            b"__PORTUS_PTY_READY__",
            Duration::from_secs(10)
        );
        if !ready {
            let tail = bench
                .capture
                .tail
                .lock()
                .map(|tail| String::from_utf8_lossy(&tail).into_owned())
                .unwrap_or_default();
            panic!(
                "PTY benchmark shell did not become ready, bytes={}, tail={tail:?}",
                bench.capture.total.load(Ordering::Relaxed)
            );
        }
    }

    fn finish_pty_bench(bench: PtyBenchTerminal) {
        let _ = bench.terminal.terminate();
        bench.prompt_task.abort();
    }

    #[test]
    fn parses_single_and_chained_jump_targets() {
        assert_eq!(
            parse_jump_targets("bastion.example.com", "deploy"),
            vec![JumpTarget {
                username: "deploy".into(),
                host: "bastion.example.com".into(),
                port: 22,
            }]
        );
        assert_eq!(
            parse_jump_targets("ops@jump1:2222, [2001:db8::1]:2200", "root"),
            vec![
                JumpTarget {
                    username: "ops".into(),
                    host: "jump1".into(),
                    port: 2222,
                },
                JumpTarget {
                    username: "root".into(),
                    host: "2001:db8::1".into(),
                    port: 2200,
                },
            ]
        );
    }

    #[test]
    fn resolves_jump_chain_with_credentials_and_cycle_guard() {
        let mut jump1 = sample_host(1, "Outer", "outer.example.com", "ops", 2222);
        jump1.password = "enc:v1:outer".into();
        jump1.identity_file = "~/.ssh/outer".into();

        let mut jump2 = sample_host(2, "Inner", "inner.example.com", "bastion", 22);
        jump2.jump_host_id = Some(1);
        jump2.password = "enc:v1:inner".into();

        let mut target = sample_host(3, "App", "10.0.0.10", "admin", 22);
        target.jump_host_id = Some(2);

        let all = vec![jump1.clone(), jump2.clone(), target.clone()];
        let chain = resolve_jump_chain(&target, &all);
        assert_eq!(
            chain,
            vec![
                JumpHop {
                    username: "ops".into(),
                    host: "outer.example.com".into(),
                    port: 2222,
                    identity_file: "~/.ssh/outer".into(),
                    encrypted_password: "enc:v1:outer".into(),
                },
                JumpHop {
                    username: "bastion".into(),
                    host: "inner.example.com".into(),
                    port: 22,
                    identity_file: String::new(),
                    encrypted_password: "enc:v1:inner".into(),
                },
            ]
        );

        // Cycle protection: jump1 -> jump2 -> jump1
        let mut cyc1 = jump1;
        cyc1.jump_host_id = Some(2);
        let cyc_all = vec![cyc1, jump2, target.clone()];
        assert_eq!(resolve_jump_chain(&target, &cyc_all).len(), 2);
    }

    #[test]
    fn detects_password_prompts_shell_prompts_and_auth_failures() {
        assert!(is_password_prompt("Password: "));
        assert!(is_password_prompt("[sudo] password for deploy: "));
        assert!(is_password_prompt("admin@10.0.0.10's password:"));
        assert!(is_password_prompt("密码："));
        assert!(is_password_prompt("[sudo] deploy 的密码："));
        assert!(!is_password_prompt("Verification code: "));
        assert!(!is_password_prompt("Enter passphrase for key '/home/a/.ssh/id_ed25519': "));
        assert!(!is_password_prompt("user@host:~$ "));

        assert!(is_shell_prompt("user@bastion:~$ "));
        assert!(is_shell_prompt("[admin@bastion ~]$ "));
        assert!(is_shell_prompt("root@bastion:/# "));
        assert!(is_shell_prompt("➜  ~ "));
        assert!(!is_shell_prompt("Password: "));

        assert!(is_relay_auth_failure("su: Authentication failure\r\n"));
        assert!(is_relay_auth_failure("Sorry, try again.\r\n"));
        assert!(is_relay_auth_failure("su: 认证失败\r\n"));
        assert!(!is_relay_auth_failure("Welcome to Ubuntu 24.04"));

        assert_eq!(
            strip_ansi(b"\x1b[32madmin@jump\x1b[0m:\x1b[34m~\x1b[0m$ "),
            "admin@jump:~$ "
        );
        assert_eq!(
            strip_echoed_command("su admin\r\nPassword: ", "su admin"),
            "Password: "
        );
        assert_eq!(
            relay_command_lines("su - admin\n;; sudo -i").collect::<Vec<_>>(),
            vec!["su - admin", "sudo -i"]
        );
    }

    #[test]
    fn builds_target_ssh_command() {
        let host = sample_host(1, "Prod", "10.0.0.10", "deploy", 2222);
        assert_eq!(
            build_target_ssh_command(&host),
            "ssh -p 2222 deploy@10.0.0.10"
        );
        let ipv6 = sample_host(2, "V6", "[2001:db8::1]", "root", 22);
        assert_eq!(
            build_target_ssh_command(&ipv6),
            "ssh -p 22 root@2001:db8::1"
        );
    }

    #[test]
    #[ignore = "opt-in local sshd benchmark"]
    fn benchmark_russh_connect_path_when_enabled() {
        let Ok(port) = std::env::var("PORTUS_BENCH_RUSSH_PORT") else {
            return;
        };
        let Ok(port) = port.parse::<u16>() else {
            panic!("invalid PORTUS_BENCH_RUSSH_PORT");
        };
        let identity = std::env::var("PORTUS_BENCH_RUSSH_IDENTITY")
            .expect("PORTUS_BENCH_RUSSH_IDENTITY");
        let samples = std::env::var("PORTUS_BENCH_RUSSH_SAMPLES")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(5);
        let (events, event_rx) = async_channel::unbounded();
        let prompt_task = runtime().spawn(async move {
            while let Ok(event) = event_rx.recv().await {
                if let SshUiEvent::Prompt(prompt) = event {
                    let answer = match prompt.kind {
                        SshPromptKind::HostKey { .. } => Some("trust".to_owned()),
                        _ => None,
                    };
                    let _ = prompt.reply.send(answer);
                }
            }
        });
        let mut host = sample_host(1, "bench", "127.0.0.1", "yuantang", port);
        host.identity_file = identity;
        if let Ok(jump_port) = std::env::var("PORTUS_BENCH_RUSSH_JUMP_PORT") {
            host.jump_host = format!("yuantang@127.0.0.1:{jump_port}");
        }
        let label = std::env::var("PORTUS_BENCH_RUSSH_LABEL")
            .unwrap_or_else(|_| "direct".to_owned());
        let mut timings = Vec::with_capacity(samples);
        for _ in 0..samples {
            let started = Instant::now();
            let session = runtime()
                .block_on(connect_target(&host, &[], &events))
                .expect("russh benchmark connection");
            timings.push(started.elapsed());
            let _ = runtime().block_on(session.disconnect(Disconnect::ByApplication, "", "en"));
        }
        prompt_task.abort();
        timings.sort_unstable();
        let median = timings[timings.len() / 2];
        let p95 = timings[(timings.len() * 95).div_ceil(100).saturating_sub(1)];
        eprintln!(
            "russh_{label}_connect_ms n={} median={:.3} p95={:.3} samples={:?}",
            timings.len(),
            median.as_secs_f64() * 1000.0,
            p95.as_secs_f64() * 1000.0,
            timings
                .iter()
                .map(|sample| sample.as_secs_f64() * 1000.0)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    #[ignore = "opt-in local sshd stream benchmark"]
    fn benchmark_russh_raw_stream_path_when_enabled() {
        let Ok(port) = std::env::var("PORTUS_BENCH_RUSSH_PORT") else {
            return;
        };
        let port = port.parse::<u16>().expect("invalid benchmark port");
        let identity = std::env::var("PORTUS_BENCH_RUSSH_IDENTITY")
            .expect("PORTUS_BENCH_RUSSH_IDENTITY");
        let mode = std::env::var("PORTUS_BENCH_RUSSH_RAW")
            .unwrap_or_else(|_| "paste".to_owned());
        let samples = std::env::var("PORTUS_BENCH_RUSSH_SAMPLES")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(3);
        let (events, event_rx) = async_channel::unbounded();
        let prompt_task = runtime().spawn(async move {
            while let Ok(event) = event_rx.recv().await {
                if let SshUiEvent::Prompt(prompt) = event {
                    let answer = match prompt.kind {
                        SshPromptKind::HostKey { .. } => Some("trust".to_owned()),
                        _ => None,
                    };
                    let _ = prompt.reply.send(answer);
                }
            }
        });
        let mut host = sample_host(1, "bench", "127.0.0.1", "yuantang", port);
        host.identity_file = identity;
        let mut timings = Vec::with_capacity(samples);
        for _ in 0..samples {
            let elapsed = runtime().block_on(async {
                let session = connect_target(&host, &[], &events).await?;
                let mut channel = session.channel_open_session().await.map_err(|error| error.to_string())?;
                let command = if mode == "output" {
                    "yes X | head -c 16777216"
                } else {
                    "dd of=/dev/null bs=64k count=128 status=none"
                };
                channel.exec(true, command).await.map_err(|error| error.to_string())?;
                let started = Instant::now();
                if mode == "output" {
                    while let Some(message) = channel.wait().await {
                        if matches!(message, ChannelMsg::Eof | ChannelMsg::Close) {
                            break;
                        }
                    }
                } else {
                    channel
                        .data_bytes(vec![b'X'; 8 * 1024 * 1024])
                        .await
                        .map_err(|error| error.to_string())?;
                    channel.eof().await.map_err(|error| error.to_string())?;
                    while let Some(message) = channel.wait().await {
                        if matches!(message, ChannelMsg::Eof | ChannelMsg::Close) {
                            break;
                        }
                    }
                }
                let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                Ok::<_, String>(started.elapsed())
            })
            .unwrap_or_else(|error| panic!("russh raw stream benchmark failed: {error}"));
            timings.push(elapsed);
        }
        prompt_task.abort();
        timings.sort_unstable();
        let median = timings[timings.len() / 2];
        let p95 = timings[(timings.len() * 95).div_ceil(100).saturating_sub(1)];
        eprintln!(
            "russh_raw_{}_ms n={} median={:.3} p95={:.3} samples={:?}",
            mode,
            timings.len(),
            median.as_secs_f64() * 1000.0,
            p95.as_secs_f64() * 1000.0,
            timings
                .iter()
                .map(|sample| sample.as_secs_f64() * 1000.0)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    #[ignore = "opt-in local sshd end-to-end PTY benchmark"]
    fn benchmark_russh_end_to_end_pty_when_enabled() {
        let Ok(port) = std::env::var("PORTUS_BENCH_RUSSH_PORT") else {
            return;
        };
        let port = port.parse::<u16>().expect("invalid benchmark port");
        let identity = std::env::var("PORTUS_BENCH_RUSSH_IDENTITY")
            .expect("PORTUS_BENCH_RUSSH_IDENTITY");
        let samples = std::env::var("PORTUS_BENCH_RUSSH_SAMPLES")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(3);
        let jump_port = std::env::var("PORTUS_BENCH_RUSSH_JUMP_PORT")
            .ok()
            .and_then(|value| value.parse::<u16>().ok());

        let username = std::env::var("PORTUS_BENCH_RUSSH_USER")
            .or_else(|_| std::env::var("USER"))
            .expect("benchmark sshd username");
        let scenarios = ["paste", "output", "output_block", "interactive"];
        for route in ["direct", "jump"] {
            if route == "jump" && jump_port.is_none() {
                continue;
            }
            let mut startup_timings = Vec::with_capacity(samples);
            let mut scenario_timings = scenarios
                .iter()
                .map(|scenario| (*scenario, Vec::with_capacity(samples)))
                .collect::<std::collections::HashMap<_, _>>();

            for _ in 0..samples {
                let make_host = || {
                    let mut host = sample_host(1, "pty-bench", "127.0.0.1", &username, port);
                    host.identity_file.clone_from(&identity);
                    if route == "jump" {
                        host.jump_host = format!("{username}@127.0.0.1:{}", jump_port.unwrap());
                    }
                    host
                };

                let started = Instant::now();
                let bench = start_pty_bench_terminal(make_host(), Vec::new());
                prepare_pty_shell(&bench);
                startup_timings.push(started.elapsed());
                finish_pty_bench(bench);

                let payload = vec![b'X'; 8 * 1024 * 1024];
                let paste = {
                    let bench = start_pty_bench_terminal(make_host(), Vec::new());
                    prepare_pty_shell(&bench);
                    write_shell_command(
                        &bench.terminal,
                        "stty -echo -icanon min 1 time 0; printf '\\n\\137\\137BWK_PASTE_ARMED\\137\\137\\n'; head -c 8388608 >/dev/null; printf '\\n\\137\\137BWK_PASTE_DONE\\137\\137\\n'",
                    );
                    require_output(
                        &bench.capture,
                        b"__BWK_PASTE_ARMED__",
                        Duration::from_secs(10),
                        "paste armed",
                    );
                    let started = Instant::now();
                    bench
                        .terminal
                        .write(&payload)
                        .expect("PTY paste write");
                    require_output(
                        &bench.capture,
                        b"__BWK_PASTE_DONE__",
                        Duration::from_secs(20),
                        "paste done",
                    );
                    let elapsed = started.elapsed();
                    finish_pty_bench(bench);
                    elapsed
                };
                scenario_timings
                    .get_mut("paste")
                    .expect("paste scenario")
                    .push(paste);

                for (scenario, producer) in [
                    ("output", "yes X | head -c 16777216"),
                    ("output_block", r#"python3 -c 'import sys; block = b"X\n" * 32768; out = sys.stdout.buffer; [out.write(block) for _ in range(256)]; out.flush()'"#),
                ] {
                    let bench = start_pty_bench_terminal(make_host(), Vec::new());
                    prepare_pty_shell(&bench);
                    write_shell_command(
                        &bench.terminal,
                        &format!("stty -echo opost onlcr; printf '\\n\\137\\137BWK_OUTPUT_ARMED\\137\\137\\n'; read -r go; {producer} && printf '\\033[0m\\n\\137\\137BWK_OUTPUT_DONE\\137\\137\\n'; read -r ack"),
                    );
                    require_output(
                        &bench.capture,
                        b"__BWK_OUTPUT_ARMED__",
                        Duration::from_secs(10),
                        "output armed",
                    );
                    bench.capture.count_output.store(true, Ordering::Release);
                    let before = bench.capture.total.load(Ordering::Relaxed);
                    let started = Instant::now();
                    bench.terminal.write(b"\n").expect("PTY output release");
                    require_output(
                        &bench.capture,
                        b"__BWK_OUTPUT_DONE__",
                        Duration::from_secs(60),
                        "output done",
                    );
                    // The raw hook runs before feed(). Observe the marker in the grid too.
                    let deadline = Instant::now() + Duration::from_secs(2);
                    while !bench.terminal.with_grid(|grid| {
                        (0..grid.size().rows).any(|row| grid.row_text(row).contains("__BWK_OUTPUT_DONE__"))
                    }) {
                        assert!(Instant::now() < deadline, "output marker missing from grid");
                        thread::yield_now();
                    }
                    let elapsed = started.elapsed();
                    assert_eq!(bench.capture.output_x.load(Ordering::Relaxed), 8 * 1024 * 1024);
                    let received = bench.capture.total.load(Ordering::Relaxed) - before;
                    assert!(received >= 24 * 1024 * 1024, "short PTY stream: {received}");
                    scenario_timings.get_mut(scenario).unwrap().push(elapsed);
                    finish_pty_bench(bench);
                }

                let interactive = {
                    let bench = start_pty_bench_terminal(make_host(), Vec::new());
                    prepare_pty_shell(&bench);
                    write_shell_command(
                        &bench.terminal,
                        "stty -icanon min 1 time 0; printf '\\n\\137\\137BWK_INTERACTIVE_ARMED\\137\\137\\n'; dd bs=1 count=1 of=/dev/null status=none; printf '\\n\\137\\137BWK_INTERACTIVE_DONE\\137\\137\\n'",
                    );
                    require_output(
                        &bench.capture,
                        b"__BWK_INTERACTIVE_ARMED__",
                        Duration::from_secs(10),
                        "interactive armed",
                    );
                    bench.capture.armed.store(true, Ordering::Release);
                    let started = Instant::now();
                    bench.terminal.write(b"Q").expect("PTY input write");
                    let echoed = bench
                        .echoed
                        .recv_timeout(Duration::from_secs(10))
                        .expect("PTY input echo");
                    let elapsed = echoed.duration_since(started);
                    require_output(
                        &bench.capture,
                        b"__BWK_INTERACTIVE_DONE__",
                        Duration::from_secs(10),
                        "interactive done",
                    );
                    finish_pty_bench(bench);
                    elapsed
                };
                scenario_timings
                    .get_mut("interactive")
                    .expect("interactive scenario")
                    .push(interactive);
            }

            startup_timings.sort_unstable();
            let startup_median = startup_timings[startup_timings.len() / 2];
            let startup_p95 = startup_timings
                [(startup_timings.len() * 95).div_ceil(100).saturating_sub(1)];
            eprintln!(
                "russh_pty_{route}_startup_ms n={} median={:.3} p95={:.3} samples={:?}",
                startup_timings.len(),
                startup_median.as_secs_f64() * 1000.0,
                startup_p95.as_secs_f64() * 1000.0,
                startup_timings
                    .iter()
                    .map(|sample| sample.as_secs_f64() * 1000.0)
                    .collect::<Vec<_>>()
            );
            for scenario in scenarios {
                let timings = scenario_timings
                    .get_mut(scenario)
                    .expect("PTY scenario timings");
                timings.sort_unstable();
                let median = timings[timings.len() / 2];
                let p95 = timings[(timings.len() * 95).div_ceil(100).saturating_sub(1)];
                eprintln!(
                    "russh_pty_{route}_{scenario}_ms n={} median={:.3} p95={:.3} samples={:?}",
                    timings.len(),
                    median.as_secs_f64() * 1000.0,
                    p95.as_secs_f64() * 1000.0,
                    timings
                        .iter()
                        .map(|sample| sample.as_secs_f64() * 1000.0)
                        .collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    fn parses_telemetry_with_and_without_docker_containers() {
        let plain = "14|4200 16384|61% 122G|0.42 0.38 0.31|14 days, 6 hours";
        let t1 = parse_telemetry(plain, 18).expect("plain telemetry");
        assert_eq!(t1.cpu_pct, 14);
        assert_eq!(t1.mem_used_mb, 4200);
        assert_eq!(t1.mem_total_mb, 16384);
        assert_eq!(t1.disk_pct, 61);
        assert_eq!(t1.disk_used, "122G");
        assert!(t1.containers.is_empty());

        let with_docker = concat!(
            "22|5120 16384|62% 124G|0.55 0.41 0.33|14 days\n",
            "===DOCKER_PS===\n",
            "api-gateway\tghcr.io/portus/api:v2\tUp 2 days\trunning\t0.0.0.0:443->8443/tcp\n",
            "certbot\tcertbot/certbot\tExited (0) 6h ago\texited\t\n",
            "===DOCKER_STATS===\n",
            "api-gateway\t6.40%\t284MiB / 1GiB\t27.73%\n"
        );
        let t2 = parse_telemetry(with_docker, 15).expect("docker telemetry");
        assert_eq!(t2.containers.len(), 2);
        assert_eq!(t2.containers[0].name, "api-gateway");
        assert!(t2.containers[0].running);
        assert!((t2.containers[0].cpu_pct - 6.4).abs() < 0.01);
        assert_eq!(t2.containers[0].mem_used, "284MiB");
        assert!((t2.containers[0].mem_pct - 27.73).abs() < 0.01);
        assert!(!t2.containers[1].running);
        assert_eq!(t2.containers[1].mem_used, "—");
    }

    #[test]
    fn extracts_framed_telemetry_ignoring_echoed_command() {
        let raw = concat!(
            "printf '__BWK_TELE_B__\\n'; probe; printf '__BWK_TELE_E__\\n'\r\n",
            "__BWK_TELE_B__\r\n",
            "18|4096 16384|55% 110G|0.31 0.28 0.25|3 days\r\n",
            "===DOCKER_PS===\r\n",
            "web\tnginx:alpine\tUp 3 days\trunning\t80/tcp\r\n",
            "__BWK_TELE_E__\r\n",
            "root@prod:~# "
        );
        let payload = extract_framed_telemetry(raw).expect("framed payload");
        let tele = parse_telemetry(payload, 22).expect("parsed relay telemetry");
        assert_eq!(tele.cpu_pct, 18);
        assert_eq!(tele.containers.len(), 1);
        assert_eq!(tele.containers[0].name, "web");
    }

    #[test]
    fn builds_safe_docker_logs_command() {
        let cmd = build_docker_logs_cmd("api-gateway", 500, false);
        assert!(cmd.contains("$DK logs --tail 500 -- api-gateway 2>&1"));
        assert!(!cmd.contains("--timestamps"));

        let quoted = build_docker_logs_cmd("my;rm -rf /", 100, true);
        assert!(quoted.contains("$DK logs --tail 100 --timestamps -- 'my;rm -rf /' 2>&1"));
    }

    #[test]
    fn extracts_framed_docker_logs() {
        let raw = concat!(
            "__BWK_LOG_B__\r\n",
            "2026-11-26T05:00:00Z INFO starting\r\n",
            "2026-11-26T05:00:01Z ERROR failed\r\n",
            "__BWK_LOG_E__\r\n",
        );
        let logs = extract_framed_block(raw, DOCKER_LOG_FRAME_BEGIN, DOCKER_LOG_FRAME_END)
            .expect("framed logs");
        assert!(logs.contains("INFO starting"));
        assert!(logs.contains("ERROR failed"));
    }

    #[test]
    fn loads_pem_rsa_private_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let key_path = dir.path().join("id_rsa.pem");
        let status = std::process::Command::new("ssh-keygen")
            .args(["-t", "rsa", "-b", "2048", "-m", "PEM", "-N", "", "-q", "-f"])
            .arg(&key_path)
            .status()
            .expect("run ssh-keygen");
        assert!(status.success(), "ssh-keygen failed");
        let pem = std::fs::read_to_string(&key_path).expect("read pem");
        assert!(pem.starts_with("-----BEGIN RSA PRIVATE KEY-----"));
        let key = load_secret_key(&key_path, None).expect("load PEM RSA key");
        assert!(key.algorithm().is_rsa());
    }

    #[test]
    fn channel_exit_tracker_distinguishes_clean_exit_from_drop_and_terminate() {
        let mut eof_first = ChannelExitTracker::default();
        assert!(
            eof_first.on_channel_msg(Some(&ChannelMsg::Eof)) == ChannelLoopStep::WaitForClose
        );
        assert!(
            eof_first.on_channel_msg(Some(&ChannelMsg::ExitStatus { exit_status: 0 }))
                == ChannelLoopStep::Continue
        );
        assert!(
            eof_first.on_channel_msg(Some(&ChannelMsg::Close)) == ChannelLoopStep::Break
        );
        assert_eq!(eof_first.exit_code, Some(0));
        assert!(eof_first.is_clean_remote_exit());

        let mut nonzero_exit = ChannelExitTracker::default();
        assert!(
            nonzero_exit.on_channel_msg(Some(&ChannelMsg::ExitStatus { exit_status: 2 }))
                == ChannelLoopStep::Continue
        );
        assert!(
            nonzero_exit.on_channel_msg(Some(&ChannelMsg::Close)) == ChannelLoopStep::Break
        );
        assert_eq!(nonzero_exit.exit_code, Some(2));
        assert!(nonzero_exit.is_clean_remote_exit());

        let mut close_without_status = ChannelExitTracker::default();
        assert!(
            close_without_status.on_channel_msg(Some(&ChannelMsg::Close))
                == ChannelLoopStep::Break
        );
        assert_eq!(close_without_status.exit_code, None);
        assert!(close_without_status.is_clean_remote_exit());

        let mut abrupt_drop = ChannelExitTracker::default();
        assert!(abrupt_drop.on_channel_msg(None) == ChannelLoopStep::Break);
        assert_eq!(abrupt_drop.exit_code, None);
        assert!(!abrupt_drop.is_clean_remote_exit());

        let mut local_terminate = ChannelExitTracker::default();
        local_terminate.mark_terminated();
        let _ = local_terminate.on_channel_msg(Some(&ChannelMsg::Close));
        assert!(!local_terminate.is_clean_remote_exit());
    }
}

#[cfg(test)]
mod log_stream_tests {
    use super::*;

    fn drained(a: &mut LogStreamAssembler) -> String {
        let mut out = String::new();
        while let Some(text) = a.drain() {
            out.push_str(&text);
        }
        out
    }

    #[test]
    fn direct_stream_emits_text_and_exit_marker_code() {
        let mut a = LogStreamAssembler::new(false);
        a.feed(b"hello ");
        assert_eq!(drained(&mut a), "hello ");
        a.feed(b"world\n");
        assert_eq!(drained(&mut a), "world\n");
        // Exit marker split across chunks still yields the code.
        a.feed(b"line\n\n__BWK_STREA");
        assert_eq!(drained(&mut a), "line\n\n");
        a.feed(b"M_E__0\n");
        assert_eq!(drained(&mut a), "");
        assert!(a.finished);
        assert_eq!(a.take_end_code(), Some(0));
    }

    #[test]
    fn relay_stream_skips_text_before_begin_marker() {
        let mut a = LogStreamAssembler::new(true);
        a.feed(b"Last login: ... \r\nsome-junk\r\n__BWK_LO");
        assert_eq!(drained(&mut a), "");
        assert!(!a.started);
        a.feed(b"G_B__\r\n2026-01-01 boot\r\n");
        assert_eq!(drained(&mut a), "2026-01-01 boot\r\n");
        a.feed(b"more\r\n\r\n__BWK_STREAM_E__");
        assert_eq!(drained(&mut a), "more\r\n\r\n");
        a.feed(b"127\n");
        assert_eq!(drained(&mut a), "");
        assert!(a.finished);
        assert_eq!(a.take_end_code(), Some(127));
    }

    #[test]
    fn ansi_escapes_split_across_chunks_are_stripped() {
        let mut a = LogStreamAssembler::new(false);
        a.feed(b"\x1b[31m");
        assert_eq!(drained(&mut a), "");
        a.feed(b"red\x1b[0m done\n");
        assert_eq!(drained(&mut a), "red done\n");
    }

    #[test]
    fn utf8_split_across_chunks_survives() {
        let word = "容器\n";
        let bytes = word.as_bytes();
        let (head, tail) = bytes.split_at(4); // splits the first 3-byte char
        let mut a = LogStreamAssembler::new(false);
        a.feed(head);
        assert_eq!(drained(&mut a), "容"); // first char was already complete
        a.feed(tail);
        assert_eq!(drained(&mut a), "器\n");
    }

    #[test]
    fn flush_emits_buffer_without_waiting_for_more_chunks() {
        let mut a = LogStreamAssembler::new(false);
        a.feed(b"partial line with __");
        // "__" could be the start of the end marker, so it stays held back.
        assert_eq!(drained(&mut a), "partial line with ");
        a.feed(b" prefix\n");
        assert_eq!(drained(&mut a), "__ prefix\n");
        assert_eq!(a.flush(), None);

        let mut a = LogStreamAssembler::new(false);
        a.feed(b"ends with __");
        let _ = drained(&mut a);
        assert_eq!(a.flush().as_deref(), Some("__"));
        assert!(a.finished);
    }

    #[test]
    fn relay_frame_parser_handles_exact_output_exit_code_and_truncation() {
        // Output with trailing newline + indentation + CRLF + prompt before begin marker.
        let mut p = RelayFrameParser::new("deadbeef", 1024);
        assert!(p.push("admin@ai2:~$ __PORTUS_BEGIN_dead").is_none());
        assert!(p.push("beef__\r\n  line1\r\nline2\r\n\r\n__PORTUS_END_dead").is_none());
        let res = p.push("beef__:0\r\n").expect("frame should complete");
        assert_eq!(res.exit_code, Some(0));
        assert_eq!(res.output, "  line1\nline2\n");

        // Output without trailing newline.
        let mut p = RelayFrameParser::new("1122", 1024);
        let res = p
            .push("\n__PORTUS_BEGIN_1122__\nno-newline\n__PORTUS_END_1122__:42\n")
            .expect("frame should complete");
        assert_eq!(res.exit_code, Some(42));
        assert_eq!(res.output, "no-newline");

        // Empty output.
        let mut p = RelayFrameParser::new("3344", 1024);
        let res = p
            .push("__PORTUS_BEGIN_3344__\n\n__PORTUS_END_3344__:0\n")
            .expect("frame should complete");
        assert_eq!(res.exit_code, Some(0));
        assert_eq!(res.output, "");

        // Truncated output still finds end marker and preserves exit code.
        let mut p = RelayFrameParser::new("5566", 16);
        assert!(p.push("__PORTUS_BEGIN_5566__\n").is_none());
        for _ in 0..20 {
            assert!(p.push("0123456789abcdef\n").is_none());
        }
        let res = p
            .push("\n__PORTUS_END_5566__:7\n")
            .expect("truncated frame should still complete");
        assert_eq!(res.exit_code, Some(7));
        assert_eq!(res.output.len(), 16);
    }

    #[cfg(unix)]
    #[test]
    fn relay_exec_payload_runs_cleanly_in_posix_sh_and_isolates_exit() {
        let nonce = "a1b2c3d4";
        let cmd = "printf '  hello \"world\"\\n'; echo 'second line' >&2; exit 7";
        let payload = build_relay_exec_payload(cmd, nonce).replace('\r', "\n");
        let script = format!("{payload}\necho STILL_ALIVE\n");
        let out = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(&script)
            .output()
            .expect("sh should execute");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(combined.contains("STILL_ALIVE"), "subshell exit must not kill parent shell: {combined}");
        let mut parser = RelayFrameParser::new(nonce, 4096);
        let parsed = parser.push(&combined).expect("should parse sh output");
        assert_eq!(parsed.exit_code, Some(7));
        assert_eq!(parsed.output, "  hello \"world\"\nsecond line\n");
    }

    #[test]
    fn relay_exec_payload_large_command_uses_heredoc_and_runs() {
        let nonce = "f0e1d2c3";
        let padding = "# ".to_owned() + &"x".repeat(2400) + "\n";
        let cmd = format!("{padding}echo LARGE_OK");
        let payload = build_relay_exec_payload(&cmd, nonce);
        assert!(payload.contains("__PORTUS_EOF_f0e1d2c3__"));
        assert!(payload.split('\r').all(|line| line.len() < 512));

        #[cfg(unix)]
        {
            let script = payload.replace('\r', "\n");
            let out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(&script)
                .output()
                .expect("sh should execute large payload");
            let combined = String::from_utf8_lossy(&out.stdout).into_owned();
            let mut parser = RelayFrameParser::new(nonce, 4096);
            let parsed = parser.push(&combined).expect("should parse large sh output");
            assert_eq!(parsed.exit_code, Some(0));
            assert_eq!(parsed.output, "LARGE_OK\n");
        }
    }

    #[test]
    fn host_key_and_ssh_failure_detectors_match_expected_prompts() {
        assert!(is_host_key_prompt(
            "The authenticity of host 'hw-sh3-ai2' can't be established.\nAre you sure you want to continue connecting (yes/no/[fingerprint])?"
        ));
        assert!(is_ssh_connect_failure(
            "ssh: Could not resolve hostname hw-sh3-ai99: Name or service not known"
        ));
        assert!(is_ssh_connect_failure("ssh: connect to host 10.0.0.2 port 22: Connection refused"));
        assert!(!is_ssh_connect_failure("Welcome to Ubuntu 22.04 LTS"));
    }

    #[test]
    fn relay_dir_listing_parses_json_and_tsv_and_runs_locally() {
        let parsed_json = parse_relay_dir_listing(
            r#"JSON:[{"name":"alpha","is_dir":true,"size":4096,"permissions":16877},{"name":"a.txt","is_dir":false,"size":12,"permissions":33188}]"#,
        )
        .expect("json listing should parse");
        assert_eq!(parsed_json.len(), 2);
        assert!(parsed_json[0].is_dir);
        assert_eq!(parsed_json[0].permissions, Some(16877));
        assert_eq!(parsed_json[1].name, "a.txt");
        assert_eq!(parsed_json[1].size, 12);

        let parsed_tsv = parse_relay_dir_listing("TSV:1\t4096\t41ed\tsub dir\nTSV:0\t7\tnone\tfile.txt\n")
            .expect("tsv listing should parse");
        assert_eq!(parsed_tsv.len(), 2);
        assert_eq!(parsed_tsv[0].name, "sub dir");
        assert!(parsed_tsv[0].is_dir);
        assert_eq!(parsed_tsv[0].permissions, Some(0x41ed));
        assert_eq!(parsed_tsv[1].name, "file.txt");
        assert_eq!(parsed_tsv[1].permissions, None);

        // Execute list_dir, write_file, read_file payloads end-to-end against local /bin/sh.
        #[cfg(unix)]
        {
            let dir = tempfile::tempdir().expect("tempdir");
            std::fs::create_dir(dir.path().join("nested")).unwrap();
            let file_path = dir.path().join("hello world.txt");
            let file_str = file_path.to_str().unwrap();

            // 1. Write content with CRLF, quotes, unicode, and special chars.
            let sample = "line1\r\n  'quoted' \"$VAR\" 中文\n".as_bytes();
            let w_nonce = "w12345";
            let w_script =
                build_relay_write_file_payload(file_str, sample, w_nonce).replace('\r', "\n");
            let w_out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(&w_script)
                .output()
                .expect("write sh should run");
            let mut wp = RelayFrameParser::new(w_nonce, 4096);
            let w_res = wp
                .push(&String::from_utf8_lossy(&w_out.stdout))
                .expect("write frame should parse");
            assert_eq!(w_res.exit_code, Some(0), "write error: {}", w_res.output);
            assert_eq!(std::fs::read(&file_path).unwrap(), sample);

            // 2. Read content back via base64 read_file command.
            let r_nonce = "r12345";
            let r_cmd = build_relay_read_file_command(file_str, 1024);
            let r_script = build_relay_exec_payload(&r_cmd, r_nonce).replace('\r', "\n");
            let r_out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(&r_script)
                .output()
                .expect("read sh should run");
            let mut rp = RelayFrameParser::new(r_nonce, 8192);
            let r_res = rp
                .push(&String::from_utf8_lossy(&r_out.stdout))
                .expect("read frame should parse");
            assert_eq!(r_res.exit_code, Some(0));
            let cleaned: String = r_res
                .output
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(cleaned.as_bytes())
                .expect("base64 decode");
            assert_eq!(decoded, sample);

            // 3. List directory via list_dir command.
            let l_nonce = "l12345";
            let l_cmd = build_relay_list_dir_command(dir.path().to_str().unwrap());
            let l_script = build_relay_exec_payload(&l_cmd, l_nonce).replace('\r', "\n");
            let l_out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(&l_script)
                .output()
                .expect("list sh should run");
            let mut lp = RelayFrameParser::new(l_nonce, 16384);
            let l_res = lp
                .push(&String::from_utf8_lossy(&l_out.stdout))
                .expect("list frame should parse");
            assert_eq!(l_res.exit_code, Some(0), "list error: {}", l_res.output);
            let entries = parse_relay_dir_listing(&l_res.output).expect("parse dir");
            assert!(entries.iter().any(|e| e.name == "nested" && e.is_dir));
            assert!(
                entries
                    .iter()
                    .any(|e| e.name == "hello world.txt" && !e.is_dir && e.size == sample.len() as u64)
            );

            // 4. Write empty file.
            let e_nonce = "e12345";
            let e_script =
                build_relay_write_file_payload(file_str, b"", e_nonce).replace('\r', "\n");
            let e_out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(&e_script)
                .output()
                .expect("empty write sh should run");
            let mut ep = RelayFrameParser::new(e_nonce, 4096);
            let e_res = ep
                .push(&String::from_utf8_lossy(&e_out.stdout))
                .expect("empty write frame should parse");
            assert_eq!(e_res.exit_code, Some(0));
            assert_eq!(std::fs::read(&file_path).unwrap(), b"");
        }
    }
}
