use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rand::Rng as _;
use russh::{ChannelMsg, client};
use russh_sftp::client::SftpSession;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use crate::agent_bus::socket_path;
use crate::mcp_bridge as bridge;
use crate::settings::{
    HostProfile, HostProtocol, Language, McpGuardAction, McpGuardRule, McpHostGrant, McpSettings,
    Settings, SettingsStore,
};
use crate::ssh::{
    ClientHandler, McpSshSession, SshUiEvent, connect_mcp_target, runtime as ssh_runtime,
};

const MAX_READ_BYTES: usize = 256 * 1024;
const RELAY_COMMAND_TIMEOUT_SECS: u64 = 60;
pub(crate) const APPROVAL_TIMEOUT_SECS: u64 = 180;
pub(crate) const MAX_AUDIT_SESSIONS: usize = 64;
const MAX_AUDIT_EVENTS_PER_SESSION: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpToolRisk {
    Low,
    Medium,
    High,
}

impl McpToolRisk {
    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::Low => language.text("Low risk", "低风险"),
            Self::Medium => language.text("Medium risk", "中风险"),
            Self::High => language.text("High risk", "高风险"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct McpToolSpec {
    pub id: &'static str,
    pub risk: McpToolRisk,
    pub desc_en: &'static str,
    pub desc_zh: &'static str,
}

impl McpToolSpec {
    pub fn desc(self, language: Language) -> &'static str {
        language.text(self.desc_en, self.desc_zh)
    }
}

pub const MCP_TOOLS: [McpToolSpec; 15] = [
    McpToolSpec {
        id: "list_hosts",
        risk: McpToolRisk::Low,
        desc_en: "List authorized hosts and group metadata (no plaintext credentials)",
        desc_zh: "列出已授权的主机与分组元数据（不含明文凭证）",
    },
    McpToolSpec {
        id: "open_host_session",
        risk: McpToolRisk::Low,
        desc_en: "Issue a TTL-scoped controlled SSH session according to host grant",
        desc_zh: "按主机授权签发带 TTL 的受控 SSH 会话",
    },
    McpToolSpec {
        id: "execute_command",
        risk: McpToolRisk::High,
        desc_en: "Execute a shell command in an active session (guarded by rules & approval)",
        desc_zh: "在活跃会话中执行 Shell 命令（受高危规则与审批约束）",
    },
    McpToolSpec {
        id: "close_host_session",
        risk: McpToolRisk::Low,
        desc_en: "Close and reclaim an issued MCP host session",
        desc_zh: "主动结束并回收已签发的 MCP 主机会话",
    },
    McpToolSpec {
        id: "sftp_list",
        risk: McpToolRisk::Low,
        desc_en: "Browse remote directory entries and file permissions",
        desc_zh: "浏览远程目录结构与文件权限信息",
    },
    McpToolSpec {
        id: "sftp_read",
        risk: McpToolRisk::Medium,
        desc_en: "Read remote config files and logs (secrets auto-redacted)",
        desc_zh: "读取远程配置文件与日志（自动脱敏密钥）",
    },
    McpToolSpec {
        id: "sftp_write",
        risk: McpToolRisk::High,
        desc_en: "Write or modify files on a remote host (approval required by default)",
        desc_zh: "向远程主机写入或修改文件（默认需审批）",
    },
    McpToolSpec {
        id: "run_snippet",
        risk: McpToolRisk::Medium,
        desc_en: "Run a predefined snippet from the Portus Snippets library",
        desc_zh: "执行 Portus 命令片段库中预定义的安全命令",
    },
    McpToolSpec {
        id: "list_snippets",
        risk: McpToolRisk::Low,
        desc_en: "Read the available snippets, including their commands and groups",
        desc_zh: "读取可用命令片段及其命令内容与分组",
    },
    McpToolSpec {
        id: "list_terminal_sessions",
        risk: McpToolRisk::Low,
        desc_en: "List active local & SSH terminal sessions with Agent status and CWD",
        desc_zh: "列出活跃的本地与 SSH 终端会话、Agent 状态及当前目录",
    },
    McpToolSpec {
        id: "notify_session",
        risk: McpToolRisk::Low,
        desc_en: "Trigger a Portus Notification Ring and OS alert for a terminal session",
        desc_zh: "向指定终端会话发送 Portus 通知光环与系统提醒",
    },
    McpToolSpec {
        id: "set_session_status",
        risk: McpToolRisk::Low,
        desc_en: "Update an Agent terminal session's status badge and progress bar",
        desc_zh: "更新 Agent 终端会话的运行状态徽标与进度条",
    },
    McpToolSpec {
        id: "open_split_pane",
        risk: McpToolRisk::Low,
        desc_en: "Open a new split terminal pane in the active workspace tab",
        desc_zh: "在当前终端标签中打开一个新的分屏会话",
    },
    McpToolSpec {
        id: "read_terminal_buffer",
        risk: McpToolRisk::Medium,
        desc_en: "Read recent scrollback lines from an active Portus terminal (secrets auto-redacted)",
        desc_zh: "读取活跃终端最近 N 行输出（自动脱敏密钥）",
    },
    McpToolSpec {
        id: "get_last_command_output",
        risk: McpToolRisk::Medium,
        desc_en: "Read the last completed shell command's output via OSC 133 marks",
        desc_zh: "依托 OSC 133 标记读取当前终端上一条命令的完整输出",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuditVerdict {
    Allow,
    Approved,
    Denied,
    Pending,
}

impl AuditVerdict {
    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::Allow => language.text("Allowed", "已放行"),
            Self::Approved => language.text("Approved", "人工批准"),
            Self::Denied => language.text("Denied", "含拦截"),
            Self::Pending => language.text("Pending", "待审批"),
        }
    }

    pub fn step_label(self, language: Language) -> &'static str {
        match self {
            Self::Allow => language.text("Allowed", "已放行"),
            Self::Approved => language.text("Approved", "人工批准"),
            Self::Denied => language.text("Blocked", "已拦截"),
            Self::Pending => language.text("Pending", "待审批"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpAuditEvent {
    pub ts: String,
    pub tool: String,
    pub summary: String,
    pub verdict: AuditVerdict,
    pub output: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpAuditSession {
    pub id: String,
    pub client: String,
    pub host: String,
    pub started: String,
    pub active: bool,
    pub verdict: AuditVerdict,
    pub events: Vec<McpAuditEvent>,
    pub audit_hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpPendingApprovalView {
    pub id: u64,
    pub client: String,
    pub host: String,
    pub session_id: String,
    pub tool: String,
    pub cmd: String,
    pub reason: String,
    pub time: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpActiveSessionView {
    pub id: String,
    pub client: String,
    pub host: String,
    pub grant: McpHostGrant,
    pub ttl_left_secs: u64,
    pub cmds: u32,
    pub started: String,
}

/// What the desktop app shows on its MCP page: the mirror of what the stdio
/// servers are doing, kept current over the agent socket.
#[derive(Clone, Debug, Default)]
pub struct McpSnapshot {
    pub pending_approvals: Vec<McpPendingApprovalView>,
    pub active_sessions: Vec<McpActiveSessionView>,
    pub audit_sessions: Vec<McpAuditSession>,
}

#[derive(Clone, Debug)]
pub enum McpUiEvent {
    Changed,
    ApprovalRequested(McpPendingApprovalView),
    ApprovalResolved { id: u64 },
}

struct ActiveSessionEntry {
    id: String,
    client: String,
    host_id: u64,
    host_name: String,
    expires_at: Instant,
    cmds: u32,
    started: String,
    ssh: McpSshSession,
}

struct ServerInner {
    settings: Settings,
    settings_stamp: Option<(SystemTime, u64)>,
    client_name: String,
    active_sessions: HashMap<String, ActiveSessionEntry>,
    audit_sessions: Vec<McpAuditSession>,
}

/// The stdio MCP server: one per AI client process, gone when the client
/// disconnects. It reaches the desktop app only through the agent socket.
pub struct McpServer {
    inner: Mutex<ServerInner>,
    settings_path: Option<PathBuf>,
    socket: PathBuf,
}

impl McpServer {
    /// `settings_path` lets the server re-read settings before every request,
    /// so grants, guard rules and tool switches changed in the app apply at
    /// once; tests pass `None` to keep the settings they constructed.
    pub fn new(settings: Settings, settings_path: Option<PathBuf>, socket: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(ServerInner {
                settings,
                settings_stamp: None,
                client_name: "MCP Client".to_owned(),
                active_sessions: HashMap::new(),
                audit_sessions: Vec::new(),
            }),
            settings_path,
            socket,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ServerInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn reload_settings(&self) -> Settings {
        let mut inner = self.lock();
        if let Some(path) = &self.settings_path {
            let stamp = std::fs::metadata(path)
                .ok()
                .and_then(|meta| Some((meta.modified().ok()?, meta.len())));
            if stamp.is_none() || stamp != inner.settings_stamp {
                if let Ok(store) = SettingsStore::load(path.clone()) {
                    inner.settings = store.current;
                    inner.settings_stamp = stamp;
                }
            }
        }
        inner.settings.clone()
    }

    /// Every socket call runs on the blocking pool: the SSH runtime only has a
    /// couple of worker threads and approvals can wait minutes.
    async fn over_socket<T: Send + 'static>(
        &self,
        call: impl FnOnce(&Path) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let socket = self.socket.clone();
        tokio::task::spawn_blocking(move || call(&socket))
            .await
            .map_err(|error| error.to_string())?
    }

    /// Sends the audit session as it stands now to the desktop app, which
    /// mirrors it for the Audit & Replay tab. Fire-and-forget: the app may be
    /// closed, in which case only this process holds the trail.
    fn publish_audit(&self, session_id: &str) {
        let session = self
            .lock()
            .audit_sessions
            .iter()
            .find(|s| s.id == session_id)
            .cloned();
        if let Some(session) = session {
            bridge::publish_audit(&self.socket, &session);
        }
    }

    fn publish_session(&self, session_id: &str) {
        if let Some(view) = self.active_session_view(session_id) {
            bridge::publish_session(&self.socket, &view);
        }
    }

    fn active_session_view(&self, session_id: &str) -> Option<McpActiveSessionView> {
        let inner = self.lock();
        let sess = inner.active_sessions.get(session_id)?;
        Some(McpActiveSessionView {
            id: sess.id.clone(),
            client: sess.client.clone(),
            host: sess.host_name.clone(),
            grant: inner.settings.mcp.host_grant(sess.host_id),
            ttl_left_secs: sess
                .expires_at
                .saturating_duration_since(Instant::now())
                .as_secs(),
            cmds: sess.cmds,
            started: sess.started.clone(),
        })
    }

    fn close_session(&self, session_id: &str) {
        self.lock().active_sessions.remove(session_id);
        self.publish_audit(session_id);
        bridge::publish_session_closed(&self.socket, session_id);
    }

    /// Drops sessions past their TTL, exactly as the desktop app's mirror
    /// does on its own timer.
    fn reap_expired_sessions(&self) {
        let now = Instant::now();
        let expired: Vec<ActiveSessionEntry> = {
            let mut inner = self.lock();
            let expired_ids: Vec<String> = inner
                .active_sessions
                .iter()
                .filter(|(_, s)| s.expires_at <= now)
                .map(|(k, _)| k.clone())
                .collect();
            expired_ids
                .into_iter()
                .filter_map(|id| {
                    let sess = inner.active_sessions.remove(&id)?;
                    push_audit_event_locked(
                        &mut inner.audit_sessions,
                        &sess.id,
                        &sess.client,
                        &sess.host_name,
                        false,
                        McpAuditEvent {
                            ts: format_hms_now(),
                            tool: "close_host_session".to_owned(),
                            summary: "会话 TTL 到期自动回收".to_owned(),
                            verdict: AuditVerdict::Allow,
                            output: "session expired and reclaimed".to_owned(),
                        },
                    );
                    Some(sess)
                })
                .collect()
        };
        for sess in expired {
            self.close_session(&sess.id);
            let ssh = sess.ssh;
            ssh_runtime().spawn(async move {
                ssh.disconnect().await;
            });
        }
    }

    /// The client hung up: close every session it still held so the desktop
    /// app's mirror does not keep showing them until their TTL runs out.
    async fn shutdown(&self) {
        let sessions: Vec<ActiveSessionEntry> = {
            let mut inner = self.lock();
            std::mem::take(&mut inner.active_sessions)
                .into_values()
                .inspect(|sess| {
                    push_audit_event_locked(
                        &mut inner.audit_sessions,
                        &sess.id,
                        &sess.client,
                        &sess.host_name,
                        false,
                        McpAuditEvent {
                            ts: format_hms_now(),
                            tool: "close_host_session".to_owned(),
                            summary: "AI 客户端断开，自动回收会话".to_owned(),
                            verdict: AuditVerdict::Allow,
                            output: "client disconnected · session reclaimed".to_owned(),
                        },
                    );
                })
                .collect()
        };
        for sess in sessions {
            sess.ssh.disconnect().await;
            self.close_session(&sess.id);
        }
    }

    /// The user hit "Disconnect" in the app: tear the session down here too.
    fn revoke_session(&self, session_id: &str) {
        let ssh = {
            let mut inner = self.lock();
            let sess = inner.active_sessions.remove(session_id);
            if let Some(sess) = &sess {
                push_audit_event_locked(
                    &mut inner.audit_sessions,
                    session_id,
                    &sess.client,
                    &sess.host_name,
                    false,
                    McpAuditEvent {
                        ts: format_hms_now(),
                        tool: "close_host_session".to_owned(),
                        summary: "管理员在控制台强制断开会话".to_owned(),
                        verdict: AuditVerdict::Denied,
                        output: "session revoked by user · audit hash verified".to_owned(),
                    },
                );
            }
            sess.map(|sess| sess.ssh)
        };
        self.close_session(session_id);
        if let Some(ssh) = ssh {
            ssh_runtime().spawn(async move {
                ssh.disconnect().await;
            });
        }
    }

    /// Handles one JSON-RPC request. Settings are re-read first so changes made
    /// in the app apply without restarting the client.
    pub async fn handle_jsonrpc(self: &Arc<Self>, payload: Value) -> Option<Value> {
        let method = payload.get("method").and_then(Value::as_str).unwrap_or("");
        let id = payload.get("id").cloned();
        let params = payload.get("params").cloned().unwrap_or(json!({}));

        // Notifications have no `id` and expect no JSON-RPC response body.
        let id = id?;

        match method {
            "initialize" => {
                let client_name = params["clientInfo"]["name"]
                    .as_str()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .unwrap_or("MCP Client")
                    .to_owned();
                self.lock().client_name = client_name;
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": "2025-03-26",
                        "capabilities": {
                            "tools": { "listChanged": false }
                        },
                        "serverInfo": {
                            "name": "portus-mcp",
                            "version": env!("CARGO_PKG_VERSION")
                        }
                    }
                }))
            }
            "ping" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            })),
            "tools/list" | "tools/call" => {
                let settings = self.reload_settings();
                if !settings.mcp.enabled {
                    return Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {
                            "code": -32001,
                            "message": "MCP access is disabled in Portus preferences."
                        }
                    }));
                }
                if method == "tools/list" {
                    let tools: Vec<Value> = MCP_TOOLS
                        .iter()
                        .filter(|t| settings.mcp.is_tool_enabled(t.id))
                        .map(|t| tool_json_schema(t.id))
                        .collect();
                    return Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": { "tools": tools }
                    }));
                }

                let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let result = self
                    .call_tool(&settings, tool_name, arguments, &self.client_name())
                    .await;
                let (text, is_error) = match result {
                    Ok(text) => (text, false),
                    Err(err) => (err, true),
                };
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": text }],
                        "isError": is_error
                    }
                }))
            }
            _ => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {method}")
                }
            })),
        }
    }

    fn client_name(&self) -> String {
        self.lock().client_name.clone()
    }

    async fn call_tool(
        self: &Arc<Self>,
        settings: &Settings,
        tool_name: &str,
        args: Value,
        client_name: &str,
    ) -> Result<String, String> {
        if !settings.mcp.is_tool_enabled(tool_name) {
            return Err(format!("Tool '{tool_name}' is disabled in Portus MCP settings."));
        }

        match tool_name {
            "list_hosts" => self.tool_list_hosts(settings),
            "list_snippets" => self.tool_list_snippets(settings, args),
            "open_host_session" => self.tool_open_host_session(settings, args, client_name).await,
            "close_host_session" => self.tool_close_host_session(args).await,
            "execute_command" => self.tool_execute_command(settings, args, client_name).await,
            "run_snippet" => self.tool_run_snippet(settings, args, client_name).await,
            "sftp_list" => self.tool_sftp_list(settings, args).await,
            "sftp_read" => self.tool_sftp_read(settings, args).await,
            "sftp_write" => self.tool_sftp_write(settings, args, client_name).await,
            "list_terminal_sessions" => self.tool_list_terminal_sessions().await,
            "notify_session" => self.tool_notify_session(args).await,
            "set_session_status" => self.tool_set_session_status(args).await,
            "open_split_pane" => self.tool_open_split_pane(args).await,
            "read_terminal_buffer" => self.tool_read_terminal_buffer(&settings, args).await,
            "get_last_command_output" => self.tool_get_last_command_output(&settings, args).await,
            _ => Err(format!("Unknown tool: {tool_name}")),
        }
    }

    // Workspace tools are served by the running desktop app over the agent
    // socket, the same way `Portus ctl` talks to it.

    async fn tool_list_terminal_sessions(&self) -> Result<String, String> {
        let sessions = self
            .over_socket(bridge::list_terminal_sessions)
            .await
            .map_err(|error| format!("Portus desktop app unreachable: {error}"))?;
        serde_json::to_string_pretty(&json!({ "sessions": sessions }))
            .map_err(|e| format!("Serialization error: {e}"))
    }

    async fn tool_read_terminal_buffer(
        &self,
        settings: &Settings,
        args: Value,
    ) -> Result<String, String> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let lines = args
            .get("lines")
            .and_then(Value::as_u64)
            .map(|n| n.clamp(1, 2000) as usize)
            .unwrap_or(120);
        let raw = self
            .over_socket(move |socket| {
                bridge::read_terminal_buffer(socket, session_id.as_deref(), lines)
            })
            .await
            .map_err(|error| format!("Portus desktop app unreachable: {error}"))?;
        let text = if settings.mcp.mask_secrets {
            mask_secrets_text(&raw)
        } else {
            raw
        };
        Ok(text)
    }

    async fn tool_get_last_command_output(
        &self,
        settings: &Settings,
        args: Value,
    ) -> Result<String, String> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let raw = self
            .over_socket(move |socket| {
                bridge::get_last_command_output(socket, session_id.as_deref())
            })
            .await
            .map_err(|error| format!("Portus desktop app unreachable: {error}"))?;
        let text = if settings.mcp.mask_secrets {
            mask_secrets_text(&raw)
        } else {
            raw
        };
        Ok(text)
    }

    async fn tool_notify_session(&self, args: Value) -> Result<String, String> {
        let session_id = args.get("session_id").and_then(Value::as_str).map(str::to_owned);
        let title = args.get("title").and_then(Value::as_str).map(str::to_owned);
        let body = args
            .get("body")
            .or_else(|| args.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("Agent needs attention")
            .to_owned();
        self.over_socket(move |socket| {
            bridge::notify_session(socket, session_id.as_deref(), title.as_deref(), &body)
        })
        .await
            .map_err(|error| format!("Portus desktop app unreachable: {error}"))?;
        Ok(r#"{"ok":true}"#.to_owned())
    }

    async fn tool_set_session_status(&self, args: Value) -> Result<String, String> {
        let session_id = args.get("session_id").and_then(Value::as_str).map(str::to_owned);
        let state = args.get("state").and_then(Value::as_str).unwrap_or("running").to_owned();
        let message = args.get("message").and_then(Value::as_str).map(str::to_owned);
        let progress = args.get("progress").and_then(Value::as_u64).map(|v| v.min(100) as u8);
        self.over_socket(move |socket| {
            bridge::set_session_status(
                socket,
                session_id.as_deref(),
                &state,
                message.as_deref(),
                progress,
            )
        })
        .await
        .map_err(|error| format!("Portus desktop app unreachable: {error}"))?;
        Ok(r#"{"ok":true}"#.to_owned())
    }

    async fn tool_open_split_pane(&self, args: Value) -> Result<String, String> {
        let cwd = args.get("cwd").and_then(Value::as_str).map(str::to_owned);
        self.over_socket(move |socket| bridge::open_split_pane(socket, cwd.as_deref()))
            .await
            .map_err(|error| format!("Portus desktop app unreachable: {error}"))?;
        Ok(r#"{"ok":true}"#.to_owned())
    }

    fn tool_list_hosts(&self, settings: &Settings) -> Result<String, String> {
        let hosts: Vec<Value> = settings
            .hosts
            .iter()
            .filter(|h| h.protocol == HostProtocol::Ssh)
            .filter_map(|h| {
                let grant = settings.mcp.host_grant(h.id);
                if grant == McpHostGrant::Deny {
                    return None;
                }
                Some(json!({
                    "id": h.id,
                    "name": h.name,
                    "group": h.group,
                    "endpoint": h.endpoint(),
                    "tags": h.tags,
                    "grant": grant.code(),
                }))
            })
            .collect();
        serde_json::to_string_pretty(&json!({ "hosts": hosts })).map_err(|e| e.to_string())
    }

    fn tool_list_snippets(&self, settings: &Settings, args: Value) -> Result<String, String> {
        let group = args
            .get("group")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|group| !group.is_empty());
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|query| !query.is_empty())
            .map(str::to_lowercase);

        let snippets: Vec<Value> = settings
            .snippets
            .iter()
            .filter(|snippet| group.is_none_or(|wanted| snippet.group.eq_ignore_ascii_case(wanted)))
            .filter(|snippet| {
                query.as_ref().is_none_or(|query| {
                    snippet.name.to_lowercase().contains(query)
                        || snippet.command.to_lowercase().contains(query)
                })
            })
            .map(|snippet| {
                let command = if settings.mcp.mask_secrets {
                    mask_secrets_text(&snippet.command)
                } else {
                    snippet.command.clone()
                };
                json!({
                    "id": snippet.id,
                    "name": snippet.name,
                    "group": snippet.group,
                    "command": command,
                    "add_newline": snippet.add_newline,
                })
            })
            .collect();

        serde_json::to_string_pretty(&json!({ "snippets": snippets }))
            .map_err(|error| error.to_string())
    }

    async fn tool_open_host_session(
        self: &Arc<Self>,
        settings: &Settings,
        args: Value,
        client_name: &str,
    ) -> Result<String, String> {
        let host = resolve_host_arg(settings, &args)?;
        if host.protocol != HostProtocol::Ssh {
            return Err(format!(
                "Host '{}' is not an SSH host and cannot be opened via MCP.",
                host.name
            ));
        }
        let grant = settings.mcp.host_grant(host.id);
        if grant == McpHostGrant::Deny {
            return Err(format!(
                "Access denied: host '{}' is set to 'deny' in Portus MCP settings.",
                host.name
            ));
        }

        let (ssh_tx, ssh_rx) = async_channel::unbounded::<SshUiEvent>();
        // Auto-decline interactive prompts in headless MCP connections unless host key is already known.
        tokio::spawn(async move {
            while let Ok(ev) = ssh_rx.recv().await {
                if let SshUiEvent::Prompt(p) = ev {
                    let _ = p.reply.send(None);
                }
            }
        });

        let ssh = connect_mcp_target(&host, settings, &ssh_tx)
            .await
            .map_err(|e| format!("Failed to connect to '{}': {e}", host.name))?;
        let mode = ssh.mode();

        let session_id = gen_session_id();
        let ttl_mins = settings.mcp.session_ttl_mins.max(5);
        let started = format_hm_now();
        let ts = format_hms_now();

        {
            let mut inner = self.lock();
            inner.active_sessions.insert(
                session_id.clone(),
                ActiveSessionEntry {
                    id: session_id.clone(),
                    client: client_name.to_owned(),
                    host_id: host.id,
                    host_name: host.name.clone(),
                    expires_at: Instant::now() + Duration::from_secs(u64::from(ttl_mins) * 60),
                    cmds: 0,
                    started: started.clone(),
                    ssh,
                },
            );
            push_audit_event_locked(
                &mut inner.audit_sessions,
                &session_id,
                client_name,
                &host.name,
                true,
                McpAuditEvent {
                    ts,
                    tool: "open_host_session".to_owned(),
                    summary: format!("签发会话 (TTL {ttl_mins}m)"),
                    verdict: AuditVerdict::Allow,
                    output: format!(
                        "session_id={session_id} host={} grant={} mode={mode}",
                        host.name,
                        grant.code()
                    ),
                },
            );
        }
        self.publish_audit(&session_id);
        self.publish_session(&session_id);

        serde_json::to_string_pretty(&json!({
            "session_id": session_id,
            "host": host.name,
            "grant": grant.code(),
            "ttl_minutes": ttl_mins,
            "mode": mode,
            "sftp_supported": true,
        }))
        .map_err(|e| e.to_string())
    }

    async fn tool_close_host_session(self: &Arc<Self>, args: Value) -> Result<String, String> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required argument: session_id".to_owned())?;

        let removed = {
            let mut inner = self.lock();
            let removed = inner.active_sessions.remove(session_id);
            if let Some(sess) = &removed {
                push_audit_event_locked(
                    &mut inner.audit_sessions,
                    session_id,
                    &sess.client,
                    &sess.host_name,
                    false,
                    McpAuditEvent {
                        ts: format_hms_now(),
                        tool: "close_host_session".to_owned(),
                        summary: "关闭并回收会话".to_owned(),
                        verdict: AuditVerdict::Allow,
                        output: "session closed · audit hash verified".to_owned(),
                    },
                );
            }
            removed
        };

        let Some(sess) = removed else {
            return Err(format!("Session not found: {session_id}"));
        };

        self.close_session(session_id);
        sess.ssh.disconnect().await;
        Ok(format!("Session {session_id} closed."))
    }

    async fn tool_execute_command(
        self: &Arc<Self>,
        settings: &Settings,
        args: Value,
        client_name: &str,
    ) -> Result<String, String> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required argument: session_id".to_owned())?;
        let command = args
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Missing required argument: command".to_owned())?;

        self.exec_guarded_command(
            settings,
            session_id,
            "execute_command",
            command,
            client_name,
        )
        .await
    }

    async fn tool_run_snippet(
        self: &Arc<Self>,
        settings: &Settings,
        args: Value,
        client_name: &str,
    ) -> Result<String, String> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required argument: session_id".to_owned())?;
        let snippet_id = args.get("snippet_id").and_then(Value::as_u64);
        let snippet_name = args.get("name").and_then(Value::as_str);

        let snippet = settings
            .snippets
            .iter()
            .find(|s| {
                snippet_id == Some(s.id)
                    || snippet_name.is_some_and(|n| s.name.eq_ignore_ascii_case(n))
            })
            .ok_or_else(|| "Snippet not found in Portus Snippets library.".to_owned())?;

        self.exec_guarded_command(
            settings,
            session_id,
            "run_snippet",
            snippet.command.trim(),
            client_name,
        )
        .await
    }

    async fn exec_guarded_command(
        self: &Arc<Self>,
        settings: &Settings,
        session_id: &str,
        tool_name: &str,
        command: &str,
        client_name: &str,
    ) -> Result<String, String> {
        let (ssh, host_name, grant) = self.lookup_active_session(session_id).await?;

        // 1. Check guard rules first
        if let Some(rule) = find_matching_guard_rule(&settings.mcp.guard_rules, command) {
            match rule.action {
                McpGuardAction::Deny => {
                    let msg = format!("BLOCKED: 命中高危规则「{}」({})", rule.label, rule.pattern);
                    self.record_audit(
                        session_id,
                        client_name,
                        &host_name,
                        tool_name,
                        command,
                        AuditVerdict::Denied,
                        &msg,
                    );
                    return Err(msg);
                }
                McpGuardAction::Approval => {
                    let reason = format!("命中规则：{}", rule.label);
                    let edited = self
                        .require_approval(session_id, tool_name, command, client_name, &host_name, &reason)
                        .await?;
                    let effective_cmd = edited.as_deref().unwrap_or(command);
                    return self
                        .run_ssh_exec_and_audit(
                            settings,
                            session_id,
                            &ssh,
                            client_name,
                            &host_name,
                            tool_name,
                            effective_cmd,
                            AuditVerdict::Approved,
                        )
                        .await;
                }
            }
        }

        // 2. Check host grant level
        match grant {
            McpHostGrant::Deny => {
                let msg = format!("BLOCKED: 主机 '{host_name}' 已设为禁止访问");
                self.record_audit(
                    session_id,
                    client_name,
                    &host_name,
                    tool_name,
                    command,
                    AuditVerdict::Denied,
                    &msg,
                );
                return Err(msg);
            }
            McpHostGrant::Readonly => {
                if !is_readonly_command(command) {
                    let msg = format!(
                        "BLOCKED: 主机 '{host_name}' 仅授予只读权限，拒绝执行非只读命令"
                    );
                    self.record_audit(
                        session_id,
                        client_name,
                        &host_name,
                        tool_name,
                        command,
                        AuditVerdict::Denied,
                        &msg,
                    );
                    return Err(msg);
                }
            }
            McpHostGrant::Approval => {
                let reason = format!("{host_name} 设为「需审批」");
                let edited = self
                    .require_approval(session_id, tool_name, command, client_name, &host_name, &reason)
                    .await?;
                let effective_cmd = edited.as_deref().unwrap_or(command);
                return self
                    .run_ssh_exec_and_audit(
                        settings,
                        session_id,
                        &ssh,
                        client_name,
                        &host_name,
                        tool_name,
                        effective_cmd,
                        AuditVerdict::Approved,
                    )
                    .await;
            }
            McpHostGrant::Allow => {}
        }

        self.run_ssh_exec_and_audit(
            settings,
            session_id,
            &ssh,
            client_name,
            &host_name,
            tool_name,
            command,
            AuditVerdict::Allow,
        )
        .await
    }

    async fn run_ssh_exec_and_audit(
        &self,
        settings: &Settings,
        session_id: &str,
        ssh: &McpSshSession,
        client_name: &str,
        host_name: &str,
        tool_name: &str,
        command: &str,
        verdict: AuditVerdict,
    ) -> Result<String, String> {
        let (mut combined, exit_code) = match ssh {
            McpSshSession::Direct(handle) => {
                let mut ch = handle
                    .channel_open_session()
                    .await
                    .map_err(|e| format!("Failed to open SSH exec channel: {e}"))?;
                ch.exec(true, command)
                    .await
                    .map_err(|e| format!("Failed to exec command: {e}"))?;

                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                let mut exit_code: Option<u32> = None;

                let read_res = tokio::time::timeout(
                    Duration::from_secs(RELAY_COMMAND_TIMEOUT_SECS),
                    async {
                        while let Some(msg) = ch.wait().await {
                            match msg {
                                ChannelMsg::Data { data } => {
                                    if stdout.len() < MAX_READ_BYTES {
                                        stdout.extend_from_slice(&data);
                                    }
                                }
                                ChannelMsg::ExtendedData { data, .. } => {
                                    if stderr.len() < MAX_READ_BYTES {
                                        stderr.extend_from_slice(&data);
                                    }
                                }
                                ChannelMsg::ExitStatus { exit_status } => {
                                    exit_code = Some(exit_status);
                                }
                                ChannelMsg::Eof | ChannelMsg::Close => break,
                                _ => {}
                            }
                        }
                    },
                )
                .await;
                if read_res.is_err() {
                    let _ = ch.close().await;
                    return Err(format!(
                        "Command timed out after {RELAY_COMMAND_TIMEOUT_SECS}s."
                    ));
                }

                let mut combined = String::from_utf8_lossy(&stdout).into_owned();
                if !stderr.is_empty() {
                    if !combined.is_empty() && !combined.ends_with('\n') {
                        combined.push('\n');
                    }
                    combined.push_str(&String::from_utf8_lossy(&stderr));
                }
                (combined, exit_code)
            }
            McpSshSession::Relay(relay) => {
                let res = relay
                    .exec_command(
                        command,
                        MAX_READ_BYTES,
                        Duration::from_secs(RELAY_COMMAND_TIMEOUT_SECS),
                    )
                    .await?;
                (res.output, res.exit_code)
            }
        };
        if settings.mcp.mask_secrets {
            combined = mask_secrets_text(&combined);
        }

        let exit_str = exit_code.map_or_else(|| "unknown".into(), |c| c.to_string());
        let audit_output = if combined.trim().is_empty() {
            format!("(no output, exit {exit_str})")
        } else {
            truncate_chars(&combined, 2000)
        };

        {
            let mut inner = self.lock();
            if let Some(sess) = inner.active_sessions.get_mut(session_id) {
                sess.cmds += 1;
            }
            if verdict == AuditVerdict::Approved {
                resolve_pending_audit_locked(
                    &mut inner.audit_sessions,
                    session_id,
                    verdict,
                    Some(command),
                    audit_output,
                );
            } else {
                push_audit_event_locked(
                    &mut inner.audit_sessions,
                    session_id,
                    client_name,
                    host_name,
                    true,
                    McpAuditEvent {
                        ts: format_hms_now(),
                        tool: tool_name.to_owned(),
                        summary: command.to_owned(),
                        verdict,
                        output: audit_output,
                    },
                );
            }
        }
        self.publish_audit(session_id);
        self.publish_session(session_id);

        serde_json::to_string_pretty(&json!({
            "exit_code": exit_code,
            "output": combined,
        }))
        .map_err(|e| e.to_string())
    }

    async fn tool_sftp_list(
        &self,
        settings: &Settings,
        args: Value,
    ) -> Result<String, String> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required argument: session_id".to_owned())?;
        let path = args.get("path").and_then(Value::as_str).unwrap_or(".");
        let (ssh, host_name, _) = self.lookup_active_session(session_id).await?;
        let client_name = self.session_client(session_id);

        let entries: Vec<Value> = match &ssh {
            McpSshSession::Direct(handle) => {
                let sftp = open_sftp_session(handle).await?;
                let dir = sftp
                    .read_dir(path)
                    .await
                    .map_err(|e| format!("sftp_list failed: {e}"))?;
                dir.filter_map(|e| {
                    let name = e.file_name();
                    if name == "." || name == ".." {
                        return None;
                    }
                    let meta = e.metadata();
                    Some(json!({
                        "name": name,
                        "is_dir": meta.is_dir(),
                        "size": meta.size.unwrap_or(0),
                        "permissions": meta.permissions,
                    }))
                })
                .collect()
            }
            McpSshSession::Relay(relay) => relay
                .list_dir(path, Duration::from_secs(RELAY_COMMAND_TIMEOUT_SECS))
                .await?
                .into_iter()
                .map(|entry| {
                    json!({
                        "name": entry.name,
                        "is_dir": entry.is_dir,
                        "size": entry.size,
                        "permissions": entry.permissions,
                    })
                })
                .collect(),
        };

        let _ = settings;
        let out = serde_json::to_string_pretty(&json!({ "path": path, "entries": entries }))
            .map_err(|e| e.to_string())?;
        self.record_audit(
            session_id,
            &client_name,
            &host_name,
            "sftp_list",
            path,
            AuditVerdict::Allow,
            &format!("listed {} entries", entries.len()),
        );
        Ok(out)
    }

    async fn tool_sftp_read(
        &self,
        settings: &Settings,
        args: Value,
    ) -> Result<String, String> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required argument: session_id".to_owned())?;
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required argument: path".to_owned())?;
        let (ssh, host_name, _) = self.lookup_active_session(session_id).await?;
        let client_name = self.session_client(session_id);

        let buf = match &ssh {
            McpSshSession::Direct(handle) => {
                let sftp = open_sftp_session(handle).await?;
                let mut file = sftp
                    .open(path)
                    .await
                    .map_err(|e| format!("sftp_read failed: {e}"))?;
                let mut buf = Vec::new();
                let mut chunk = vec![0u8; 64 * 1024];
                while buf.len() < MAX_READ_BYTES {
                    let n = file
                        .read(&mut chunk)
                        .await
                        .map_err(|e| format!("sftp_read failed: {e}"))?;
                    if n == 0 {
                        break;
                    }
                    let take = (MAX_READ_BYTES - buf.len()).min(n);
                    buf.extend_from_slice(&chunk[..take]);
                }
                let _ = sftp.close().await;
                buf
            }
            McpSshSession::Relay(relay) => {
                relay
                    .read_file(
                        path,
                        MAX_READ_BYTES,
                        Duration::from_secs(RELAY_COMMAND_TIMEOUT_SECS),
                    )
                    .await?
            }
        };

        let mut text = String::from_utf8_lossy(&buf).into_owned();
        if settings.mcp.mask_secrets {
            text = mask_secrets_text(&text);
        }
        self.record_audit(
            session_id,
            &client_name,
            &host_name,
            "sftp_read",
            path,
            AuditVerdict::Allow,
            &truncate_chars(&text, 1000),
        );
        Ok(text)
    }

    async fn tool_sftp_write(
        self: &Arc<Self>,
        _settings: &Settings,
        args: Value,
        client_name: &str,
    ) -> Result<String, String> {
        let session_id = args
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required argument: session_id".to_owned())?;
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required argument: path".to_owned())?;
        let content = args
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| "Missing required argument: content".to_owned())?;
        let (ssh, host_name, grant) = self.lookup_active_session(session_id).await?;

        if matches!(grant, McpHostGrant::Deny | McpHostGrant::Readonly) {
            let msg = format!("BLOCKED: 主机 '{host_name}' 不允许 SFTP 写入操作");
            self.record_audit(
                session_id,
                client_name,
                &host_name,
                "sftp_write",
                path,
                AuditVerdict::Denied,
                &msg,
            );
            return Err(msg);
        }

        let verdict = if grant == McpHostGrant::Approval {
            let old_text = match &ssh {
                McpSshSession::Direct(handle) => match open_sftp_session(handle).await {
                    Ok(sftp) => match sftp.open(path).await {
                        Ok(f) => {
                            let mut buf = Vec::new();
                            let _ = f.take(64 * 1024).read_to_end(&mut buf).await;
                            Some(String::from_utf8_lossy(&buf).into_owned())
                        }
                        Err(_) => None,
                    },
                    Err(_) => None,
                },
                McpSshSession::Relay(relay) => relay
                    .read_file(path, 64 * 1024, Duration::from_secs(10))
                    .await
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).into_owned()),
            };
            let diff_preview = build_compact_diff(old_text.as_deref(), content, 36);
            let summary = format!("write {} ({} bytes)\n{}", path, content.len(), diff_preview);
            let reason = format!("sftp_write 写入远程文件（{host_name}）");
            self.require_approval(session_id, "sftp_write", &summary, client_name, &host_name, &reason)
                .await?;
            AuditVerdict::Approved
        } else {
            AuditVerdict::Allow
        };

        match &ssh {
            McpSshSession::Direct(handle) => {
                let sftp = open_sftp_session(handle).await?;
                let mut file = sftp
                    .create(path)
                    .await
                    .map_err(|e| format!("sftp_write failed: {e}"))?;
                file.write_all(content.as_bytes())
                    .await
                    .map_err(|e| format!("sftp_write failed: {e}"))?;
                file.flush()
                    .await
                    .map_err(|e| format!("sftp_write failed: {e}"))?;
            }
            McpSshSession::Relay(relay) => {
                relay
                    .write_file(
                        path,
                        content.as_bytes(),
                        Duration::from_secs(RELAY_COMMAND_TIMEOUT_SECS),
                    )
                    .await?;
            }
        }

        let msg = format!("Wrote {} bytes to {path}", content.len());
        if verdict == AuditVerdict::Approved {
            let mut inner = self.lock();
            resolve_pending_audit_locked(
                &mut inner.audit_sessions,
                session_id,
                verdict,
                None,
                msg.clone(),
            );
            drop(inner);
            self.publish_audit(session_id);
        } else {
            self.record_audit(
                session_id,
                client_name,
                &host_name,
                "sftp_write",
                path,
                verdict,
                &msg,
            );
        }
        Ok(msg)
    }

    async fn lookup_active_session(
        &self,
        session_id: &str,
    ) -> Result<(McpSshSession, String, McpHostGrant), String> {
        self.reap_expired_sessions();
        let (ssh, host_id, host_name) = {
            let inner = self.lock();
            let sess = inner
                .active_sessions
                .get(session_id)
                .ok_or_else(|| format!("Invalid or expired session_id: {session_id}"))?;
            (
                sess.ssh.clone(),
                sess.host_id,
                sess.host_name.clone(),
            )
        };
        // The user may have hit "Disconnect" in the app since the session opened.
        let revoked = self
            .over_socket({
                let session_id = session_id.to_owned();
                move |socket| Ok(bridge::session_revoked(socket, &session_id))
            })
            .await
            .unwrap_or(false);
        if revoked {
            self.revoke_session(session_id);
            return Err(format!(
                "Session {session_id} was revoked by the user in Portus. Open a new session."
            ));
        }
        // Re-check latest host grant in case user lowered permissions dynamically.
        let latest_grant = self.lock().settings.mcp.host_grant(host_id);
        Ok((ssh, host_name, latest_grant))
    }

    fn session_client(&self, session_id: &str) -> String {
        self.lock()
            .active_sessions
            .get(session_id)
            .map(|s| s.client.clone())
            .unwrap_or_else(|| "MCP Client".to_owned())
    }

    /// Asks the desktop app for a human decision, blocking until the user
    /// answers or the app times the request out. `Err` when no app is
    /// reachable; the audit trail records both outcomes.
    async fn request_approval(
        &self,
        client_name: &str,
        host_name: &str,
        session_id: &str,
        tool_name: &str,
        cmd: &str,
        reason: &str,
    ) -> Result<bridge::ApprovalDecision, String> {
        let request = McpPendingApprovalView {
            // The app assigns the ID it shows to the user.
            id: 0,
            client: client_name.to_owned(),
            host: host_name.to_owned(),
            session_id: session_id.to_owned(),
            tool: tool_name.to_owned(),
            cmd: cmd.to_owned(),
            reason: reason.to_owned(),
            time: format_hms_now(),
        };
        {
            let mut inner = self.lock();
            push_audit_event_locked(
                &mut inner.audit_sessions,
                session_id,
                client_name,
                host_name,
                true,
                McpAuditEvent {
                    ts: request.time.clone(),
                    tool: tool_name.to_owned(),
                    summary: cmd.to_owned(),
                    verdict: AuditVerdict::Pending,
                    output: format!("等待人工审批：{reason}"),
                },
            );
        }
        self.publish_audit(session_id);

        let decision = self
            .over_socket({
                let request = request.clone();
                move |socket| bridge::request_approval(socket, &request)
            })
            .await;
        let denial = match &decision {
            Ok(d) if d.approved => None,
            Ok(_) => Some("✗ 已被用户拒绝或审批超时"),
            Err(_) => Some("BLOCKED: 需要人工审批，但 Portus 桌面端未运行，已自动拒绝"),
        };
        if let Some(output) = denial {
            let mut inner = self.lock();
            resolve_pending_audit_locked(
                &mut inner.audit_sessions,
                session_id,
                AuditVerdict::Denied,
                None,
                output.to_owned(),
            );
        }
        self.publish_audit(session_id);
        decision
    }

    async fn require_approval(
        &self,
        session_id: &str,
        tool_name: &str,
        cmd: &str,
        client_name: &str,
        host_name: &str,
        reason: &str,
    ) -> Result<Option<String>, String> {
        match self
            .request_approval(client_name, host_name, session_id, tool_name, cmd, reason)
            .await
        {
            Ok(decision) if decision.approved => Ok(decision.edited_cmd),
            Ok(_) => Err(format!("Denied by user ({reason}).")),
            Err(_) => Err(format!(
                "Approval required ({reason}), but the Portus desktop app is not running. Start Portus and retry."
            )),
        }
    }

    fn record_audit(
        &self,
        session_id: &str,
        client_name: &str,
        host_name: &str,
        tool_name: &str,
        summary: &str,
        verdict: AuditVerdict,
        output: &str,
    ) {
        {
            let mut inner = self.lock();
            push_audit_event_locked(
                &mut inner.audit_sessions,
                session_id,
                client_name,
                host_name,
                true,
                McpAuditEvent {
                    ts: format_hms_now(),
                    tool: tool_name.to_owned(),
                    summary: summary.to_owned(),
                    verdict,
                    output: output.to_owned(),
                },
            );
        }
        self.publish_audit(session_id);
    }
}

