mod prompts;
mod proxy;
mod relay;
mod telemetry;

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use async_channel::Sender;
use gpui_terminal::{ExitReport, GridSize, TerminalSink, Transport};
use russh::keys::known_hosts::{check_known_hosts_path, learn_known_hosts_path};
use russh::keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate, load_secret_key};
use russh::{ChannelMsg, Disconnect, client};
use russh_sftp::client::SftpSession;
use tokio::runtime::Runtime;
use tokio::sync::{Notify, mpsc, oneshot, watch};

use crate::settings::{HostKeyPolicy, HostProfile, ProxyKind, Settings};

#[allow(unused_imports)]
pub(crate) use prompts::{SshRoute, expand_tilde, supports_sftp};
#[allow(unused_imports)]
pub(super) use prompts::*;
#[allow(unused_imports)]
pub(crate) use relay::{RelayDirEntry, RelayExecOutput, RelaySession};
#[allow(unused_imports)]
pub(super) use relay::*;
#[allow(unused_imports)]
pub use telemetry::{DockerContainer, ServerTelemetry};
#[allow(unused_imports)]
pub(super) use telemetry::*;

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
    KeyboardInteractive {
        endpoint: String,
        name: String,
        instructions: String,
        prompt: String,
        echo: bool,
    },
}

#[derive(Debug)]
pub struct SshPrompt {
    pub kind: SshPromptKind,
    pub reply: oneshot::Sender<Option<String>>,
}


#[derive(Debug)]
pub enum SshUiEvent {
    Connecting(String),
    Connected,
    Telemetry(ServerTelemetry),
    Prompt(SshPrompt),
    Error(String),
}

pub(super) enum SshCommand {
    Data(Vec<u8>),
    Resize(GridSize),
    Terminate,
}

pub(super) struct CommandState {
    data: Vec<u8>,
    resize: Option<GridSize>,
    terminate: bool,
}

pub(super) struct CommandQueue {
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

pub(super) async fn request_prompt(events: &Sender<SshUiEvent>, kind: SshPromptKind) -> Option<String> {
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
    host_key_policy: HostKeyPolicy,
    /// `None` when no home directory exists: every key is then unknown and
    /// nothing is recorded.
    known_hosts: Option<PathBuf>,
    forwarded_tx: Option<mpsc::UnboundedSender<russh::Channel<russh::client::Msg>>>,
    forward_agent: bool,
}

impl ClientHandler {
    fn for_endpoint(
        host: String,
        port: u16,
        events: Sender<SshUiEvent>,
        key_error: Arc<Mutex<Option<String>>>,
        host_key_policy: HostKeyPolicy,
        forwarded_tx: Option<mpsc::UnboundedSender<russh::Channel<russh::client::Msg>>>,
        forward_agent: bool,
    ) -> Self {
        Self {
            host,
            port,
            events,
            key_error,
            host_key_policy,
            known_hosts: dirs::home_dir().map(|home| home.join(".ssh").join("known_hosts")),
            forwarded_tx,
            forward_agent,
        }
    }

    /// Applies the host key policy to a key that is not in known_hosts yet.
    async fn admit_unknown_key(&self, pubkey: &russh::keys::PublicKey) -> bool {
        let fingerprint = pubkey.fingerprint(Default::default()).to_string();
        match self.host_key_policy {
            // Trust on first use; a *changed* key is rejected before this point.
            HostKeyPolicy::Accept => {
                self.learn_server_key(pubkey);
                true
            }
            HostKeyPolicy::Strict => {
                *self.key_error.lock().unwrap() = Some(format!(
                    "Host key verification failed: {}:{} is not in known_hosts and the host key policy is Strict. Expected fingerprint {fingerprint}; add it to known_hosts or switch the policy to Ask.",
                    self.host, self.port
                ));
                false
            }
            HostKeyPolicy::Ask => {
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
                    self.learn_server_key(pubkey);
                    true
                } else {
                    *self.key_error.lock().unwrap() = Some(format!(
                        "Host key verification rejected for {}:{}",
                        self.host, self.port
                    ));
                    false
                }
            }
        }
    }

