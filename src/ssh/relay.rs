use std::sync::Arc;
use std::time::{Duration, Instant};

use async_channel::Sender;
use base64::Engine as _;
use gpui_terminal::TerminalSink;
use rand::Rng as _;
use russh::{ChannelMsg, Disconnect, client};
use tokio::sync::{mpsc, watch};

use super::prompts::{
    append_tail, is_host_key_prompt, is_password_prompt,
    is_relay_auth_failure, is_shell_prompt, is_ssh_connect_failure, strip_ansi,
    strip_echoed_command,
};
use super::telemetry::{
    DOCKER_LOG_FRAME_BEGIN, DOCKER_LOG_FRAME_END,
    MAX_DOCKER_LOG_BYTES, build_docker_logs_cmd,
    TELEMETRY_FRAME_BEGIN, TELEMETRY_FRAME_END, TELEMETRY_PROBE_CMD,
    extract_framed_block, next_telemetry_probe, parse_telemetry, stream_relay_docker_logs,
};
use super::{
    ClientHandler, CommandQueue, SshCommand, SshControlRequest, SshPromptKind, SshUiEvent,
    request_prompt,
};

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
    pub(super) jump_ssh: Arc<client::Handle<ClientHandler>>,
    pub(super) relay_commands: Vec<String>,
    pub(super) relay_password: Option<String>,
    pub(super) target_cmd: String,
    pub(super) target_password: Option<String>,
    pub(super) channel: tokio::sync::Mutex<Option<russh::Channel<russh::client::Msg>>>,
}

#[derive(Clone)]

pub(super) enum RelayOutcome {
    Completed,
    UserTakeover,
    Closed(Option<i32>),
    Terminated,
}

pub(super) enum TargetHandoff {
    Ready { remaining_pw: Option<String> },
    Closed(Option<i32>),
    Terminated,
}

/// Suppresses the echoed `ssh ...` command line and any automated target password
/// prompt so the terminal starts cleanly with the final target host's output.
pub(super) async fn wait_for_target_handoff(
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

pub(super) const MAX_MUTED_BUF: usize = 65_536;

pub(super) fn push_muted(buf: &mut Vec<u8>, data: &[u8]) {
    if buf.len() + data.len() > MAX_MUTED_BUF {
        let excess = (buf.len() + data.len()).saturating_sub(MAX_MUTED_BUF);
        let drain = excess.min(buf.len());
        buf.drain(..drain);
    }
    buf.extend_from_slice(data);
}

pub(super) async fn wait_for_initial_shell(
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

pub(super) async fn run_relay_step(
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

pub(super) async fn run_framed_relay_cmd(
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

pub(super) async fn open_relay_target_shell(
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

pub(super) enum RelayExecError {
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

pub(super) struct RelayFrameParser {
    begin_marker: String,
    end_prefix: String,
    max_bytes: usize,
    started: bool,
    pending_line: String,
    body: String,
    truncated: bool,
}

impl RelayFrameParser {
    pub(super) fn new(nonce: &str, max_bytes: usize) -> Self {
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

    pub(super) fn push(&mut self, chunk: &str) -> Option<RelayExecOutput> {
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

pub(super) fn gen_relay_nonce() -> String {
    let mut bytes = [0u8; 8];
    rand::rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

pub(super) const MAX_RELAY_WRITE_BYTES: usize = 2 * 1024 * 1024;

pub(super) fn build_relay_exec_payload(command: &str, nonce: &str) -> String {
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

pub(super) fn build_relay_list_dir_command(path: &str) -> String {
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

pub(super) fn parse_relay_dir_listing(raw: &str) -> Result<Vec<RelayDirEntry>, String> {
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

pub(super) fn build_relay_read_file_command(path: &str, max_bytes: usize) -> String {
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

pub(super) fn build_relay_write_file_payload(path: &str, content: &[u8], nonce: &str) -> String {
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

pub(super) async fn exec_relay_docker_logs(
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

pub(super) async fn poll_relay_telemetry_loop(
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

pub(super) async fn wait_headless_prompt_result(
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

pub(super) async fn drain_headless_briefly(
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