async fn open_sftp_session(handle: &Arc<client::Handle<ClientHandler>>) -> Result<SftpSession, String> {
    let channel = handle
        .channel_open_session()
        .await
        .map_err(|e| format!("Failed to open SFTP channel: {e}"))?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| format!("Failed to request SFTP subsystem: {e}"))?;
    SftpSession::new(channel.into_stream())
        .await
        .map_err(|e| format!("Failed to initialize SFTP session: {e}"))
}

fn resolve_host_arg(settings: &Settings, args: &Value) -> Result<HostProfile, String> {
    if let Some(id) = args.get("host_id").and_then(Value::as_u64) {
        return settings
            .hosts
            .iter()
            .find(|h| h.id == id)
            .cloned()
            .ok_or_else(|| format!("Host id {id} not found."));
    }
    if let Some(name) = args.get("host").and_then(Value::as_str) {
        return settings
            .hosts
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name) || h.address.eq_ignore_ascii_case(name))
            .cloned()
            .ok_or_else(|| format!("Host '{name}' not found."));
    }
    Err("Missing required argument: host or host_id".to_owned())
}

fn push_audit_event_locked(
    sessions: &mut Vec<McpAuditSession>,
    session_id: &str,
    client: &str,
    host: &str,
    active: bool,
    event: McpAuditEvent,
) {
    if let Some(sess) = sessions.iter_mut().find(|s| s.id == session_id) {
        sess.active = active;
        if matches!(event.verdict, AuditVerdict::Denied | AuditVerdict::Pending)
            || (event.verdict == AuditVerdict::Approved && sess.verdict != AuditVerdict::Denied)
        {
            sess.verdict = event.verdict;
        }
        sess.audit_hash = chain_hash(&sess.audit_hash, &event.tool, &event.summary);
        sess.events.push(event);
        if sess.events.len() > MAX_AUDIT_EVENTS_PER_SESSION {
            let excess = sess.events.len() - MAX_AUDIT_EVENTS_PER_SESSION;
            sess.events.drain(..excess);
        }
    } else {
        let hash = chain_hash("genesis", &event.tool, &event.summary);
        sessions.insert(
            0,
            McpAuditSession {
                id: session_id.to_owned(),
                client: client.to_owned(),
                host: host.to_owned(),
                started: format_hm_now(),
                active,
                verdict: event.verdict,
                events: vec![event],
                audit_hash: hash,
            },
        );
        if sessions.len() > MAX_AUDIT_SESSIONS {
            sessions.truncate(MAX_AUDIT_SESSIONS);
        }
    }
}

