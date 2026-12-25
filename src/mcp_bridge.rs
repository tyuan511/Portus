//! Link between the stdio MCP server (`Portus --mcp-stdio`, spawned on demand by
//! AI clients) and the running desktop app. The server process owns the SSH
//! sessions and the audit trail and exits with its client, so nothing stays
//! resident; the desktop app only mirrors that state for display and answers
//! approval requests. Everything travels over the agent control socket as one
//! JSON line per request and one per reply.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_channel::Sender;
use serde_json::{Value, json};

use crate::agent_bus::{AgentSessionSnapshot, send_socket_request};
use crate::mcp::{
    APPROVAL_TIMEOUT_SECS, MAX_AUDIT_SESSIONS, McpActiveSessionView, McpAuditSession,
    McpPendingApprovalView, McpSnapshot, McpUiEvent,
};

/// Socket calls that must not stall the server when the app is busy or gone.
const QUICK_CALL_TIMEOUT: Duration = Duration::from_millis(800);
/// Buffer-reading calls may wait up to 2s on the desktop app, so allow margin.
const BUFFER_CALL_TIMEOUT: Duration = Duration::from_secs(3);
/// The app already times approvals out itself; this only guards a lost reply.
const APPROVAL_CALL_TIMEOUT: Duration = Duration::from_secs(APPROVAL_TIMEOUT_SECS + 15);
/// How often the desktop mirror drops sessions whose TTL elapsed without a
/// follow-up call from the server that owns them.
const SWEEP_INTERVAL: Duration = Duration::from_secs(15);

/// Desktop-side state fed by the server over the socket: pending approvals
/// waiting for a click, active SSH sessions and the mirrored audit trail.
pub struct McpMonitor {
    inner: Mutex<MonitorInner>,
    wake: Condvar,
    events: Option<Sender<McpUiEvent>>,
}

#[derive(Default)]
struct MonitorInner {
    next_approval_id: u64,
    pending_approvals: Vec<PendingApproval>,
    active_sessions: HashMap<String, (McpActiveSessionView, Instant)>,
    revoked_sessions: HashSet<String>,
    audit_sessions: Vec<McpAuditSession>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalDecision {
    pub approved: bool,
    pub edited_cmd: Option<String>,
}

struct PendingApproval {
    view: McpPendingApprovalView,
    responder: Option<mpsc::Sender<ApprovalDecision>>,
}

impl McpMonitor {
    pub fn new(events: Option<Sender<McpUiEvent>>) -> Arc<Self> {
        let monitor = Arc::new(Self {
            inner: Mutex::new(MonitorInner::default()),
            wake: Condvar::new(),
            events,
        });
        if monitor.events.is_some() {
            let ticker = Arc::clone(&monitor);
            std::thread::Builder::new()
                .name("portus-mcp-monitor".into())
                .spawn(move || {
                    // Park with zero wakeups while no MCP sessions are active;
                    // only tick every SWEEP_INTERVAL when sessions exist.
                    loop {
                        {
                            let mut guard = ticker.lock();
                            while guard.active_sessions.is_empty() {
                                guard = ticker
                                    .wake
                                    .wait(guard)
                                    .unwrap_or_else(PoisonError::into_inner);
                            }
                            let _ = ticker
                                .wake
                                .wait_timeout(guard, SWEEP_INTERVAL)
                                .unwrap_or_else(PoisonError::into_inner);
                        }
                        ticker.sweep_expired_sessions();
                    }
                })
                .ok();
        }
        monitor
    }

    /// Handles the MCP ops of the agent control socket. Returns `None` when
    /// `request` is not one of them so the caller can treat it as a ctl op.
    /// Runs on the caller's socket thread; an approval request blocks there
    /// until the user answers or the approval times out.
    pub fn handle_bus_request(&self, request: &Value) -> Option<Value> {
        Some(match request.get("op").and_then(Value::as_str)? {
            "approval_request" => self.approval_request(
                &request["request"],
                Duration::from_secs(APPROVAL_TIMEOUT_SECS),
            ),
            "audit" => match serde_json::from_value(request["session"].clone()) {
                Ok(session) => {
                    self.upsert_audit(session);
                    ok()
                }
                Err(error) => err(format!("Invalid audit session: {error}")),
            },
            "session" => match serde_json::from_value(request["session"].clone()) {
                Ok(session) => {
                    self.upsert_session(session);
                    ok()
                }
                Err(error) => err(format!("Invalid session: {error}")),
            },
            "session_closed" => {
                self.close_session(request["session_id"].as_str().unwrap_or_default());
                ok()
            }
            "session_check" => json!({
                "ok": true,
                "revoked": self.lock().revoked_sessions.contains(
                    request["session_id"].as_str().unwrap_or_default()
                ),
            }),
            _ => return None,
        })
    }

