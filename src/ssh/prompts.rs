use std::borrow::Cow;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use crate::settings::{HostKeyPolicy, HostProfile, HostProtocol, Settings};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct JumpTarget {
    pub(super) username: String,
    pub(super) host: String,
    pub(super) port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct JumpHop {
    pub(super) username: String,
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) identity_file: String,
    pub(super) encrypted_password: String,
}

/// The resolved jump hosts and connection policy retained for a terminal's
/// initial SSH connection and reconnects.
#[derive(Clone)]
pub(crate) struct SshRoute {
    pub(super) jumps: Arc<[JumpHop]>,
    pub(crate) keep_alive_secs: u16,
    pub(crate) connect_timeout_secs: u16,
    pub(crate) host_key_policy: HostKeyPolicy,
}

impl Default for SshRoute {
    fn default() -> Self {
        Self {
            jumps: Arc::from([]),
            keep_alive_secs: 30,
            connect_timeout_secs: 15,
            host_key_policy: HostKeyPolicy::Ask,
        }
    }
}

impl SshRoute {
    pub(crate) fn prepare(host: &HostProfile, settings: &Settings) -> (HostProfile, Self) {
        let host = settings.resolve_host_auth(host);
        let jumps: Arc<[JumpHop]> = if host.protocol == HostProtocol::Ssh {
            resolve_jump_chain_with_auth(&host, &settings.hosts, |hop| {
                let hop = settings.resolve_host_auth(hop);
                (hop.identity_file, hop.password)
            })
            .into()
        } else {
            Arc::from([])
        };
        let route = Self {
            jumps,
            keep_alive_secs: settings.keep_alive_secs,
            connect_timeout_secs: settings.connect_timeout_secs,
            host_key_policy: settings.host_key_policy,
        };
        (host, route)
    }
}

pub(super) fn resolve_jump_chain(host: &HostProfile, all_hosts: &[HostProfile]) -> Vec<JumpHop> {
    resolve_jump_chain_with_auth(host, all_hosts, |hop| {
        (hop.identity_file.clone(), hop.password.clone())
    })
}

pub(super) fn resolve_jump_chain_with_auth(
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

pub(super) fn collect_jump_hops(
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

pub(super) fn relay_command_lines(raw: &str) -> impl Iterator<Item = &str> {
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

pub(super) fn strip_ansi(bytes: &[u8]) -> Cow<'_, str> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        let text = String::from_utf8_lossy(bytes);
        return Cow::Owned(strip_ansi_text(&text));
    };
    if !text.as_bytes().contains(&0x1b) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(strip_ansi_text(text))
}

pub(super) fn strip_ansi_text(text: &str) -> String {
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

pub(super) fn trailing_line(text: &str) -> &str {
    let after_nl = text.rsplit('\n').next().unwrap_or(text);
    let after_cr = after_nl.rsplit('\r').next().unwrap_or(after_nl);
    after_cr.trim()
}

pub(super) fn is_password_prompt(text: &str) -> bool {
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

pub(super) fn is_host_key_prompt(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("are you sure you want to continue connecting")
        || lower.contains("continue connecting (yes/no")
}

pub(super) fn is_ssh_connect_failure(text: &str) -> bool {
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

pub(super) fn is_relay_auth_failure(text: &str) -> bool {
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

pub(super) fn is_shell_prompt(text: &str) -> bool {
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

pub(super) fn strip_echoed_command<'a>(text: &'a str, command: &str) -> &'a str {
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

pub(super) fn build_target_ssh_command(host: &HostProfile) -> String {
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

pub(super) fn append_tail(buf: &mut String, chunk: &str, max_bytes: usize) {
    buf.push_str(chunk);
    if buf.len() > max_bytes {
        let mut cut = buf.len() - max_bytes;
        while cut < buf.len() && !buf.is_char_boundary(cut) {
            cut += 1;
        }
        buf.drain(..cut);
    }
}

pub(super) fn parse_jump_targets(jump_host: &str, default_user: &str) -> Vec<JumpTarget> {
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