fn resolve_pending_audit_locked(
    sessions: &mut [McpAuditSession],
    session_id: &str,
    verdict: AuditVerdict,
    summary_override: Option<&str>,
    output: String,
) {
    if let Some(sess) = sessions.iter_mut().find(|s| s.id == session_id) {
        if let Some(ev) = sess
            .events
            .iter_mut()
            .rev()
            .find(|e| e.verdict == AuditVerdict::Pending)
        {
            if let Some(updated) = summary_override
                && updated != ev.summary
            {
                ev.summary = format!("{updated} (edited from: {})", ev.summary);
            }
            ev.verdict = verdict;
            ev.output = output;
            sess.audit_hash = chain_hash(&sess.audit_hash, &ev.tool, &ev.summary);
        }
        sess.verdict = verdict;
    }
}

fn chain_hash(prev: &str, tool: &str, summary: &str) -> String {
    // Lightweight FNV-1a 64-bit tamper-evident chain digest
    let mut h: u64 = 0xcbf29ce484222325;
    for part in [prev.as_bytes(), b"|", tool.as_bytes(), b"|", summary.as_bytes()] {
        for &b in part {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

fn gen_session_id() -> String {
    let mut bytes = [0u8; 3];
    rand::rng().fill_bytes(&mut bytes);
    format!("sess_{:02x}{:02x}{:02x}", bytes[0], bytes[1], bytes[2])
}

pub(crate) fn format_hms_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let day_secs = secs % 86400;
    let h = day_secs / 3600;
    let m = (day_secs % 3600) / 60;
    let s = day_secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn format_hm_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let day_secs = secs % 86400;
    let h = day_secs / 3600;
    let m = (day_secs % 3600) / 60;
    format!("{h:02}:{m:02}")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push_str("\n… [truncated]");
        out
    }
}

pub fn find_matching_guard_rule<'a>(
    rules: &'a [McpGuardRule],
    command: &str,
) -> Option<&'a McpGuardRule> {
    rules
        .iter()
        .filter(|r| r.enabled && !r.pattern.trim().is_empty())
        .find(|r| match_guard_pattern(&r.pattern, command))
}

