//! Herdr Provider: native Rust client and live event subscriber for Herdr's
//! NDJSON socket API (`herdrdev/herdr`).
//!
//! Portus delegates AI agent runtime persistence, multi-agent status tracking
//! (`working` / `blocked` / `done` / `idle`), and cross-client attach flows to
//! Herdr rather than maintaining a separate native hook protocol.

use std::collections::HashMap;
#[cfg(unix)]
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_channel::Sender;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::settings::Language;

static REQ_SEQ: AtomicU64 = AtomicU64::new(1);

const DEFAULT_IO_TIMEOUT: Duration = Duration::from_secs(5);
const RECONNECT_MIN: Duration = Duration::from_secs(2);
const RECONNECT_MAX: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HerdrAgentStatus {
    Idle,
    Working,
    Blocked,
    Done,
    #[default]
    #[serde(other)]
    Unknown,
}

impl HerdrAgentStatus {
    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::Working => language.text("Working", "运行中"),
            Self::Blocked => language.text("Needs input", "待确认"),
            Self::Done => language.text("Done", "已完成"),
            Self::Idle => language.text("Idle", "空闲"),
            Self::Unknown => language.text("Unknown", "未知"),
        }
    }

    pub fn needs_attention(self) -> bool {
        matches!(self, Self::Blocked)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HerdrWorkspace {
    #[serde(alias = "workspace_id", default)]
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HerdrPane {
    #[serde(alias = "pane_id", default)]
    pub id: String,
    #[serde(default)]
    pub workspace_id: String,
    #[serde(default)]
    pub tab_id: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub foreground_cwd: Option<String>,
    #[serde(default)]
    pub focused: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HerdrAgent {
    #[serde(default)]
    pub terminal_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub display_agent: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub terminal_title: Option<String>,
    #[serde(default)]
    pub agent_status: HerdrAgentStatus,
    #[serde(default)]
    pub workspace_id: String,
    #[serde(default)]
    pub tab_id: String,
    #[serde(default)]
    pub pane_id: String,
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub foreground_cwd: Option<String>,
    #[serde(default)]
    pub state_change_seq: u64,
}

impl HerdrAgent {
    pub fn display_name(&self) -> String {
        self.name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.display_agent.as_deref().filter(|s| !s.trim().is_empty()))
            .or_else(|| self.agent.as_deref().filter(|s| !s.trim().is_empty()))
            .or_else(|| self.title.as_deref().filter(|s| !s.trim().is_empty()))
            .unwrap_or(&self.pane_id)
            .to_owned()
    }

    pub fn kind_label(&self) -> String {
        self.display_agent
            .as_deref()
            .or(self.agent.as_deref())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("agent")
            .to_owned()
    }

    pub fn effective_cwd(&self) -> Option<&str> {
        self.foreground_cwd
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.cwd.as_deref().filter(|s| !s.trim().is_empty()))
    }

    pub fn target_ref(&self) -> String {
        if !self.pane_id.is_empty() {
            self.pane_id.clone()
        } else if let Some(name) = self.name.as_deref().filter(|s| !s.trim().is_empty()) {
            name.to_owned()
        } else {
            self.terminal_id.clone()
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct HerdrSnapshot {
    pub connected: bool,
    pub binary_path: Option<PathBuf>,
    pub socket_path: PathBuf,
    pub version: Option<String>,
    pub protocol: Option<u32>,
    pub workspaces: Vec<HerdrWorkspace>,
    pub panes: Vec<HerdrPane>,
    pub agents: Vec<HerdrAgent>,
    pub last_error: Option<String>,
}

impl HerdrSnapshot {
    pub fn attention_count(&self) -> usize {
        self.agents
            .iter()
            .filter(|a| a.agent_status.needs_attention())
            .count()
    }

    #[allow(dead_code)]
    pub fn working_count(&self) -> usize {
        self.agents
            .iter()
            .filter(|a| a.agent_status == HerdrAgentStatus::Working)
            .count()
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub enum HerdrUiEvent {
    Changed,
    AgentAttention {
        pane_id: String,
        agent_name: String,
        status: HerdrAgentStatus,
        cwd: Option<String>,
    },
}

/// Resolves the Herdr socket path following Herdr's own precedence:
/// 1. Explicit custom path (from settings)
/// 2. `HERDR_SOCKET_PATH` environment variable
/// 3. `~/.config/herdr/[sessions/<name>/]herdr.sock` (or platform config dir fallback)
pub fn resolve_socket_path(custom_socket: Option<&str>, session_name: Option<&str>) -> PathBuf {
    if let Some(custom) = custom_socket.map(str::trim).filter(|s| !s.is_empty()) {
        return expand_home(custom);
    }
    if let Ok(env_path) = std::env::var("HERDR_SOCKET_PATH")
        && !env_path.trim().is_empty()
    {
        return PathBuf::from(env_path.trim());
    }
    let session = session_name
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "default")
        .map(str::to_owned)
        .or_else(|| {
            std::env::var("HERDR_SESSION")
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty() && s != "default")
        });

    let xdg_base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")));
    let platform_base = dirs::config_dir();

    let sock_for = |base: &Path| -> PathBuf {
        let root = base.join("herdr");
        match session.as_deref() {
            Some(name) => root.join("sessions").join(name).join("herdr.sock"),
            None => root.join("herdr.sock"),
        }
    };

    if let Some(ref xdg) = xdg_base {
        let candidate = sock_for(xdg);
        if candidate.exists() {
            return candidate;
        }
    }
    if let Some(ref platform) = platform_base {
        let candidate = sock_for(platform);
        if candidate.exists() {
            return candidate;
        }
    }
    xdg_base
        .or(platform_base)
        .map(|b| sock_for(&b))
        .unwrap_or_else(|| PathBuf::from("/tmp/herdr.sock"))
}

fn expand_home(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

/// Locates the `herdr` CLI binary on the local machine.
pub fn find_herdr_binary() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) { "herdr.exe" } else { "herdr" };
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let mut extras = Vec::new();
    if let Some(home) = dirs::home_dir() {
        extras.push(home.join(".cargo/bin").join(exe_name));
        extras.push(home.join(".local/bin").join(exe_name));
    }
    #[cfg(unix)]
    {
        extras.push(PathBuf::from("/opt/homebrew/bin/herdr"));
        extras.push(PathBuf::from("/usr/local/bin/herdr"));
    }
    extras.into_iter().find(|p| p.is_file())
}

#[derive(Clone, Debug)]
pub struct HerdrClient {
    socket_path: PathBuf,
}

impl HerdrClient {
    pub fn new(socket_path: PathBuf) -> Self {
        Self { socket_path }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        self.request_with_timeout(method, params, DEFAULT_IO_TIMEOUT)
    }

    #[cfg(unix)]
    pub fn request_with_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        use std::os::unix::net::UnixStream;

        let mut stream = UnixStream::connect(&self.socket_path).map_err(|e| {
            format!(
                "Could not connect to Herdr socket {}: {e}",
                self.socket_path.display()
            )
        })?;
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));

        let req_id = format!("portus-{}", REQ_SEQ.fetch_add(1, Ordering::Relaxed));
        let payload = json!({
            "id": req_id,
            "method": method,
            "params": params,
        });
        let encoded = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        stream
            .write_all(encoded.as_bytes())
            .and_then(|_| stream.write_all(b"\n"))
            .and_then(|_| stream.flush())
            .map_err(|e| format!("Herdr write failed: {e}"))?;

        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("Herdr read failed: {e}"))?;
        if n == 0 {
            return Err("Herdr closed connection without a response.".into());
        }
        parse_herdr_response(&line)
    }

    #[cfg(not(unix))]
    pub fn request_with_timeout(
        &self,
        _method: &str,
        _params: Value,
        _timeout: Duration,
    ) -> Result<Value, String> {
        Err("Herdr Unix socket provider is currently supported on macOS and Linux.".into())
    }

    #[allow(dead_code)]
    pub fn ping(&self) -> Result<(Option<String>, Option<u32>), String> {
        let res = self.request("ping", json!({}))?;
        let version = res
            .get("version")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let protocol = res
            .get("protocol")
            .and_then(Value::as_u64)
            .map(|v| v as u32);
        Ok((version, protocol))
    }

    pub fn session_snapshot(&self) -> Result<HerdrSnapshot, String> {
        let res = self.request("session.snapshot", json!({}))?;
        let mut snap = HerdrSnapshot {
            connected: true,
            binary_path: find_herdr_binary(),
            socket_path: self.socket_path.clone(),
            version: res
                .get("version")
                .and_then(Value::as_str)
                .map(str::to_owned),
            protocol: res
                .get("protocol")
                .and_then(Value::as_u64)
                .map(|v| v as u32),
            workspaces: parse_vec_field(&res, "workspaces"),
            panes: parse_vec_field(&res, "panes"),
            agents: parse_vec_field(&res, "agents"),
            last_error: None,
        };
        if snap.agents.is_empty()
            && let Ok(agents_res) = self.request("agent.list", json!({}))
        {
            snap.agents = parse_vec_field(&agents_res, "agents");
        }
        Ok(snap)
    }

    pub fn prompt_agent(&self, target: &str, text: &str) -> Result<Value, String> {
        self.request(
            "agent.prompt",
            json!({
                "target": target,
                "text": text,
            }),
        )
    }

    #[allow(dead_code)]
    pub fn send_keys(&self, target: &str, keys: &[&str]) -> Result<Value, String> {
        self.request(
            "agent.send_keys",
            json!({
                "target": target,
                "keys": keys,
            }),
        )
    }

    #[allow(dead_code)]
    pub fn focus_agent(&self, target: &str) -> Result<Value, String> {
        self.request("agent.focus", json!({ "target": target }))
    }

    pub fn start_agent(
        &self,
        name: &str,
        kind: &str,
        pane_id: &str,
        args: &[String],
    ) -> Result<Value, String> {
        self.request(
            "agent.start",
            json!({
                "name": name,
                "kind": kind,
                "pane_id": pane_id,
                "args": args,
            }),
        )
    }

    pub fn create_workspace(&self, cwd: &str, label: Option<&str>) -> Result<Value, String> {
        let mut params = json!({ "cwd": cwd });
        if let Some(label) = label.filter(|s| !s.trim().is_empty()) {
            params["label"] = json!(label);
        }
        self.request("workspace.create", params)
    }

    #[allow(dead_code)]
    pub fn create_worktree(
        &self,
        workspace_id: Option<&str>,
        branch: &str,
        base: Option<&str>,
    ) -> Result<Value, String> {
        let mut params = json!({ "branch": branch });
        if let Some(ws) = workspace_id.filter(|s| !s.trim().is_empty()) {
            params["workspace_id"] = json!(ws);
        }
        if let Some(base) = base.filter(|s| !s.trim().is_empty()) {
            params["base"] = json!(base);
        }
        self.request("worktree.create", params)
    }

    #[allow(dead_code)]
    pub fn read_pane(&self, pane_id: &str, lines: u32) -> Result<String, String> {
        let res = self.request(
            "pane.read",
            json!({
                "pane_id": pane_id,
                "source": "recent",
                "lines": lines,
                "strip_ansi": true,
            }),
        )?;
        Ok(res
            .get("content")
            .or_else(|| res.get("text"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned())
    }

    pub fn close_pane(&self, pane_id: &str) -> Result<Value, String> {
        self.request("pane.close", json!({ "pane_id": pane_id }))
    }
}

fn parse_herdr_response(line: &str) -> Result<Value, String> {
    let val: Value =
        serde_json::from_str(line.trim()).map_err(|e| format!("Invalid Herdr JSON: {e}"))?;
    if let Some(err) = val.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Unknown Herdr API error");
        return Err(msg.to_owned());
    }
    if val.get("ok").and_then(Value::as_bool) == Some(false) {
        let msg = val
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Herdr request failed");
        return Err(msg.to_owned());
    }
    Ok(val.get("result").cloned().unwrap_or(val))
}