    fn approval_request(&self, payload: &Value, timeout: Duration) -> Value {
        let mut view: McpPendingApprovalView = match serde_json::from_value(payload.clone()) {
            Ok(view) => view,
            Err(error) => return err(format!("Invalid approval request: {error}")),
        };
        // IDs are handed out here so several servers never collide.
        let (tx, rx) = mpsc::channel();
        let id = {
            let mut inner = self.lock();
            inner.next_approval_id += 1;
            view.id = inner.next_approval_id;
            let id = view.id;
            inner.pending_approvals.insert(
                0,
                PendingApproval {
                    view: view.clone(),
                    responder: Some(tx),
                },
            );
            id
        };
        self.emit(McpUiEvent::ApprovalRequested(view));
        self.emit(McpUiEvent::Changed);

        let decision = rx.recv_timeout(timeout).unwrap_or(ApprovalDecision {
            approved: false,
            edited_cmd: None,
        });
        if !decision.approved {
            // Answered entries are removed by resolve_approval; drop timed-out ones.
            let mut inner = self.lock();
            let before = inner.pending_approvals.len();
            inner.pending_approvals.retain(|p| p.view.id != id);
            let removed = inner.pending_approvals.len() != before;
            drop(inner);
            if removed {
                self.emit(McpUiEvent::ApprovalResolved { id });
                self.emit(McpUiEvent::Changed);
            }
        }
        json!({
            "ok": true,
            "approved": decision.approved,
            "edited_cmd": decision.edited_cmd,
        })
    }

    fn upsert_audit(&self, session: McpAuditSession) {
        {
            let mut inner = self.lock();
            match inner.audit_sessions.iter_mut().find(|s| s.id == session.id) {
                Some(existing) => *existing = session,
                None => {
                    inner.audit_sessions.insert(0, session);
                    inner.audit_sessions.truncate(MAX_AUDIT_SESSIONS);
                }
            }
        }
        self.emit(McpUiEvent::Changed);
    }

    fn upsert_session(&self, view: McpActiveSessionView) {
        let expires_at = Instant::now() + Duration::from_secs(view.ttl_left_secs);
        self.lock()
            .active_sessions
            .insert(view.id.clone(), (view, expires_at));
        self.wake.notify_one();
        self.emit(McpUiEvent::Changed);
    }

    fn close_session(&self, session_id: &str) {
        {
            let mut inner = self.lock();
            inner.active_sessions.remove(session_id);
            inner.revoked_sessions.remove(session_id);
        }
        self.emit(McpUiEvent::Changed);
    }

    fn sweep_expired_sessions(&self) {
        let now = Instant::now();
        let expired: Vec<String> = {
            let inner = self.lock();
            inner
                .active_sessions
                .iter()
                .filter(|(_, (_, expires_at))| *expires_at <= now)
                .map(|(id, _)| id.clone())
                .collect()
        };
        for id in expired {
            self.close_session(&id);
        }
    }

    pub fn snapshot(&self) -> McpSnapshot {
        let inner = self.lock();
        let now = Instant::now();
        let mut active_sessions: Vec<McpActiveSessionView> = inner
            .active_sessions
            .values()
            .map(|(view, expires_at)| McpActiveSessionView {
                ttl_left_secs: expires_at.saturating_duration_since(now).as_secs(),
                ..view.clone()
            })
            .collect();
        active_sessions.sort_by(|a, b| a.id.cmp(&b.id));
        McpSnapshot {
            pending_approvals: inner
                .pending_approvals
                .iter()
                .map(|p| p.view.clone())
                .collect(),
            active_sessions,
            audit_sessions: inner.audit_sessions.clone(),
        }
    }

    pub fn pending_count(&self) -> usize {
        self.lock().pending_approvals.len()
    }

