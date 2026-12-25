use std::borrow::Cow;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_channel::Sender;
use russh::{ChannelMsg, client};
use tokio::sync::{mpsc, watch};

use super::prompts::strip_ansi;
use super::relay::open_relay_target_shell;
use super::{ClientHandler, SshUiEvent};

pub(super) const TELEMETRY_FAST_PROBE_CMD: &str = "L=$(cut -d' ' -f1-3 /proc/loadavg 2>/dev/null); \
    M=$(free -m 2>/dev/null | awk 'NR==2 {print $3, $2}'); \
    D=$(df -h / 2>/dev/null | awk 'NR==2 {print $5, $3}'); \
    U=$(uptime -p 2>/dev/null | sed 's/^up //'); \
    C=$(awk '/^cpu / {u=$2+$4; t=u+$5; if(t>0) printf \"%d\", (u*100)/t}' /proc/stat 2>/dev/null); \
    printf '%s|%s|%s|%s|%s\\n' \"$C\" \"$M\" \"$D\" \"$L\" \"$U\"";
pub(super) const TELEMETRY_PROBE_CMD: &str = "L=$(cut -d' ' -f1-3 /proc/loadavg 2>/dev/null); \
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
    fi; \
    if command -v herdr >/dev/null 2>&1; then \
      echo '===HERDR_SESSIONS==='; \
      if [ -S \"${XDG_CONFIG_HOME:-$HOME/.config}/herdr/herdr.sock\" ]; then echo default; fi; \
      for s in \"${XDG_CONFIG_HOME:-$HOME/.config}/herdr/sessions\"/*/herdr.sock; do \
        [ -S \"$s\" ] && basename \"$(dirname \"$s\")\"; \
      done; \
    fi";
pub(super) const TELEMETRY_FRAME_BEGIN: &str = "__BWK_TELE_B__";
pub(super) const TELEMETRY_FRAME_END: &str = "__BWK_TELE_E__";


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
    pub herdr_sessions: Vec<String>,
}


pub(super) const DOCKER_LOG_FRAME_BEGIN: &str = "__BWK_LOG_B__";
pub(super) const DOCKER_LOG_FRAME_END: &str = "__BWK_LOG_E__";
pub(super) const MAX_DOCKER_LOG_BYTES: usize = 512 * 1024;

pub(super) fn build_docker_logs_cmd(container: &str, tail: usize, timestamps: bool) -> String {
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

pub(super) async fn exec_docker_logs(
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

pub(super) const DOCKER_LOG_STREAM_END: &str = "__BWK_STREAM_E__";

pub(super) fn build_docker_logs_follow_cmd(container: &str, tail: usize, timestamps: bool) -> String {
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
pub(super) struct LogStreamAssembler {
    pending: Vec<u8>,
    buf: String,
    pub(super) started: bool,
    pub(super) finished: bool,
    end_code: Option<i64>,
}

impl LogStreamAssembler {
    pub(super) fn new(needs_begin: bool) -> Self {
        Self {
            pending: Vec::new(),
            buf: String::new(),
            started: !needs_begin,
            finished: false,
            end_code: None,
        }
    }

    pub(super) fn feed(&mut self, bytes: &[u8]) {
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
    pub(super) fn drain(&mut self) -> Option<String> {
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
    pub(super) fn flush(&mut self) -> Option<String> {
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
    pub(super) fn take_end_code(&mut self) -> Option<i64> {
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

pub(super) fn marker_prefix_len(buf: &str, marker: &str) -> usize {
    let max = marker.len().min(buf.len());
    let bytes = buf.as_bytes();
    (1..=max)
        .rev()
        .find(|len| marker.as_bytes().starts_with(&bytes[bytes.len() - len..]))
        .unwrap_or(0)
}

/// Snaps a byte index forward to the next char boundary of `buf`.
pub(super) fn snap_char_boundary(buf: &str, mut idx: usize) -> usize {
    while idx < buf.len() && !buf.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

/// Splits a trailing UTF-8 sequence that is missing continuation bytes.
/// Returns the decodable prefix and how many trailing bytes were held back.
pub(super) fn split_incomplete_utf8(bytes: &[u8]) -> (Cow<'_, str>, usize) {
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
pub(super) fn split_incomplete_escape(text: &str) -> (&str, Option<&str>) {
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

pub(super) async fn stream_docker_logs(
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
pub(super) async fn stream_relay_docker_logs(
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

pub(super) async fn stream_docker_logs_channel(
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

pub(super) async fn next_telemetry_probe(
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

pub(super) async fn poll_telemetry_loop(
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

pub(super) fn extract_framed_block<'a>(raw: &'a str, begin_marker: &str, end_marker: &str) -> Option<&'a str> {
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
pub(super) fn extract_framed_telemetry(raw: &str) -> Option<&str> {
    extract_framed_block(raw, TELEMETRY_FRAME_BEGIN, TELEMETRY_FRAME_END)
}

pub(super) fn parse_telemetry(text: &str, latency_ms: u32) -> Option<ServerTelemetry> {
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
    let mut herdr_sessions = Vec::new();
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
        if trimmed == "===HERDR_SESSIONS===" {
            section = 3;
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if section == 3 {
            if !herdr_sessions.iter().any(|s| s == trimmed) {
                herdr_sessions.push(trimmed.to_owned());
            }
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
        herdr_sessions,
    })
}