    /// Records the key for the user's OpenSSH client as well; a failed write
    /// must not block a connection the user just approved.
    fn learn_server_key(&self, pubkey: &russh::keys::PublicKey) {
        if let Some(path) = &self.known_hosts {
            let _ = learn_known_hosts_path(&self.host, self.port, pubkey, path);
        }
    }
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

    #[allow(unused_variables)]
    async fn server_channel_open_agent_forward(
        &mut self,
        channel: russh::Channel<russh::client::Msg>,
        reply: russh::client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        if !self.forward_agent {
            reply
                .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        }
        #[cfg(unix)]
        {
            if let Ok(sock_path) = std::env::var("SSH_AUTH_SOCK")
                && !sock_path.trim().is_empty()
                && let Ok(mut agent_stream) = tokio::net::UnixStream::connect(&sock_path).await
            {
                reply.accept().await;
                tokio::spawn(async move {
                    let mut chan_stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut chan_stream, &mut agent_stream).await;
                });
                return Ok(());
            }
        }
        reply
            .reject(russh::ChannelOpenFailure::ConnectFailed)
            .await;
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

        let known = self
            .known_hosts
            .as_ref()
            .map_or(Ok(false), |path| {
                check_known_hosts_path(&self.host, self.port, pubkey.as_ref(), path)
            });
        match known {
            Ok(true) => Ok(true),
            // A missing or unreadable known_hosts file means "unknown".
            Ok(false) | Err(russh::keys::Error::IO(_)) => {
                Ok(self.admit_unknown_key(pubkey.as_ref()).await)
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

fn client_config(keep_alive_secs: u16) -> Arc<client::Config> {
    let keepalive_interval =
        (keep_alive_secs > 0).then(|| Duration::from_secs(u64::from(keep_alive_secs)));
    Arc::new(client::Config {
        // Balance high throughput with bounded per-channel memory across
        // terminal, SFTP, telemetry, Docker logs, and port-forwarding channels.
        window_size: 2 * 1024 * 1024,
        maximum_packet_size: 64 * 1024,
        channel_buffer_size: 64,
        inactivity_timeout: Some(Duration::from_secs(3600)),
        keepalive_interval,
        keepalive_max: 3,
        nodelay: true,
        ..Default::default()
    })
}

async fn run_connect_with_timeout<F, T, E>(
    timeout_secs: u16,
    key_error: &Arc<Mutex<Option<String>>>,
    fut: F,
) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, E>>,
    E: std::fmt::Display,
{
    let map_err = |e: E| {
        key_error
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| e.to_string())
    };
    if timeout_secs == 0 {
        return fut.await.map_err(map_err);
    }
    match tokio::time::timeout(Duration::from_secs(u64::from(timeout_secs)), fut).await {
        Ok(res) => res.map_err(map_err),
        Err(_) => Err(key_error
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| format!("Connection timed out after {timeout_secs}s"))),
    }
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
                if !candidate.is_file() {
                    continue;
                }
                // Like OpenSSH, ask for the passphrase of encrypted default
                // keys instead of silently falling back to password auth.
                let Ok(key_pair) = load_key_with_prompt(&candidate, events).await else {
                    continue;
                };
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

    // 4. Keyboard-interactive authentication (2FA / OTP / PAM / bastion challenges)
    let mut ki_prompted_user = false;
    if let Ok(initial) = session
        .authenticate_keyboard_interactive_start(username, None)
        .await
    {
        let mut state = initial;
        let mut saved_pw_tried = false;
        for _ in 0..8 {
            match state {
                client::KeyboardInteractiveAuthResponse::Success => return Ok(()),
                client::KeyboardInteractiveAuthResponse::Failure { .. } => break,
                client::KeyboardInteractiveAuthResponse::InfoRequest {
                    name,
                    instructions,
                    prompts,
                } => {
                    let mut answers = Vec::with_capacity(prompts.len());
                    for p in prompts {
                        // Reuse saved password at most once if the server asks for a hidden password prompt.
                        let lower_prompt = p.prompt.to_ascii_lowercase();
                        if !saved_pw_tried
                            && !p.echo
                            && (lower_prompt.contains("password") || lower_prompt.contains("密码"))
                            && let Some(pw) = password.filter(|pw| !pw.is_empty())
                        {
                            saved_pw_tried = true;
                            answers.push(pw.to_owned());
                            continue;
                        }
                        ki_prompted_user = true;
                        let Some(answer) = request_prompt(
                            events,
                            SshPromptKind::KeyboardInteractive {
                                endpoint: endpoint.to_string(),
                                name: name.clone(),
                                instructions: instructions.clone(),
                                prompt: p.prompt.clone(),
                                echo: p.echo,
                            },
                        )
                        .await
                        else {
                            return Err("Authentication cancelled.".into());
                        };
                        answers.push(answer);
                    }
                    match session
                        .authenticate_keyboard_interactive_respond(answers)
                        .await
                    {
                        Ok(next) => state = next,
                        Err(_) => break,
                    }
                }
            }
        }
    }

    // 5. Fallback to interactive password authentication (skip redundant storm if
    //    keyboard-interactive already prompted the user and failed).
    if !ki_prompted_user {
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
    first_hop_proxy: Option<(ProxyKind, &str)>,
    config: &Arc<client::Config>,
    connect_timeout_secs: u16,
    host_key_policy: HostKeyPolicy,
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
        let handler = ClientHandler::for_endpoint(
            jump.host.clone(),
            jump.port,
            events.clone(),
            Arc::clone(&key_error),
            host_key_policy,
            None,
            false,
        );
        let mut session = match current_session.take() {
            None => {
                if let Some((proxy_kind, proxy_addr)) = first_hop_proxy
                    && proxy_kind != ProxyKind::None
                    && !proxy_addr.trim().is_empty()
                {
                    let stream = run_connect_with_timeout(
                        connect_timeout_secs,
                        &key_error,
                        proxy::connect_target_via_proxy(
                            proxy_kind,
                            proxy_addr,
                            &jump.host,
                            jump.port,
                            &jump.username,
                        ),
                    )
                    .await?;
                    run_connect_with_timeout(
                        connect_timeout_secs,
                        &key_error,
                        client::connect_stream(Arc::clone(config), stream, handler),
                    )
                    .await?
                } else {
                    run_connect_with_timeout(
                        connect_timeout_secs,
                        &key_error,
                        client::connect(
                            Arc::clone(config),
                            (jump.host.as_str(), jump.port),
                            handler,
                        ),
                    )
                    .await?
                }
            }
            Some(prev) => {
                let channel = prev
                    .channel_open_direct_tcpip(jump.host.clone(), u32::from(jump.port), "127.0.0.1", 0)
                    .await
                    .map_err(|e| format!("Jump tunnel to {endpoint} failed: {e}"))?;
                run_connect_with_timeout(
                    connect_timeout_secs,
                    &key_error,
                    client::connect_stream(Arc::clone(config), channel.into_stream(), handler),
                )
                .await?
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
    let use_relay = !route.jumps.is_empty() && !relay_commands.is_empty();

    if !use_relay {
        let handle = connect_target_through(
            &resolved,
            &route.jumps,
            route.keep_alive_secs,
            route.connect_timeout_secs,
            route.host_key_policy,
            events,
            None,
        )
        .await?;
        return Ok(McpSshSession::Direct(Arc::new(handle)));
    }

    let config = client_config(route.keep_alive_secs);
    let first_hop_proxy = (resolved.proxy_kind != ProxyKind::None
        && !resolved.proxy_address.trim().is_empty())
    .then_some((resolved.proxy_kind, resolved.proxy_address.as_str()));
    let (jump_ssh, _) = connect_jump_chain(
        &route.jumps,
        &resolved.identity_file,
        first_hop_proxy,
        &config,
        route.connect_timeout_secs,
        route.host_key_policy,
        events,
    )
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

/// Connects for SFTP, port forwarding, and other non-interactive uses.
/// Honours the route resolved from settings: keychain credentials, keepalive,
/// connect timeout, and the host key policy.
pub(crate) async fn connect_target_with_forwarding(
    host: &HostProfile,
    route: &SshRoute,
    events: &Sender<SshUiEvent>,
    forwarded_tx: Option<mpsc::UnboundedSender<russh::Channel<russh::client::Msg>>>,
) -> Result<client::Handle<ClientHandler>, String> {
    if !route.jumps.is_empty() && relay_command_lines(&host.jump_relay_command).next().is_some() {
        return Err(
            "Jump relay commands are only supported in interactive SSH terminal sessions, not SFTP or port forwarding."
                .into(),
        );
    }

    connect_target_through(
        host,
        &route.jumps,
        route.keep_alive_secs,
        route.connect_timeout_secs,
        route.host_key_policy,
        events,
        forwarded_tx,
    )
    .await
}

async fn connect_target_through(
    host: &HostProfile,
    jumps: &[JumpHop],
    keep_alive_secs: u16,
    connect_timeout_secs: u16,
    host_key_policy: HostKeyPolicy,
    events: &Sender<SshUiEvent>,
    forwarded_tx: Option<mpsc::UnboundedSender<russh::Channel<russh::client::Msg>>>,
) -> Result<client::Handle<ClientHandler>, String> {
    let config = client_config(keep_alive_secs);
    let first_hop_proxy = (host.proxy_kind != ProxyKind::None
        && !host.proxy_address.trim().is_empty())
    .then_some((host.proxy_kind, host.proxy_address.as_str()));
    let current_session = connect_jump_chain(
        jumps,
        &host.identity_file,
        first_hop_proxy,
        &config,
        connect_timeout_secs,
        host_key_policy,
        events,
    )
    .await?
    .map(|(session, _)| session);

    let endpoint = host.endpoint();
    let _ = events.send(SshUiEvent::Connecting(endpoint.clone())).await;

    let key_error = Arc::new(Mutex::new(None));
    let handler = ClientHandler::for_endpoint(
        host.address.clone(),
        host.port,
        events.clone(),
        Arc::clone(&key_error),
        host_key_policy,
        forwarded_tx,
        host.forward_agent,
    );

    let mut session = match current_session {
        None if host.proxy_kind != ProxyKind::None && !host.proxy_address.trim().is_empty() => {
            let proxy_stream = run_connect_with_timeout(
                connect_timeout_secs,
                &key_error,
                proxy::connect_via_proxy(host),
            )
            .await?;
            run_connect_with_timeout(
                connect_timeout_secs,
                &key_error,
                client::connect_stream(config, proxy_stream, handler),
            )
            .await?
        }
        None => {
            run_connect_with_timeout(
                connect_timeout_secs,
                &key_error,
                client::connect(config, (host.address.as_str(), host.port), handler),
            )
            .await?
        }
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
            run_connect_with_timeout(
                connect_timeout_secs,
                &key_error,
                client::connect_stream(config, channel.into_stream(), handler),
            )
            .await?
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ChannelLoopStep {
    Continue,
    WaitForClose,
    Break,
}

#[derive(Default)]
pub(super) struct ChannelExitTracker {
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
    let jumps = &route.jumps;
    let relay_commands: Vec<String> = relay_command_lines(&host.jump_relay_command)
        .map(str::to_owned)
        .collect();
    let use_relay = !jumps.is_empty() && !relay_commands.is_empty();

    let (session, jump_endpoint) = if use_relay {
        let config = client_config(route.keep_alive_secs);
        let first_hop_proxy = (host.proxy_kind != ProxyKind::None
            && !host.proxy_address.trim().is_empty())
        .then_some((host.proxy_kind, host.proxy_address.as_str()));
        match connect_jump_chain(
            jumps,
            &host.identity_file,
            first_hop_proxy,
            &config,
            route.connect_timeout_secs,
            route.host_key_policy,
            &events,
        )
        .await
        {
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
        match connect_target_through(
            &host,
            jumps,
            route.keep_alive_secs,
            route.connect_timeout_secs,
            route.host_key_policy,
            &events,
            None,
        )
        .await
        {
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

    if host.forward_agent {
        let _ = channel.agent_forward(false).await;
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

#[cfg(test)]
mod tests;
#[cfg(test)]
mod log_stream_tests;