    /// Adds a fake request so the approval queue can be tried without a client.
    pub fn simulate_approval(&self, language: crate::settings::Language) {
        let view = {
            let mut inner = self.lock();
            let samples = [
                (
                    "Claude Code",
                    "sudo nginx -t && sudo systemctl reload nginx",
                    language.text(
                        "Matched rule: Service stop/restart/reload",
                        "命中规则：服务启停与重载",
                    ),
                ),
                (
                    "Antigravity",
                    "docker compose -f /var/www/api/docker-compose.yml restart api-gateway",
                    language.text(
                        "Matched rule: Service stop/restart/reload",
                        "命中规则：服务启停与重载",
                    ),
                ),
                (
                    "Cursor",
                    "chmod 777 /var/log/portus",
                    language.text(
                        "Matched rule: Broad permission change",
                        "命中规则：大范围权限变更",
                    ),
                ),
            ];
            inner.next_approval_id += 1;
            let id = inner.next_approval_id;
            let (client, cmd, reason) = samples[(id as usize - 1) % samples.len()];
            let now = crate::mcp::format_hms_now();
            let view = McpPendingApprovalView {
                id,
                client: client.to_owned(),
                host: "prod-api-01".to_owned(),
                session_id: format!("sess_sim{id}"),
                tool: "execute_command".to_owned(),
                cmd: cmd.to_owned(),
                reason: reason.to_owned(),
                time: now,
            };
            inner.pending_approvals.insert(
                0,
                PendingApproval {
                    view: view.clone(),
                    responder: None,
                },
            );
            view
        };
        self.emit(McpUiEvent::ApprovalRequested(view));
        self.emit(McpUiEvent::Changed);
    }

    pub fn resolve_approval(&self, id: u64, approved: bool) -> Option<McpPendingApprovalView> {
        self.resolve_approval_with_edit(id, approved, None)
    }

    pub fn resolve_approval_with_edit(
        &self,
        id: u64,
        approved: bool,
        edited_cmd: Option<String>,
    ) -> Option<McpPendingApprovalView> {
        let entry = {
            let mut inner = self.lock();
            let pos = inner
                .pending_approvals
                .iter()
                .position(|p| p.view.id == id)?;
            inner.pending_approvals.remove(pos)
        };
        let edited_cmd = edited_cmd
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        // A server that already gave up just drops the reply.
        let _ = entry.responder.map(|tx| {
            tx.send(ApprovalDecision {
                approved,
                edited_cmd,
            })
        });
        self.emit(McpUiEvent::ApprovalResolved { id });
        self.emit(McpUiEvent::Changed);
        Some(entry.view)
    }

    /// Revokes a session the server still holds. The server checks for this
    /// before every call on the session and tears it down when it sees it.
    pub fn kill_session(&self, session_id: &str) -> bool {
        let mut inner = self.lock();
        if inner.active_sessions.remove(session_id).is_none() {
            return false;
        }
        inner.revoked_sessions.insert(session_id.to_owned());
        drop(inner);
        self.emit(McpUiEvent::Changed);
        true
    }

    fn lock(&self) -> MutexGuard<'_, MonitorInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn emit(&self, event: McpUiEvent) {
        if let Some(tx) = &self.events {
            let _ = tx.try_send(event);
        }
    }
}

fn ok() -> Value {
    json!({ "ok": true })
}

fn err(message: impl Into<String>) -> Value {
    json!({ "ok": false, "error": message.into() })
}

// Calls from the server (stdio) process. Each is a single blocking socket round
// trip; they fail fast when the desktop app is not running.

