//! Streaming sideband OSC parser for modern AI-agent CLI protocols:
//! - OSC 7 (current working directory)
//! - OSC 9 (iTerm2/ConEmu notifications) and OSC 9;4 (task progress reporting)
//! - OSC 99 (Kitty desktop notifications, including multi-part payloads)
//! - OSC 777 (rxvt/VTE desktop notifications)
//! - OSC 133 (FinalTerm / shell integration prompt & command markers)
//! - tmux DCS passthrough (`ESC P tmux; ... ESC \`) unwrapping

use std::collections::HashMap;

use memchr::{memchr, memchr3};

const MAX_OSC_BYTES: usize = 64 * 1024;
const MAX_DCS_BYTES: usize = 64 * 1024;
const MAX_GRAPHICS_BYTES: usize = 16 * 1024 * 1024;
const MAX_KITTY_PENDING: usize = 16;

/// Progress bar state reported via `OSC 9;4;state;progress`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TerminalProgress {
    #[default]
    Hidden,
    Normal(u8),
    Error(Option<u8>),
    Indeterminate,
    Paused(Option<u8>),
}

impl TerminalProgress {
    pub fn is_active(self) -> bool {
        !matches!(self, Self::Hidden)
    }
}

/// Shell integration markers reported via `OSC 133;A|B|C|D`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellMark {
    /// `OSC 133;A` - start of shell prompt.
    PromptStart,
    /// `OSC 133;B` - end of prompt / start of user input.
    PromptEnd,
    /// `OSC 133;C` - start of command execution / output.
    CommandStart,
    /// `OSC 133;D[;exit_code]` - end of command execution.
    CommandFinished(Option<i32>),
}

/// Parsed sideband OSC event emitted during `Grid::feed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OscEvent {
    Cwd(String),
    Progress(TerminalProgress),
    Notification {
        title: Option<String>,
        body:  String,
    },
    ShellMark(ShellMark),
}

/// Graphics escape payload extracted during terminal stream scanning, tagged
/// with the byte offset in the current `feed` slice where the escape closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphicsEscape {
    Kitty {
        payload:    Vec<u8>,
        end_offset: usize,
    },
    Sixel {
        data:       Vec<u8>,
        end_offset: usize,
    },
}

impl GraphicsEscape {
    pub(crate) fn end_offset(&self) -> usize {
        match self {
            Self::Kitty { end_offset, .. } | Self::Sixel { end_offset, .. } => *end_offset,
        }
    }