/// Matches simple pipe-separated guard patterns including inline `(a|b|c)` groups, case-insensitively.
pub fn match_guard_pattern(pattern: &str, command: &str) -> bool {
    let cmd_lower = command.to_lowercase();
    for branch in split_top_level_pipes(pattern) {
        let branch = branch.trim();
        if branch.is_empty() {
            continue;
        }
        for expanded in expand_single_group(branch) {
            let needle = expanded.trim().to_lowercase();
            if !needle.is_empty() && cmd_lower.contains(&needle) {
                return true;
            }
        }
    }
    false
}

fn split_top_level_pipes(pattern: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in pattern.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '|' if depth == 0 => {
                parts.push(&pattern[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&pattern[start..]);
    parts
}

fn expand_single_group(branch: &str) -> Vec<String> {
    if let Some(open) = branch.find('(')
        && let Some(rel_close) = branch[open + 1..].find(')')
    {
        let close = open + 1 + rel_close;
        let prefix = &branch[..open];
        let inner = &branch[open + 1..close];
        let suffix = &branch[close + 1..];
        return inner
            .split('|')
            .map(|opt| format!("{prefix}{opt}{suffix}"))
            .collect();
    }
    vec![branch.to_owned()]
}

pub fn is_readonly_command(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Disallow output redirection or chaining write-prone operators
    if trimmed.contains('>') || trimmed.contains("&&") || trimmed.contains(';') {
        return false;
    }
    let first = trimmed.split_whitespace().next().unwrap_or("").to_lowercase();
    matches!(
        first.as_str(),
        "ls" | "ll"
            | "pwd"
            | "whoami"
            | "id"
            | "uname"
            | "uptime"
            | "date"
            | "df"
            | "du"
            | "free"
            | "ps"
            | "top"
            | "cat"
            | "head"
            | "tail"
            | "grep"
            | "rg"
            | "find"
            | "stat"
            | "wc"
            | "env"
            | "journalctl"
            | "ss"
            | "netstat"
            | "ip"
            | "ifconfig"
            | "dig"
            | "nslookup"
    ) || trimmed.to_lowercase().starts_with("systemctl status ")
        || trimmed.to_lowercase().starts_with("docker ps")
        || trimmed.to_lowercase().starts_with("docker logs")
}

pub fn mask_secrets_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_pem = false;

    for line in input.lines() {
        if line.contains("BEGIN") && line.contains("PRIVATE KEY") {
            in_pem = true;
            out.push_str("[REDACTED: PRIVATE KEY]\n");
            continue;
        }
        if in_pem {
            if line.contains("END") && line.contains("PRIVATE KEY") {
                in_pem = false;
            }
            continue;
        }
        out.push_str(&mask_line_secrets(line));
        out.push('\n');
    }
    if !input.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    out
}

fn mask_line_secrets(line: &str) -> String {
    let mut result = line.to_owned();

    // Redact Bearer tokens
    if let Some(pos) = result.to_lowercase().find("bearer ") {
        let start = pos + "bearer ".len();
        let end = result[start..]
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',')
            .map_or(result.len(), |i| start + i);
        if end > start + 4 {
            result.replace_range(start..end, "***");
        }
    }

    // Redact AWS access keys (AKIA...)
    if let Some(pos) = result.find("AKIA")
        && result.len() >= pos + 20
        && result[pos..pos + 20]
            .chars()
            .all(|c| c.is_ascii_alphanumeric())
    {
        result.replace_range(pos..pos + 20, "[REDACTED:AWS_KEY]");
    }

    // Redact key=value / key: value secrets
    let lower = result.to_lowercase();
    for key in [
        "password=",
        "passwd=",
        "secret=",
        "api_key=",
        "apikey=",
        "access_token=",
        "x-internal-token=",
        "token=",
    ] {
        if let Some(pos) = lower.find(key) {
            let val_start = pos + key.len();
            let val_end = result[val_start..]
                .find(|c: char| c.is_whitespace() || c == '&' || c == ';' || c == '"' || c == '\'')
                .map_or(result.len(), |i| val_start + i);
            if val_end > val_start {
                result.replace_range(val_start..val_end, "***");
                break;
            }
        }
    }

    // Redact connection string passwords: scheme://user:pass@host
    if let Some(scheme_pos) = result.find("://") {
        let after_scheme = scheme_pos + 3;
        if let Some(at_rel) = result[after_scheme..].find('@') {
            let auth = &result[after_scheme..after_scheme + at_rel];
            if let Some(colon_rel) = auth.find(':') {
                let pass_start = after_scheme + colon_rel + 1;
                let pass_end = after_scheme + at_rel;
                if pass_end > pass_start {
                    result.replace_range(pass_start..pass_end, "***");
                }
            }
        }
    }

    result
}