pub fn request_approval(
    socket: &Path,
    request: &McpPendingApprovalView,
) -> Result<ApprovalDecision, String> {
    let reply = send_socket_request(
        socket,
        &json!({ "op": "approval_request", "request": request }),
        Some(APPROVAL_CALL_TIMEOUT),
    )?;
    let reply: Value = serde_json::from_str(&reply).map_err(|e| format!("Invalid reply: {e}"))?;
    if reply["ok"].as_bool() != Some(true) {
        return Err(reply["error"]
            .as_str()
            .unwrap_or("Approval request failed")
            .to_owned());
    }
    Ok(ApprovalDecision {
        approved: reply["approved"].as_bool().unwrap_or(false),
        edited_cmd: reply["edited_cmd"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    })
}

pub fn publish_audit(socket: &Path, session: &McpAuditSession) {
    publish(socket, json!({ "op": "audit", "session": session }));
}

pub fn publish_session(socket: &Path, session: &McpActiveSessionView) {
    publish(socket, json!({ "op": "session", "session": session }));
}

pub fn publish_session_closed(socket: &Path, session_id: &str) {
    publish(
        socket,
        json!({ "op": "session_closed", "session_id": session_id }),
    );
}

/// Whether the user revoked `session_id` in the desktop app. Any failure to
/// reach the app counts as "not revoked" so an offline app never blocks work.
pub fn session_revoked(socket: &Path, session_id: &str) -> bool {
    send_socket_request(
        socket,
        &json!({ "op": "session_check", "session_id": session_id }),
        Some(QUICK_CALL_TIMEOUT),
    )
    .ok()
    .and_then(|reply| serde_json::from_str::<Value>(&reply).ok())
    .is_some_and(|reply| reply["revoked"].as_bool().unwrap_or(false))
}

pub fn list_terminal_sessions(socket: &Path) -> Result<Vec<AgentSessionSnapshot>, String> {
    let reply = ctl(socket, json!({ "op": "list" }))?;
    reply
        .get("sessions")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(|e| format!("Invalid sessions reply: {e}"))
}

pub fn notify_session(
    socket: &Path,
    session_id: Option<&str>,
    title: Option<&str>,
    body: &str,
) -> Result<(), String> {
    ctl(
        socket,
        json!({ "op": "notify", "session_id": session_id, "title": title, "body": body }),
    )
    .map(|_| ())
}

pub fn set_session_status(
    socket: &Path,
    session_id: Option<&str>,
    state: &str,
    message: Option<&str>,
    progress: Option<u8>,
) -> Result<(), String> {
    ctl(
        socket,
        json!({
            "op": "status",
            "session_id": session_id,
            "state": state,
            "message": message,
            "progress": progress,
        }),
    )
    .map(|_| ())
}

pub fn open_split_pane(socket: &Path, cwd: Option<&str>) -> Result<(), String> {
    ctl(socket, json!({ "op": "split", "cwd": cwd })).map(|_| ())
}

pub fn read_terminal_buffer(
    socket: &Path,
    session_id: Option<&str>,
    lines: usize,
) -> Result<String, String> {
    let reply = ctl_with_timeout(
        socket,
        json!({ "op": "read_buffer", "session_id": session_id, "lines": lines }),
        BUFFER_CALL_TIMEOUT,
    )?;
    Ok(reply["content"].as_str().unwrap_or_default().to_owned())
}

pub fn get_last_command_output(
    socket: &Path,
    session_id: Option<&str>,
) -> Result<String, String> {
    let reply = ctl_with_timeout(
        socket,
        json!({ "op": "last_output", "session_id": session_id }),
        BUFFER_CALL_TIMEOUT,
    )?;
    Ok(reply["content"].as_str().unwrap_or_default().to_owned())
}

fn ctl(socket: &Path, payload: Value) -> Result<Value, String> {
    ctl_with_timeout(socket, payload, QUICK_CALL_TIMEOUT)
}

fn ctl_with_timeout(socket: &Path, payload: Value, timeout: Duration) -> Result<Value, String> {
    let reply = send_socket_request(socket, &payload, Some(timeout))?;
    let reply: Value = serde_json::from_str(&reply).map_err(|e| format!("Invalid reply: {e}"))?;
    if reply["ok"].as_bool() != Some(true) {
        return Err(reply["error"]
            .as_str()
            .unwrap_or("Portus rejected the request")
            .to_owned());
    }
    Ok(reply)
}

/// Fire-and-forget updates; the desktop app may well not be running.
fn publish(socket: &Path, payload: Value) {
    let _ = send_socket_request(socket, &payload, Some(QUICK_CALL_TIMEOUT));
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::agent_bus::{AgentBus, AgentControlCommand};
    use crate::mcp::{AuditVerdict, McpAuditEvent};
    use crate::settings::{Language, McpHostGrant};

    struct Running {
        monitor: Arc<McpMonitor>,
        events: async_channel::Receiver<McpUiEvent>,
        // Kept alive so ctl ops find a workspace that accepts commands.
        _commands: async_channel::Receiver<AgentControlCommand>,
    }

    fn start_monitor(socket: &Path) -> Running {
        let (events, events_rx) = async_channel::unbounded();
        let monitor = McpMonitor::new(Some(events));
        let (commands, commands_rx) = async_channel::unbounded::<AgentControlCommand>();
        let bus = AgentBus::new(commands, Arc::clone(&monitor));
        let path = socket.to_path_buf();
        std::thread::spawn(move || bus.serve(&path));
        for _ in 0..200 {
            if socket.exists() {
                return Running {
                    monitor,
                    events: events_rx,
                    _commands: commands_rx,
                };
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("socket {} never appeared", socket.display());
    }

    fn approval_request() -> Value {
        json!({
            "id": 0,
            "client": "Claude Code",
            "host": "prod",
            "session_id": "sess_1",
            "tool": "execute_command",
            "cmd": "systemctl restart nginx",
            "reason": "Matched rule",
            "time": "10:00"
        })
    }

    fn audit(session_id: &str, verdict: AuditVerdict, output: &str) -> McpAuditSession {
        McpAuditSession {
            id: session_id.to_owned(),
            client: "Claude Code".into(),
            host: "prod".into(),
            started: "10:00".into(),
            active: true,
            verdict,
            events: vec![McpAuditEvent {
                ts: "10:00:01".into(),
                tool: "execute_command".into(),
                summary: "uptime".into(),
                verdict,
                output: output.to_owned(),
            }],
            audit_hash: "abc".into(),
        }
    }

    #[test]
    fn mirror_tracks_sessions_audit_and_revocation() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("bus.sock");
        let Running { monitor, .. } = start_monitor(&socket);

        publish_session(
            &socket,
            &McpActiveSessionView {
                id: "sess_1".into(),
                client: "Claude Code".into(),
                host: "prod".into(),
                grant: McpHostGrant::Readonly,
                ttl_left_secs: 600,
                cmds: 0,
                started: "10:00".into(),
            },
        );
        publish_audit(&socket, &audit("sess_1", AuditVerdict::Allow, "load 0.1"));
        let snapshot = monitor.snapshot();
        assert_eq!(snapshot.active_sessions.len(), 1);
        assert_eq!(snapshot.active_sessions[0].host, "prod");
        assert!(snapshot.active_sessions[0].ttl_left_secs <= 600);
        assert_eq!(snapshot.audit_sessions[0].events[0].output, "load 0.1");

        assert!(!session_revoked(&socket, "sess_1"));
        assert!(monitor.kill_session("sess_1"));
        assert!(monitor.snapshot().active_sessions.is_empty());
        assert!(session_revoked(&socket, "sess_1"));

        publish_session_closed(&socket, "sess_1");
        assert!(!session_revoked(&socket, "sess_1"));
        publish_audit(&socket, &audit("sess_1", AuditVerdict::Denied, "revoked"));
        let snapshot = monitor.snapshot();
        assert_eq!(snapshot.audit_sessions.len(), 1);
        assert_eq!(snapshot.audit_sessions[0].verdict, AuditVerdict::Denied);
    }

    #[test]
    fn approvals_round_trip_and_time_out() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("bus.sock");
        let Running {
            monitor, events, ..
        } = start_monitor(&socket);
        let request: McpPendingApprovalView = serde_json::from_value(approval_request()).unwrap();

        let (socket_a, request_a) = (socket.clone(), request.clone());
        let server = std::thread::spawn(move || request_approval(&socket_a, &request_a));
        let (id, client) = wait_for_pending(&monitor);
        assert_eq!(client, "Claude Code");
        assert!(matches!(
            events.recv_blocking(),
            Ok(McpUiEvent::ApprovalRequested { .. })
        ));
        assert!(monitor.resolve_approval(id, true).is_some());
        assert_eq!(
            server.join().unwrap(),
            Ok(ApprovalDecision {
                approved: true,
                edited_cmd: None,
            })
        );
        assert!(monitor.snapshot().pending_approvals.is_empty());
        assert!(monitor.resolve_approval(id, true).is_none());

        let denied = monitor.approval_request(&approval_request(), Duration::from_millis(20));
        assert_eq!(denied["approved"], false);
        assert!(monitor.snapshot().pending_approvals.is_empty());
    }

    fn wait_for_pending(monitor: &McpMonitor) -> (u64, String) {
        for _ in 0..200 {
            let snapshot = monitor.snapshot();
            if let Some(p) = snapshot.pending_approvals.first() {
                return (p.id, p.client.clone());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no pending approval appeared");
    }

    #[test]
    fn ctl_ops_fall_through_and_bad_payloads_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("bus.sock");
        let Running {
            monitor: _monitor,
            events: _events,
            _commands,
        } = start_monitor(&socket);
        assert!(list_terminal_sessions(&socket).unwrap().is_empty());
        notify_session(&socket, None, Some("Title"), "hello").unwrap();
        set_session_status(&socket, Some("pane-1"), "idle", None, None).unwrap();
        open_split_pane(&socket, None).unwrap();

        let bad = json!({ "op": "audit", "session": 42 });
        let reply = send_socket_request(&socket, &bad, Some(QUICK_CALL_TIMEOUT)).unwrap();
        assert!(reply.contains("\"ok\":false"));
        let request: McpPendingApprovalView = serde_json::from_value(approval_request()).unwrap();
        assert!(request_approval(&dir.path().join("missing.sock"), &request).is_err());
        let _ = Language::English;
    }
}