    fn set_end_offset(&mut self, offset: usize) {
        match self {
            Self::Kitty { end_offset, .. } | Self::Sixel { end_offset, .. } => *end_offset = offset,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanState {
    Ground,
    Escape,
    Osc,
    OscEscape,
    Dcs,
    DcsEscape,
    Apc,
    ApcEscape,
}

#[derive(Debug, Default)]
struct KittyNotifAcc {
    title: String,
    body:  String,
}

/// Stateful, chunk-boundary-safe OSC / APC / DCS scanner.
#[derive(Debug)]
pub struct OscScanner {
    state:         ScanState,
    osc_buf:       Vec<u8>,
    dcs_buf:       Vec<u8>,
    apc_buf:       Vec<u8>,
    kitty_pending: HashMap<String, KittyNotifAcc>,
}

impl Default for OscScanner {
    fn default() -> Self {
        Self { state:         ScanState::Ground,
               osc_buf:       Vec::new(),
               dcs_buf:       Vec::new(),
               apc_buf:       Vec::new(),
               kitty_pending: HashMap::new(), }
    }
}

impl OscScanner {
    pub fn advance(&mut self, bytes: &[u8], out: &mut Vec<OscEvent>) {
        self.advance_inner(bytes, out, None, true);
    }

    pub fn advance_with_graphics(
        &mut self,
        bytes: &[u8],
        out: &mut Vec<OscEvent>,
        graphics: &mut Vec<GraphicsEscape>,
    ) {
        self.advance_inner(bytes, out, Some(graphics), true);
    }

    fn advance_inner(
        &mut self,
        bytes: &[u8],
        out: &mut Vec<OscEvent>,
        mut graphics: Option<&mut Vec<GraphicsEscape>>,
        allow_dcs: bool,
    ) {
        let mut i = 0;
        while i < bytes.len() {
            if self.state == ScanState::Ground {
                let remaining = &bytes[i..];
                if remaining.len() >= 16 {
                    let offset = memchr3(0x1b, 0x9d, 0x90, remaining).unwrap_or(remaining.len());
                    let offset = memchr(0x9f, &remaining[..offset]).unwrap_or(offset);
                    if offset == remaining.len() {
                        return;
                    }
                    i += offset;
                }
            }
            let byte = bytes[i];
            i += 1;
            match self.state {
                ScanState::Ground => {
                    if byte == 0x1b {
                        self.state = ScanState::Escape;
                    }
                    else if byte == 0x9d {
                        self.osc_buf.clear();
                        self.state = ScanState::Osc;
                    }
                    else if allow_dcs && byte == 0x90 {
                        self.dcs_buf.clear();
                        self.state = ScanState::Dcs;
                    }
                    else if byte == 0x9f {
                        self.apc_buf.clear();
                        self.state = ScanState::Apc;
                    }
                }
                ScanState::Escape => {
                    if byte == b']' {
                        self.osc_buf.clear();
                        self.state = ScanState::Osc;
                    }
                    else if allow_dcs && byte == b'P' {
                        self.dcs_buf.clear();
                        self.state = ScanState::Dcs;
                    }
                    else if byte == b'_' {
                        self.apc_buf.clear();
                        self.state = ScanState::Apc;
                    }
                    else if byte == 0x1b {
                        self.state = ScanState::Escape;
                    }
                    else {
                        self.state = ScanState::Ground;
                    }
                }
                ScanState::Osc => {
                    if byte == 0x07 || byte == 0x9c {
                        self.dispatch_osc(out);
                        self.state = ScanState::Ground;
                    }
                    else if byte == 0x1b {
                        self.state = ScanState::OscEscape;
                    }
                    else if self.osc_buf.len() < MAX_OSC_BYTES {
                        self.osc_buf.push(byte);
                    }
                }
                ScanState::OscEscape => {
                    if byte == b'\\' {
                        self.dispatch_osc(out);
                        self.state = ScanState::Ground;
                    }
                    else if byte == b']' {
                        // Abandoned previous OSC; start a new one.
                        self.osc_buf.clear();
                        self.state = ScanState::Osc;
                    }
                    else if byte == 0x1b {
                        self.state = ScanState::Escape;
                    }
                    else {
                        self.osc_buf.clear();
                        self.state = ScanState::Ground;
                    }
                }
                ScanState::Dcs => {
                    let max_dcs = if self
                        .dcs_buf
                        .first()
                        .is_some_and(|b| b.is_ascii_digit() || *b == b';' || *b == b'q')
                    {
                        MAX_GRAPHICS_BYTES
                    }
                    else {
                        MAX_DCS_BYTES
                    };
                    if byte == 0x9c {
                        self.dispatch_dcs(i, out, graphics.as_deref_mut());
                        self.state = ScanState::Ground;
                    }
                    else if byte == 0x1b {
                        self.state = ScanState::DcsEscape;
                    }
                    else if self.dcs_buf.len() < max_dcs {
                        self.dcs_buf.push(byte);
                    }
                }
                ScanState::DcsEscape => {
                    if byte == b'\\' {
                        self.dispatch_dcs(i, out, graphics.as_deref_mut());
                        self.state = ScanState::Ground;
                    }
                    else if byte == 0x1b {
                        // Inside tmux DCS passthrough, ESC is doubled as ESC ESC.
                        if self.dcs_buf.len() + 2 <= MAX_DCS_BYTES {
                            self.dcs_buf.push(0x1b);
                            self.dcs_buf.push(0x1b);
                        }
                        self.state = ScanState::Dcs;
                    }
                    else {
                        if self.dcs_buf.len() + 2 <= MAX_DCS_BYTES {
                            self.dcs_buf.push(0x1b);
                            self.dcs_buf.push(byte);
                        }
                        self.state = ScanState::Dcs;
                    }
                }
                ScanState::Apc => {
                    if byte == 0x9c {
                        self.dispatch_apc(i, graphics.as_deref_mut());
                        self.state = ScanState::Ground;
                    }
                    else if byte == 0x1b {
                        self.state = ScanState::ApcEscape;
                    }
                    else if self.apc_buf.len() < MAX_GRAPHICS_BYTES {
                        self.apc_buf.push(byte);
                    }
                }
                ScanState::ApcEscape => {
                    if byte == b'\\' {
                        self.dispatch_apc(i, graphics.as_deref_mut());
                        self.state = ScanState::Ground;
                    }
                    else if byte == 0x1b {
                        self.state = ScanState::ApcEscape;
                    }
                    else {
                        self.apc_buf.clear();
                        self.apc_buf.shrink_to(0);
                        self.state = ScanState::Ground;
                    }
                }
            }
        }
    }

    fn dispatch_apc(&mut self, end_offset: usize, graphics: Option<&mut Vec<GraphicsEscape>>) {
        let raw = std::mem::take(&mut self.apc_buf);
        self.apc_buf.shrink_to(0);
        if let Some(out) = graphics
            && let Some(payload) = raw.strip_prefix(b"G")
        {
            out.push(GraphicsEscape::Kitty { payload: payload.to_vec(),
                                             end_offset });
        }
    }

    fn dispatch_dcs(
        &mut self,
        end_offset: usize,
        out: &mut Vec<OscEvent>,
        mut graphics: Option<&mut Vec<GraphicsEscape>>,
    ) {
        if let Some(rest) = self.dcs_buf.strip_prefix(b"tmux;") {
            // Unescape doubled ESC inside tmux passthrough.
            let mut unwrapped = Vec::with_capacity(rest.len());
            let mut i = 0;
            while i < rest.len() {
                if rest[i] == 0x1b && i + 1 < rest.len() && rest[i + 1] == 0x1b {
                    unwrapped.push(0x1b);
                    i += 2;
                }
                else {
                    unwrapped.push(rest[i]);
                    i += 1;
                }
            }
            self.dcs_buf.clear();
            self.dcs_buf.shrink_to(0);
            let before_len = graphics.as_ref().map_or(0, |g| g.len());
            let mut inner = OscScanner { state:         ScanState::Ground,
                                         osc_buf:       Vec::new(),
                                         dcs_buf:       Vec::new(),
                                         apc_buf:       Vec::new(),
                                         kitty_pending: std::mem::take(&mut self.kitty_pending), };
            inner.advance_inner(&unwrapped, out, graphics.as_deref_mut(), false);
            self.kitty_pending = inner.kitty_pending;
            if let Some(g_list) = graphics {
                for item in &mut g_list[before_len..] {
                    item.set_end_offset(end_offset);
                }
            }
            return;
        }

        let raw = std::mem::take(&mut self.dcs_buf);
        self.dcs_buf.shrink_to(0);
        if let Some(gfx) = graphics
            && is_sixel_dcs(&raw)
        {
            gfx.push(GraphicsEscape::Sixel { data: raw,
                                             end_offset });
        }
    }

    fn dispatch_osc(&mut self, out: &mut Vec<OscEvent>) {
        let mut raw = std::mem::take(&mut self.osc_buf);
        if let Ok(text) = std::str::from_utf8(&raw)
            && let Some((code, rest)) = text.split_once(';')
        {
            match code {
                "7" => {
                    if let Some(cwd) = parse_osc7_cwd(rest) {
                        out.push(OscEvent::Cwd(cwd));
                    }
                }
                "9" => {
                    if let Some(prog_str) = rest.strip_prefix("4;") {
                        if let Some(progress) = parse_osc9_4_progress(prog_str) {
                            out.push(OscEvent::Progress(progress));
                        }
                    }
                    else {
                        let body = rest.trim();
                        if !body.is_empty() {
                            out.push(OscEvent::Notification { title: None,
                                                              body:  body.to_owned(), });
                        }
                    }
                }
                "99" => {
                    if let Some(event) = self.parse_osc99_kitty(rest) {
                        out.push(event);
                    }
                }
                "777" => {
                    if let Some(event) = parse_osc777(rest) {
                        out.push(event);
                    }
                }
                "133" => {
                    if let Some(mark) = parse_osc133(rest) {
                        out.push(OscEvent::ShellMark(mark));
                    }
                }
                _ => {}
            }
        }
        raw.clear();
        if raw.capacity() > 4096 {
            raw.shrink_to(1024);
        }
        self.osc_buf = raw;
    }

    fn parse_osc99_kitty(&mut self, rest: &str) -> Option<OscEvent> {
        let (meta, payload) = rest.split_once(';')?;
        let mut id = String::new();
        let mut done = true;
        let mut part = "title";
        let mut encoded_b64 = false;

        for pair in meta.split(':') {
            if pair.is_empty() {
                continue;
            }
            let Some((k, v)) = pair.split_once('=')
            else {
                continue;
            };
            match k {
                "i" => id = v.to_owned(),
                "d" => done = v != "0",
                "p" => part = v,
                "e" => encoded_b64 = v == "1",
                _ => {}
            }
        }

        let decoded = if encoded_b64 {
            decode_base64_utf8(payload)?
        }
        else {
            payload.to_owned()
        };

        if self.kitty_pending.len() >= MAX_KITTY_PENDING && !self.kitty_pending.contains_key(&id) {
            self.kitty_pending.clear();
        }
        let acc = self.kitty_pending.entry(id.clone()).or_default();
        match part {
            "body" => acc.body.push_str(&decoded),
            "title" => acc.title.push_str(&decoded),
            _ => {}
        }

        if !done {
            return None;
        }
        let finished = self.kitty_pending.remove(&id).unwrap_or_default();
        let title = finished.title.trim().to_owned();
        let body = finished.body.trim().to_owned();
        if title.is_empty() && body.is_empty() {
            return None;
        }
        if body.is_empty() {
            Some(OscEvent::Notification { title: None,
                                          body:  title, })
        }
        else {
            Some(OscEvent::Notification { title: (!title.is_empty()).then_some(title),
                                          body })
        }
    }
}

fn parse_osc7_cwd(uri: &str) -> Option<String> {
    let stripped = uri.strip_prefix("file://")?;
    let slash_idx = stripped.find('/')?;
    let path_encoded = &stripped[slash_idx..];
    let decoded = percent_decode(path_encoded);
    if decoded.is_empty() {
        None
    }
    else {
        Some(decoded)
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
           && i + 2 < bytes.len()
           && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_osc9_4_progress(rest: &str) -> Option<TerminalProgress> {
    let mut parts = rest.split(';');
    let state = parts.next()?.trim();
    let pct = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u8>().ok())
        .map(|v| v.min(100));
    match state {
        "0" => Some(TerminalProgress::Hidden),
        "1" => Some(TerminalProgress::Normal(pct.unwrap_or(0))),
        "2" => Some(TerminalProgress::Error(pct)),
        "3" => Some(TerminalProgress::Indeterminate),
        "4" => Some(TerminalProgress::Paused(pct)),
        _ => None,
    }
}

fn parse_osc777(rest: &str) -> Option<OscEvent> {
    let after = rest.strip_prefix("notify;")?;
    let (title, body) = after.split_once(';')?;
    let title = title.trim();
    let body = body.trim();
    if title.is_empty() && body.is_empty() {
        return None;
    }
    if body.is_empty() {
        Some(OscEvent::Notification { title: None,
                                      body:  title.to_owned(), })
    }
    else {
        Some(OscEvent::Notification { title: (!title.is_empty()).then_some(title.to_owned()),
                                      body:  body.to_owned(), })
    }
}

fn parse_osc133(rest: &str) -> Option<ShellMark> {
    let mut parts = rest.split(';');
    let kind = parts.next()?.trim();
    match kind {
        "A" => Some(ShellMark::PromptStart),
        "B" => Some(ShellMark::PromptEnd),
        "C" => Some(ShellMark::CommandStart),
        "D" => {
            let code = parts
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse::<i32>().ok());
            Some(ShellMark::CommandFinished(code))
        }
        _ => None,
    }
}

fn decode_base64_utf8(input: &str) -> Option<String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for byte in input.bytes() {
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    String::from_utf8(out).ok()
}

fn is_sixel_dcs(raw: &[u8]) -> bool {
    let Some(q_pos) = raw.iter().position(|&b| b == b'q')
    else {
        return false;
    };
    q_pos <= 32
        && raw[..q_pos]
            .iter()
            .all(|b| b.is_ascii_digit() || *b == b';')
}

#[cfg(test)]
mod tests;