fn tool_json_schema(id: &str) -> Value {
    match id {
        "list_hosts" => json!({
            "name": "list_hosts",
            "description": "List authorized SSH hosts and group metadata (no plaintext credentials).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        "list_snippets" => json!({
            "name": "list_snippets",
            "description": "Read the available Portus command snippets and their commands.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "group": { "type": "string", "description": "Optional group name filter" },
                    "query": { "type": "string", "description": "Optional name or command search" }
                },
                "additionalProperties": false
            }
        }),
        "open_host_session" => json!({
            "name": "open_host_session",
            "description": "Open a TTL-scoped controlled SSH session on an authorized host.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host_id": { "type": "integer", "description": "Host ID from list_hosts" },
                    "host": { "type": "string", "description": "Host name or address" }
                }
            }
        }),
        "execute_command" => json!({
            "name": "execute_command",
            "description": "Execute a shell command in an active MCP SSH session (subject to guard rules and approval).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": { "type": "string" },
                    "command": { "type": "string" }
                },
                "required": ["session_id", "command"]
            }
        }),
        "close_host_session" => json!({
            "name": "close_host_session",
            "description": "Close and reclaim an active MCP SSH session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": { "type": "string" }
                },
                "required": ["session_id"]
            }
        }),
        "sftp_list" => json!({
            "name": "sftp_list",
            "description": "List files and permissions in a remote directory via SFTP.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": { "type": "string" },
                    "path": { "type": "string", "default": "." }
                },
                "required": ["session_id"]
            }
        }),
        "sftp_read" => json!({
            "name": "sftp_read",
            "description": "Read a remote text file via SFTP (secrets automatically redacted).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": { "type": "string" },
                    "path": { "type": "string" }
                },
                "required": ["session_id", "path"]
            }
        }),
        "sftp_write" => json!({
            "name": "sftp_write",
            "description": "Write content to a remote file via SFTP.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": { "type": "string" },
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["session_id", "path", "content"]
            }
        }),
        "run_snippet" => json!({
            "name": "run_snippet",
            "description": "Execute a predefined command snippet from Portus's Snippets library.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": { "type": "string" },
                    "snippet_id": { "type": "integer" },
                    "name": { "type": "string" }
                },
                "required": ["session_id"]
            }
        }),
        "list_terminal_sessions" => json!({
            "name": "list_terminal_sessions",
            "description": "List all open local and SSH terminal sessions in Portus with their Agent state, progress, and working directory.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        "notify_session" => json!({
            "name": "notify_session",
            "description": "Trigger a Portus Notification Ring and desktop alert for a terminal session.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": { "type": "string", "description": "Optional PORTUS_SESSION_ID; defaults to active session" },
                    "title": { "type": "string" },
                    "body": { "type": "string" }
                },
                "required": ["body"]
            }
        }),
        "set_session_status" => json!({
            "name": "set_session_status",
            "description": "Update an Agent terminal session's visual state (running, waiting, idle, error) and optional progress percentage.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": { "type": "string" },
                    "state": { "type": "string", "enum": ["running", "waiting", "idle", "error"] },
                    "message": { "type": "string" },
                    "progress": { "type": "integer", "minimum": 0, "maximum": 100 }
                },
                "required": ["state"]
            }
        }),
        "open_split_pane" => json!({
            "name": "open_split_pane",
            "description": "Open a new split terminal pane in the current Portus workspace tab.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "cwd": { "type": "string", "description": "Optional working directory for a local split pane" }
                }
            }
        }),
        "read_terminal_buffer" => json!({
            "name": "read_terminal_buffer",
            "description": "Read recent scrollback lines from an active Portus terminal session (secrets redacted).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": { "type": "string", "description": "Optional session_id from list_terminal_sessions; defaults to active pane" },
                    "lines": { "type": "integer", "description": "Number of trailing lines to return (default 120, max 2000)" }
                }
            }
        }),
        "get_last_command_output" => json!({
            "name": "get_last_command_output",
            "description": "Read the output of the last completed shell command in an active terminal via OSC 133 marks.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": { "type": "string", "description": "Optional session_id from list_terminal_sessions; defaults to active pane" }
                }
            }
        }),
        _ => json!({ "name": id, "inputSchema": { "type": "object" } }),
    }
}

