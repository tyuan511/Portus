//! Internal Unix domain socket bridge between `Portus --mcp-stdio` child
//! processes and the running Portus desktop workspace (MCP approvals, audit
//! mirroring, and active terminal session inspection). AI agent runtime
//! orchestration is provided exclusively by `crate::herdr`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_channel::Sender;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::mcp_bridge::McpMonitor;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentSessionSnapshot {
    pub session_id: String,
    pub title: String,
    pub is_ssh: bool,
    pub host: Option<String>,
    pub cwd: Option<String>,
    pub state: String,
    pub progress: Option<u8>,
    pub attention_message: Option<String>,
    pub unread: bool,
}

#[derive(Clone, Debug)]
pub enum AgentControlCommand {
    Notify {
        session_id: Option<String>,
        title: Option<String>,
        body: String,
    },
    SetStatus {
        session_id: Option<String>,
        state: String,
        message: Option<String>,
        progress: Option<u8>,
    },
    SplitPane {
        cwd: Option<String>,
    },
    OpenFile {
        path: String,
    },
    ReadTerminalBuffer {
        session_id: Option<String>,
        lines: usize,
        last_command_only: bool,
        reply: std::sync::mpsc::SyncSender<Result<String, String>>,
    },
}

#[derive(Debug, Deserialize)]
struct BusRequest {
    op: String,
    session_id: Option<String>,
    title: Option<String>,
    body: Option<String>,
    state: Option<String>,
    message: Option<String>,
    progress: Option<u8>,
    cwd: Option<String>,
    path: Option<String>,
    lines: Option<usize>,
}

pub struct AgentBus {
    sessions: Arc<Mutex<Vec<AgentSessionSnapshot>>>,
    commands: Sender<AgentControlCommand>,
    mcp: Arc<McpMonitor>,
}

impl AgentBus {
    pub fn start(commands: Sender<AgentControlCommand>, mcp: Arc<McpMonitor>) -> Arc<Self> {
        let bus = Self::new(commands, mcp);
        #[cfg(unix)]
        {
            let socket_path = socket_path();
            let bus_bg = Arc::clone(&bus);
            std::thread::Builder::new()
                .name("portus-agent-bus".into())
                .spawn(move || bus_bg.serve(&socket_path))
                .ok();
        }
        bus
    }

    pub fn new(commands: Sender<AgentControlCommand>, mcp: Arc<McpMonitor>) -> Arc<Self> {
        Arc::new(Self {
            sessions: Arc::new(Mutex::new(Vec::new())),
            commands,
            mcp,
        })
    }

    /// Accepts connections until the process exits. One thread per connection;
    /// MCP approval requests park their thread until the user answers.
    #[cfg(unix)]
    pub fn serve(self: Arc<Self>, path: &Path) {
        run_unix_server(self, path);
    }

    pub fn update_sessions(&self, next: Vec<AgentSessionSnapshot>) {
        if let Ok(mut guard) = self.sessions.lock() {
            *guard = next;
        }
    }

    pub fn sessions_snapshot(&self) -> Vec<AgentSessionSnapshot> {
        self.sessions
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn send_command(&self, cmd: AgentControlCommand) -> Result<(), String> {
        self.commands
            .try_send(cmd)
            .map_err(|_| "Portus workspace is not accepting commands.".to_owned())
    }

    fn handle_request_json(&self, line: &str) -> Value {
        let value: Value = match serde_json::from_str(line.trim()) {
            Ok(value) => value,
            Err(err) => return json!({ "ok": false, "error": format!("Invalid JSON: {err}") }),
        };
        if let Some(reply) = self.mcp.handle_bus_request(&value) {
            return reply;
        }
        let req: BusRequest = match serde_json::from_value(value) {
            Ok(req) => req,
            Err(err) => return json!({ "ok": false, "error": format!("Invalid request: {err}") }),
        };

        match req.op.as_str() {
            "list" => {
                let sessions = self.sessions_snapshot();
                json!({ "ok": true, "sessions": sessions })
            }
            "notify" => {
                let body = req
                    .body
                    .or(req.message)
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                if body.is_empty() {
                    return json!({ "ok": false, "error": "Missing notification body" });
                }
                match self.send_command(AgentControlCommand::Notify {
                    session_id: req.session_id,
                    title: req.title,
                    body,
                }) {
                    Ok(()) => json!({ "ok": true }),
                    Err(err) => json!({ "ok": false, "error": err }),
                }
            }
            "status" => {
                let state = req.state.unwrap_or_else(|| "running".to_owned());
                match self.send_command(AgentControlCommand::SetStatus {
                    session_id: req.session_id,
                    state,
                    message: req.message.or(req.body),
                    progress: req.progress.map(|p| p.min(100)),
                }) {
                    Ok(()) => json!({ "ok": true }),
                    Err(err) => json!({ "ok": false, "error": err }),
                }
            }
            "split" => match self.send_command(AgentControlCommand::SplitPane { cwd: req.cwd }) {
                Ok(()) => json!({ "ok": true }),
                Err(err) => json!({ "ok": false, "error": err }),
            },
            "open" => {
                let Some(path) = req.path.filter(|p| !p.trim().is_empty()) else {
                    return json!({ "ok": false, "error": "Missing path" });
                };
                match self.send_command(AgentControlCommand::OpenFile { path }) {
                    Ok(()) => json!({ "ok": true }),
                    Err(err) => json!({ "ok": false, "error": err }),
                }
            }
            "read_buffer" | "last_output" => {
                let last_command_only = req.op == "last_output";
                let lines = req.lines.unwrap_or(120).clamp(1, 2000);
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                if let Err(err) = self.send_command(AgentControlCommand::ReadTerminalBuffer {
                    session_id: req.session_id,
                    lines,
                    last_command_only,
                    reply: tx,
                }) {
                    return json!({ "ok": false, "error": err });
                }
                match rx.recv_timeout(Duration::from_secs(2)) {
                    Ok(Ok(content)) => json!({ "ok": true, "content": content }),
                    Ok(Err(err)) => json!({ "ok": false, "error": err }),
                    Err(_) => json!({ "ok": false, "error": "Timed out reading terminal buffer" }),
                }
            }
            other => json!({ "ok": false, "error": format!("Unknown op: {other}") }),
        }
    }
}

pub fn default_socket_path() -> PathBuf {
    if let Ok(dir) = crate::settings::config_dir() {
        return dir.join("agent.sock");
    }
    std::env::temp_dir().join("portus-agent.sock")
}

/// Where the desktop app listens: `$PORTUS_SOCKET` inside its terminals, the
/// config directory's `agent.sock` everywhere else.
pub fn socket_path() -> PathBuf {
    std::env::var("PORTUS_SOCKET")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_socket_path)
}