fn parse_vec_field<T: for<'de> Deserialize<'de>>(val: &Value, key: &str) -> Vec<T> {
    val.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| serde_json::from_value::<T>(item.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Manages the live Herdr daemon connection, caches the latest snapshot, and
/// pushes attention / update events to the Portus Workspace.
pub struct HerdrManager {
    snapshot: Mutex<HerdrSnapshot>,
    config: Mutex<(Option<String>, Option<String>)>,
    events: Option<Sender<HerdrUiEvent>>,
    refresh_flag: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
}

impl HerdrManager {
    pub fn start(
        custom_socket: Option<String>,
        session_name: Option<String>,
        events: Option<Sender<HerdrUiEvent>>,
    ) -> Arc<Self> {
        let socket_path = resolve_socket_path(custom_socket.as_deref(), session_name.as_deref());
        let initial = HerdrSnapshot {
            connected: false,
            binary_path: find_herdr_binary(),
            socket_path,
            version: None,
            protocol: None,
            workspaces: Vec::new(),
            panes: Vec::new(),
            agents: Vec::new(),
            last_error: None,
        };
        let mgr = Arc::new(Self {
            snapshot: Mutex::new(initial),
            config: Mutex::new((custom_socket, session_name)),
            events,
            refresh_flag: Arc::new(AtomicBool::new(true)),
            stopped: Arc::new(AtomicBool::new(false)),
        });
        let bg = Arc::clone(&mgr);
        std::thread::Builder::new()
            .name("portus-herdr-provider".into())
            .spawn(move || bg.run_loop())
            .ok();
        mgr
    }

    pub fn snapshot(&self) -> HerdrSnapshot {
        self.snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn client(&self) -> HerdrClient {
        let (custom, session) = self
            .config
            .lock()
            .map(|g| g.clone())
            .unwrap_or((None, None));
        HerdrClient::new(resolve_socket_path(custom.as_deref(), session.as_deref()))
    }

    pub fn update_config(&self, custom_socket: Option<String>, session_name: Option<String>) {
        if let Ok(mut cfg) = self.config.lock() {
            *cfg = (custom_socket, session_name);
        }
        self.refresh_flag.store(true, Ordering::Release);
    }

    pub fn request_refresh(&self) {
        self.refresh_flag.store(true, Ordering::Release);
    }

    /// Builds argv for opening an attached Herdr session inside a Portus terminal tab.
    pub fn attach_command(&self, target: Option<&str>) -> (String, Vec<String>) {
        let bin = self
            .snapshot()
            .binary_path
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "herdr".to_owned());
        let args = match target.map(str::trim).filter(|s| !s.is_empty()) {
            Some(t) => vec!["agent".into(), "attach".into(), t.to_owned()],
            None => Vec::new(),
        };
        (bin, args)
    }

    /// Builds argv for spawning a new coding agent managed by Herdr in `cwd`.
    pub fn launch_workspace_and_agent(
        &self,
        cwd: &str,
        label: Option<&str>,
        agent_kind: Option<&str>,
    ) -> Result<Option<String>, String> {
        let client = self.client();
        let created = client.create_workspace(cwd, label)?;
        let pane_id = created
            .get("pane_id")
            .or_else(|| created.get("focused_pane_id"))
            .or_else(|| {
                created
                    .get("panes")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(|p| p.get("pane_id").or_else(|| p.get("id")))
            })
            .and_then(Value::as_str)
            .map(str::to_owned);

        if let (Some(kind), Some(pid)) = (
            agent_kind.map(str::trim).filter(|s| !s.is_empty()),
            pane_id.as_deref(),
        ) {
            let name = label
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(kind);
            let _ = client.start_agent(name, kind, pid, &[]);
        }
        self.request_refresh();
        Ok(pane_id)
    }

    fn emit(&self, ev: HerdrUiEvent) {
        if let Some(tx) = &self.events {
            let _ = tx.try_send(ev);
        }
    }

    fn apply_snapshot(
        &self,
        next: HerdrSnapshot,
        prev_states: &mut HashMap<String, HerdrAgentStatus>,
    ) {
        let mut attention_events = Vec::new();
        for agent in &next.agents {
            let key = agent.target_ref();
            let prev = prev_states.get(&key).copied();
            if agent.agent_status == HerdrAgentStatus::Blocked
                && prev != Some(HerdrAgentStatus::Blocked)
            {
                attention_events.push(HerdrUiEvent::AgentAttention {
                    pane_id: key.clone(),
                    agent_name: agent.display_name(),
                    status: HerdrAgentStatus::Blocked,
                    cwd: agent.effective_cwd().map(str::to_owned),
                });
            } else if agent.agent_status == HerdrAgentStatus::Done
                && prev == Some(HerdrAgentStatus::Working)
            {
                attention_events.push(HerdrUiEvent::AgentAttention {
                    pane_id: key.clone(),
                    agent_name: agent.display_name(),
                    status: HerdrAgentStatus::Done,
                    cwd: agent.effective_cwd().map(str::to_owned),
                });
            }
            prev_states.insert(key, agent.agent_status);
        }
        prev_states.retain(|k, _| next.agents.iter().any(|a| a.target_ref() == *k));

        if let Ok(mut guard) = self.snapshot.lock() {
            *guard = next;
        }
        self.emit(HerdrUiEvent::Changed);
        for ev in attention_events {
            self.emit(ev);
        }
    }

    fn run_loop(&self) {
        let mut prev_states: HashMap<String, HerdrAgentStatus> = HashMap::new();
        let mut backoff = RECONNECT_MIN;

        while !self.stopped.load(Ordering::Acquire) {
            let client = self.client();
            let sock = client.socket_path().to_path_buf();
            match client.session_snapshot() {
                Ok(snap) => {
                    backoff = RECONNECT_MIN;
                    self.refresh_flag.store(false, Ordering::Release);
                    self.apply_snapshot(snap, &mut prev_states);
                    #[cfg(unix)]
                    self.subscribe_until_disconnect(&client, &mut prev_states);
                    #[cfg(not(unix))]
                    std::thread::sleep(Duration::from_secs(3));
                }
                Err(err) => {
                    let disconnected = HerdrSnapshot {
                        connected: false,
                        binary_path: find_herdr_binary(),
                        socket_path: sock,
                        version: None,
                        protocol: None,
                        workspaces: Vec::new(),
                        panes: Vec::new(),
                        agents: Vec::new(),
                        last_error: Some(err),
                    };
                    if let Ok(mut guard) = self.snapshot.lock() {
                        let was_connected = guard.connected;
                        *guard = disconnected;
                        if was_connected {
                            self.emit(HerdrUiEvent::Changed);
                        }
                    }
                    // Sleep in small ticks so manual refresh wakes promptly.
                    let mut slept = Duration::ZERO;
                    while slept < backoff && !self.stopped.load(Ordering::Acquire) {
                        if self.refresh_flag.swap(false, Ordering::AcqRel) {
                            break;
                        }
                        let step = Duration::from_millis(250);
                        std::thread::sleep(step);
                        slept += step;
                    }
                    backoff = (backoff * 2).min(RECONNECT_MAX);
                }
            }
        }
    }

    #[cfg(unix)]
    fn subscribe_until_disconnect(
        &self,
        client: &HerdrClient,
        prev_states: &mut HashMap<String, HerdrAgentStatus>,
    ) {
        use std::os::unix::net::UnixStream;

        let Ok(mut stream) = UnixStream::connect(client.socket_path()) else {
            return;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(DEFAULT_IO_TIMEOUT));

        let req = json!({
            "id": format!("portus-sub-{}", REQ_SEQ.fetch_add(1, Ordering::Relaxed)),
            "method": "events.subscribe",
            "params": {
                "subscriptions": [
                    { "type": "workspace.created" },
                    { "type": "workspace.updated" },
                    { "type": "workspace.closed" },
                    { "type": "pane.created" },
                    { "type": "pane.updated" },
                    { "type": "pane.closed" },
                    { "type": "pane.exited" },
                    { "type": "pane.agent_detected" }
                ]
            }
        });
        let Ok(encoded) = serde_json::to_string(&req) else {
            return;
        };
        if stream
            .write_all(encoded.as_bytes())
            .and_then(|_| stream.write_all(b"\n"))
            .and_then(|_| stream.flush())
            .is_err()
        {
            return;
        }

        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        let mut idle_ticks: u32 = 0;

        while !self.stopped.load(Ordering::Acquire) {
            // Reconnect immediately if settings switched to a different socket path.
            if self.client().socket_path() != client.socket_path() {
                break;
            }
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break, // EOF -> daemon restarted or closed
                Ok(_) => {
                    idle_ticks = 0;
                    if let Ok(snap) = client.session_snapshot() {
                        self.apply_snapshot(snap, prev_states);
                    }
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    idle_ticks += 1;
                    // Also poll periodically (every ~6s) or on explicit refresh so
                    // status transitions like working->blocked never get missed.
                    if self.refresh_flag.swap(false, Ordering::AcqRel) || idle_ticks >= 3 {
                        idle_ticks = 0;
                        match client.session_snapshot() {
                            Ok(snap) => self.apply_snapshot(snap, prev_states),
                            Err(_) => break,
                        }
                    }
                }
                Err(_) => break,
            }
        }
    }
}

impl Drop for HerdrManager {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn client_talks_herdr_ndjson_protocol_and_parses_snapshot() {
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("herdr.sock");
        let listener = UnixListener::bind(&sock).unwrap();

        let server = std::thread::spawn(move || {
            for stream in listener.incoming().flatten().take(3) {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    continue;
                }
                let req: Value = serde_json::from_str(&line).unwrap();
                let id = req["id"].as_str().unwrap_or("");
                let method = req["method"].as_str().unwrap_or("");
                let resp = match method {
                    "ping" => json!({
                        "id": id,
                        "ok": true,
                        "result": { "version": "0.9.5", "protocol": 2 }
                    }),
                    "session.snapshot" => json!({
                        "id": id,
                        "ok": true,
                        "result": {
                            "version": "0.9.5",
                            "protocol": 2,
                            "workspaces": [{ "id": "w1", "label": "portus", "cwd": "/repo" }],
                            "panes": [{ "id": "w1:p1", "workspace_id": "w1", "tab_id": "w1:t1", "cwd": "/repo", "focused": true }],
                            "agents": [{
                                "terminal_id": "t1",
                                "name": "claude-refactor",
                                "agent": "claude",
                                "agent_status": "blocked",
                                "workspace_id": "w1",
                                "tab_id": "w1:t1",
                                "pane_id": "w1:p1",
                                "focused": true,
                                "cwd": "/repo"
                            }]
                        }
                    }),
                    "agent.prompt" => json!({
                        "id": id,
                        "ok": true,
                        "result": { "sent": true }
                    }),
                    _ => json!({
                        "id": id,
                        "ok": false,
                        "error": { "code": "unknown", "message": "unsupported" }
                    }),
                };
                let mut w = &stream;
                let _ = writeln!(w, "{resp}");
            }
        });

        let client = HerdrClient::new(sock);
        let (ver, proto) = client.ping().unwrap();
        assert_eq!(ver.as_deref(), Some("0.9.5"));
        assert_eq!(proto, Some(2));

        let snap = client.session_snapshot().unwrap();
        assert!(snap.connected);
        assert_eq!(snap.workspaces.len(), 1);
        assert_eq!(snap.agents.len(), 1);
        assert_eq!(snap.agents[0].display_name(), "claude-refactor");
        assert_eq!(snap.agents[0].agent_status, HerdrAgentStatus::Blocked);
        assert_eq!(snap.attention_count(), 1);

        let prompted = client.prompt_agent("w1:p1", "Proceed with merge").unwrap();
        assert_eq!(prompted["sent"], true);
        let _ = server.join();
    }

    #[test]
    fn status_transitions_emit_attention_only_on_entering_blocked_or_done() {
        let (tx, rx) = async_channel::unbounded();
        let mgr = HerdrManager {
            snapshot: Mutex::new(HerdrSnapshot::default()),
            config: Mutex::new((None, None)),
            events: Some(tx),
            refresh_flag: Arc::new(AtomicBool::new(false)),
            stopped: Arc::new(AtomicBool::new(true)),
        };
        let mut prev = HashMap::new();
        let make_snap = |status| HerdrSnapshot {
            connected: true,
            agents: vec![HerdrAgent {
                name: Some("codex-fix".into()),
                pane_id: "w1:p2".into(),
                agent_status: status,
                ..Default::default()
            }],
            ..Default::default()
        };

        mgr.apply_snapshot(make_snap(HerdrAgentStatus::Working), &mut prev);
        assert!(matches!(rx.try_recv().unwrap(), HerdrUiEvent::Changed));
        assert!(rx.try_recv().is_err());

        mgr.apply_snapshot(make_snap(HerdrAgentStatus::Blocked), &mut prev);
        assert!(matches!(rx.try_recv().unwrap(), HerdrUiEvent::Changed));
        assert!(matches!(
            rx.try_recv().unwrap(),
            HerdrUiEvent::AgentAttention {
                status: HerdrAgentStatus::Blocked,
                ..
            }
        ));

        // Repeated Blocked does not spam attention
        mgr.apply_snapshot(make_snap(HerdrAgentStatus::Blocked), &mut prev);
        assert!(matches!(rx.try_recv().unwrap(), HerdrUiEvent::Changed));
        assert!(rx.try_recv().is_err());

        // Working -> Done notifies
        mgr.apply_snapshot(make_snap(HerdrAgentStatus::Working), &mut prev);
        let _ = rx.try_recv();
        mgr.apply_snapshot(make_snap(HerdrAgentStatus::Done), &mut prev);
        assert!(matches!(rx.try_recv().unwrap(), HerdrUiEvent::Changed));
        assert!(matches!(
            rx.try_recv().unwrap(),
            HerdrUiEvent::AgentAttention {
                status: HerdrAgentStatus::Done,
                ..
            }
        ));
    }
}