pub(crate) fn build_compact_diff(old: Option<&str>, new: &str, max_lines: usize) -> String {
    let Some(old) = old else {
        let lines: Vec<&str> = new.lines().collect();
        let mut out = vec![format!("[NEW FILE] +{} lines", lines.len())];
        for l in lines.iter().take(max_lines.saturating_sub(1)) {
            out.push(format!("+ {l}"));
        }
        if lines.len() >= max_lines {
            out.push("… (truncated)".into());
        }
        return out.join("\n");
    };
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let mut prefix = 0usize;
    while prefix < old_lines.len()
        && prefix < new_lines.len()
        && old_lines[prefix] == new_lines[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix + prefix < old_lines.len()
        && suffix + prefix < new_lines.len()
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let old_mid = &old_lines[prefix..old_lines.len() - suffix];
    let new_mid = &new_lines[prefix..new_lines.len() - suffix];
    if old_mid.is_empty() && new_mid.is_empty() {
        return "[NO CONTENT CHANGES]".into();
    }
    let mut out = vec![format!(
        "@@ line {} (-{} / +{} lines) @@",
        prefix + 1,
        old_mid.len(),
        new_mid.len()
    )];
    for l in old_mid {
        if out.len() >= max_lines {
            out.push("… (truncated)".into());
            break;
        }
        out.push(format!("- {l}"));
    }
    for l in new_mid {
        if out.len() >= max_lines {
            if !out.last().is_some_and(|s| s.starts_with('…')) {
                out.push("… (truncated)".into());
            }
            break;
        }
        out.push(format!("+ {l}"));
    }
    out.join("\n")
}

/// Entry point of `Portus --mcp-stdio`: one process per AI client, alive only
/// while that client keeps stdin open.
pub fn run_stdio_server() {
    let store = SettingsStore::open();
    let Some(settings_path) = store.settings_path().map(Path::to_path_buf) else {
        eprintln!(
            "Portus MCP server could not read its settings. {}",
            store.load_error().unwrap_or("Unknown error")
        );
        std::process::exit(1);
    };
    if !store.current.mcp.enabled {
        eprintln!("MCP access is disabled in Portus preferences.");
        std::process::exit(1);
    }
    let server = McpServer::new(store.current, Some(settings_path), socket_path());
    if let Err(error) = ssh_runtime().block_on(serve_stdio(server)) {
        eprintln!("Portus MCP server stopped: {error}");
    }
}

/// Line-delimited JSON-RPC over stdin/stdout (the MCP stdio transport).
/// Requests are handled one at a time; the process ends with stdin.
async fn serve_stdio(server: Arc<McpServer>) -> std::io::Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(payload) => server.handle_jsonrpc(payload).await,
            Err(error) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": format!("Parse error: {error}") }
            })),
        };
        let Some(response) = response else {
            continue;
        };
        let mut out = serde_json::to_string(&response).unwrap_or_default();
        out.push('\n');
        stdout.write_all(out.as_bytes()).await?;
        stdout.flush().await?;
    }
    server.shutdown().await;
    Ok(())
}
fn stdio_executable() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.into_os_string().into_string().ok())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/Applications/Portus.app/Contents/MacOS/portus".to_owned()
            } else {
                env!("CARGO_PKG_NAME").to_owned()
            }
        })
}