#[cfg(unix)]
fn run_unix_server(bus: Arc<AgentBus>, path: &Path) {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::remove_file(path);
    let Ok(listener) = UnixListener::bind(path) else {
        return;
    };
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));

    for stream in listener.incoming().flatten() {
        let bus = Arc::clone(&bus);
        std::thread::spawn(move || {
            // Bound socket I/O so hung clients can never leak OS threads.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let reply = bus.handle_request_json(&line);
            let mut writer = &stream;
            let _ = writeln!(writer, "{reply}");
        });
    }
}

/// One request line in, one reply line out. `timeout` bounds the wait for the
/// reply; the MCP bridge uses short deadlines.
#[cfg(unix)]
pub(crate) fn send_socket_request(
    socket: &Path,
    payload: &Value,
    timeout: Option<Duration>,
) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket)
        .map_err(|e| format!("Could not connect to {}: {e}", socket.display()))?;
    stream.set_read_timeout(timeout).map_err(|e| e.to_string())?;
    let serialized = serde_json::to_string(payload).map_err(|e| e.to_string())?;
    writeln!(stream, "{serialized}").map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(line.trim().to_owned())
}

#[cfg(not(unix))]
pub(crate) fn send_socket_request(
    _socket: &Path,
    _payload: &Value,
    _timeout: Option<Duration>,
) -> Result<String, String> {
    Err("Unix socket agent bus is only supported on Unix platforms.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn bus_handles_list_and_notify_over_unix_socket() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("agent-test.sock");
        let (tx, rx) = async_channel::unbounded();
        let bus = AgentBus::new(tx, McpMonitor::new(None));
        bus.sessions
            .lock()
            .unwrap()
            .push(AgentSessionSnapshot {
                session_id: "sess-1".into(),
                title: "portus".into(),
                is_ssh: false,
                host: None,
                cwd: Some("/tmp".into()),
                state: "running".into(),
                progress: Some(42),
                attention_message: None,
                unread: false,
            });

        let bus_srv = Arc::clone(&bus);
        let sock_srv = sock.clone();
        std::thread::spawn(move || run_unix_server(bus_srv, &sock_srv));

        for _ in 0..40 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let list_reply = send_socket_request(&sock, &json!({ "op": "list" }), None).unwrap();
        let list_val: Value = serde_json::from_str(&list_reply).unwrap();
        assert_eq!(list_val["ok"], true);
        assert_eq!(list_val["sessions"][0]["session_id"], "sess-1");

        let notify_reply = send_socket_request(
            &sock,
            &json!({ "op": "notify", "session_id": "sess-1", "title": "Claude", "body": "Approve?" }),
            None,
        )
        .unwrap();
        let notify_val: Value = serde_json::from_str(&notify_reply).unwrap();
        assert_eq!(notify_val["ok"], true);

        let cmd = rx.try_recv().unwrap();
        match cmd {
            AgentControlCommand::Notify {
                session_id,
                title,
                body,
            } => {
                assert_eq!(session_id.as_deref(), Some("sess-1"));
                assert_eq!(title.as_deref(), Some("Claude"));
                assert_eq!(body, "Approve?");
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }
}