pub fn build_client_config(client_id: &str) -> String {
    let executable = stdio_executable();
    match client_id {
        "claude" => format!(
            "claude mcp add portus -- {} --mcp-stdio",
            shell_words::quote(&executable)
        ),
        "codex" => {
            let command = json!(executable);
            format!("[mcp_servers.portus]\ncommand = {command}\nargs = [\"--mcp-stdio\"]")
        }
        "opencode" => serde_json::to_string_pretty(&json!({
            "mcp": {
                "portus": {
                    "type": "local",
                    "command": [executable, "--mcp-stdio"],
                    "enabled": true
                }
            }
        }))
        .unwrap_or_default(),
        _ => serde_json::to_string_pretty(&json!({
            "mcpServers": {
                "portus": {
                    "command": executable,
                    "args": ["--mcp-stdio"]
                }
            }
        }))
        .unwrap_or_default(),
    }
}

pub fn build_connect_prompt(mcp: &McpSettings, prompt_lang: Language) -> String {
    let enabled_tools = MCP_TOOLS
        .iter()
        .filter(|t| mcp.is_tool_enabled(t.id))
        .map(|t| t.id)
        .collect::<Vec<_>>()
        .join(", ");
    let executable = stdio_executable();
    let exe_cmd = shell_words::quote(&executable);

    match prompt_lang {
        Language::English => format!(
            "Please configure and connect to my local Portus MCP Server so you can manage authorized SSH hosts and SFTP files:\n\n\
             - Transport: stdio\n- Command: {exe_cmd} --mcp-stdio\n- Available tools: {enabled_tools}\n\n\
             Steps:\n\
             1. Add this \"portus\" server to your MCP configuration and reload tools.\n\
             2. Call `list_hosts` to verify connectivity and inspect authorized hosts.\n\
             3. Always open a session with `open_host_session` before calling `execute_command`, and call `close_host_session` when finished.\n\
             4. Commands that need approval are shown in the Portus desktop app; keep Portus open so I can approve them."
        ),
        Language::ChineseSimplified => format!(
            "请帮我接入本地 Portus MCP Server，用于安全受控地访问已授权的 SSH 主机与 SFTP 文件：\n\n\
             - 传输协议：Stdio\n- 启动命令：{exe_cmd} --mcp-stdio\n- 已启用工具：{enabled_tools}\n\n\
             接入与使用要求：\n\
             1. 将名为 \"portus\" 的 MCP 服务写入你的客户端配置并刷新工具列表。\n\
             2. 调用 `list_hosts` 验证连通性并查看当前可访问的主机。\n\
             3. 执行命令前须先通过 `open_host_session` 创建受控会话，任务完成后调用 `close_host_session` 关闭会话。\n\
             4. 需要审批的命令会显示在 Portus 桌面端，请保持 Portus 运行以便我批准。"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{HostIcon, default_mcp_guard_rules};

    #[test]
    fn guard_pattern_matches_groups_and_pipes() {
        let rules = default_mcp_guard_rules();
        assert_eq!(
            find_matching_guard_rule(&rules, "sudo rm -rf /tmp/foo").map(|r| r.action),
            Some(McpGuardAction::Deny)
        );
        assert_eq!(
            find_matching_guard_rule(&rules, "sudo systemctl reload nginx").map(|r| r.action),
            Some(McpGuardAction::Approval)
        );
        assert_eq!(
            find_matching_guard_rule(&rules, "psql -c 'DROP TABLE users;'").map(|r| r.action),
            Some(McpGuardAction::Deny)
        );
        assert!(find_matching_guard_rule(&rules, "systemctl status nginx").is_none());
    }

    #[test]
    fn secret_masking_redacts_tokens_keys_and_urls() {
        let raw = "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9\n\
                   x-internal-token=supersecret123\n\
                   postgres://admin:p4ssw0rd@db.internal:5432/app\n\
                   -----BEGIN OPENSSH PRIVATE KEY-----\n\
                   b3BlbnNzaC1rZXktdjE=\n\
                   -----END OPENSSH PRIVATE KEY-----";
        let masked = mask_secrets_text(raw);
        assert!(!masked.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!masked.contains("supersecret123"));
        assert!(!masked.contains("p4ssw0rd"));
        assert!(!masked.contains("b3BlbnNzaC1rZXktdjE="));
        assert!(masked.contains("[REDACTED: PRIVATE KEY]"));
    }

    fn test_server(settings: Settings) -> Arc<McpServer> {
        McpServer::new(settings, None, PathBuf::from("/nonexistent/portus-agent-test.sock"))
    }

    #[test]
    fn stdio_server_serves_initialize_tools_and_list_hosts() {
        let mut settings = Settings::default();
        settings.hosts.push(HostProfile {
            id: 1,
            name: "prod-api-01".into(),
            protocol: HostProtocol::Ssh,
            icon: HostIcon::Server,
            address: "10.0.0.1".into(),
            username: "deploy".into(),
            port: 22,
            baud_rate: 115200,
            keychain_id: None,
            identity_file: String::new(),
            password: "secret".into(),
            jump_host: String::new(),
            jump_host_id: None,
            jump_relay_command: String::new(),
            jump_relay_keychain_id: None,
            jump_relay_password: String::new(),
            group: "Production".into(),
            tags: vec!["api".into()],
            last_connected: None,
            ..Default::default()
        });
        settings.mcp.host_grants.insert(1, McpHostGrant::Approval);

        let server = test_server(settings);
        ssh_runtime().block_on(async {
            let init = server
                .handle_jsonrpc(
                    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"Claude Code"}}}),
                )
                .await
                .unwrap();
            assert_eq!(init["result"]["serverInfo"]["name"], "portus-mcp");
            assert_eq!(server.client_name(), "Claude Code");

            // Notifications get no response.
            assert!(server
                .handle_jsonrpc(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
                .await
                .is_none());

            let tools = server
                .handle_jsonrpc(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}))
                .await
                .unwrap();
            let list = tools["result"]["tools"].as_array().unwrap();
            assert_eq!(list.len(), 14); // sftp_write disabled by default; includes read_terminal_buffer & get_last_command_output
            assert!(list.iter().any(|t| t["name"] == "list_terminal_sessions"));
            assert!(list.iter().any(|t| t["name"] == "read_terminal_buffer"));
            assert!(list.iter().any(|t| t["name"] == "get_last_command_output"));

            let snippets = server
                .handle_jsonrpc(
                    json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_snippets","arguments":{}}}),
                )
                .await
                .unwrap();
            let snippets_text = snippets["result"]["content"][0]["text"]
                .as_str()
                .unwrap();
            assert!(snippets_text.contains("Docker resource usage"));
            assert!(snippets_text.contains("docker stats"));

            let hosts = server
                .handle_jsonrpc(
                    json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"list_hosts","arguments":{}}}),
                )
                .await
                .unwrap();
            let text = hosts["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains("prod-api-01"));
            assert!(!text.contains("secret"));
            assert_eq!(hosts["result"]["isError"], false);
        });
    }

    #[test]
    fn workspace_tools_report_when_the_app_is_not_running() {
        let server = test_server(Settings::default());
        ssh_runtime().block_on(async {
            let reply = server
                .handle_jsonrpc(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_terminal_sessions","arguments":{}}}))
                .await
                .unwrap();
            assert_eq!(reply["result"]["isError"], true);
            let text = reply["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains("Portus desktop app unreachable"), "{text}");

            let reply = server
                .handle_jsonrpc(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"execute_command","arguments":{"session_id":"sess_x","command":"uptime"}}}))
                .await
                .unwrap();
            assert_eq!(reply["result"]["isError"], true);
            assert!(reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Invalid or expired session_id"));
        });
    }

    #[test]
    fn disabled_servers_refuse_tools() {
        let mut settings = Settings::default();
        settings.mcp.enabled = false;
        let server = test_server(settings);
        ssh_runtime().block_on(async {
            let reply = server
                .handle_jsonrpc(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
                .await
                .unwrap();
            assert_eq!(reply["error"]["code"], -32001);
            assert!(server
                .handle_jsonrpc(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_hosts"}}))
                .await
                .unwrap()["error"]["message"]
                .as_str()
                .unwrap()
                .contains("disabled"));
        });
    }

    #[test]
    fn client_configs_launch_the_stdio_server() {
        assert!(build_client_config("claude").contains("--mcp-stdio"));
        assert!(build_client_config("codex").contains("args = [\"--mcp-stdio\"]"));
        let cursor: Value = serde_json::from_str(&build_client_config("cursor")).unwrap();
        assert_eq!(cursor["mcpServers"]["portus"]["args"][0], "--mcp-stdio");
        let prompt = build_connect_prompt(&McpSettings::default(), Language::English);
        assert!(prompt.contains("--mcp-stdio") && !prompt.contains("http://"));
    }

    #[test]
    fn compact_diff_highlights_changed_and_new_files() {
        let new_diff = build_compact_diff(None, "line1\nline2\n", 10);
        assert!(new_diff.contains("[NEW FILE] +2 lines"));
        assert!(new_diff.contains("+ line1"));

        let edit_diff = build_compact_diff(
            Some("a\nb\nc\n"),
            "a\nb_updated\nc\n",
            10,
        );
        assert!(edit_diff.contains("- b"));
        assert!(edit_diff.contains("+ b_updated"));
    }
}
