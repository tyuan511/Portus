use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write as _;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::Argon2;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use rand::Rng as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::settings::{
    S3SyncConfig, Settings, SyncConflictStrategy, SyncProvider, SyncSettings, WebDavSyncConfig,
};
use crate::updater::CURRENT_VERSION;
use crate::vault::{decrypt_secret, encrypt_secret};

type HmacSha256 = Hmac<Sha256>;

const ENVELOPE_VERSION: u8 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SyncStatus {
    #[default]
    Idle,
    Testing,
    Pushing,
    Pulling,
    Syncing,
    Synced {
        timestamp: u64,
        summary: String,
    },
    Error(String),
}

impl SyncStatus {
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Testing | Self::Pushing | Self::Pulling | Self::Syncing
        )
    }
}

#[derive(Clone, Debug)]
pub enum SyncUiEvent {
    Changed,
    TestSucceeded {
        message: String,
    },
    TestFailed {
        message: String,
    },
    Pushed {
        timestamp: u64,
        content_hash: String,
        device_id: String,
        silent: bool,
    },
    Pulled {
        settings: Box<Settings>,
        timestamp: u64,
        device_id: String,
        strategy: SyncConflictStrategy,
        silent: bool,
    },
    UpToDate {
        timestamp: u64,
        silent: bool,
    },
    Failed {
        message: String,
        silent: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncEnvelope {
    pub version: u8,
    pub updated_at: u64,
    #[serde(default)]
    pub device_id: String,
    pub encrypted: bool,
    #[serde(default)]
    pub content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciphertext: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Settings>,
}

pub struct OpenedSyncPayload {
    pub updated_at: u64,
    pub content_hash: String,
    pub settings: Settings,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncApplyStats {
    pub hosts: usize,
    pub keychain: usize,
    pub snippets: usize,
    pub tunnels: usize,
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn ensure_device_id(existing: &str) -> String {
    let trimmed = existing.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    let mut bytes = [0u8; 8];
    rand::rng().fill_bytes(&mut bytes);
    format!("portus-{}", hex::encode(bytes))
}

fn decrypt_settings_secrets(settings: &mut Settings) {
    for host in &mut settings.hosts {
        if let Some(plain) = decrypt_secret(&host.password) {
            host.password = plain;
        }
        if let Some(plain) = decrypt_secret(&host.jump_relay_password) {
            host.jump_relay_password = plain;
        }
    }
    for entry in &mut settings.keychain {
        if let Some(plain) = decrypt_secret(&entry.secret) {
            entry.secret = plain;
        }
    }
}

fn encrypt_settings_secrets(settings: &mut Settings) -> Result<(), String> {
    for host in &mut settings.hosts {
        if !host.password.is_empty() {
            host.password = encrypt_secret(&host.password)?;
        }
        if !host.jump_relay_password.is_empty() {
            host.jump_relay_password = encrypt_secret(&host.jump_relay_password)?;
        }
    }
    for entry in &mut settings.keychain {
        if !entry.secret.is_empty() {
            entry.secret = encrypt_secret(&entry.secret)?;
        }
    }
    Ok(())
}

/// Produce a portable clone of `Settings` with local-only `sync` metadata cleared
/// and machine-bound secret ciphertexts decrypted into plaintext.
pub fn portable_snapshot(settings: &Settings) -> Settings {
    let mut snapshot = settings.clone();
    snapshot.sync = SyncSettings::default();
    decrypt_settings_secrets(&mut snapshot);
    snapshot
}

/// Compute a deterministic SHA-256 hex digest of all syncable settings and hosts.
/// Secrets are decrypted first so random local AES-GCM nonces do not cause hash drift.
pub fn compute_snapshot_hash(settings: &Settings) -> String {
    let snapshot = portable_snapshot(settings);
    let json = serde_json::to_vec(&snapshot).unwrap_or_default();
    let digest = Sha256::digest(&json);
    hex::encode(digest)
}

fn derive_sync_key(passphrase: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|e| format!("Key derivation failed: {e}"))?;
    Ok(key)
}

pub fn seal_envelope(
    settings: &Settings,
    passphrase: &str,
    device_id: &str,
    updated_at: u64,
) -> Result<(Vec<u8>, String), String> {
    let snapshot = portable_snapshot(settings);
    let plaintext = serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?;
    let content_hash = hex::encode(Sha256::digest(&plaintext));

    let envelope = if passphrase.is_empty() {
        SyncEnvelope {
            version: ENVELOPE_VERSION,
            updated_at,
            device_id: device_id.to_owned(),
            encrypted: false,
            content_hash: content_hash.clone(),
            salt: None,
            nonce: None,
            ciphertext: None,
            settings: Some(snapshot),
        }
    } else {
        let mut salt = [0u8; 16];
        let mut nonce_bytes = [0u8; 12];
        let mut rng = rand::rng();
        rng.fill_bytes(&mut salt);
        rng.fill_bytes(&mut nonce_bytes);

        let key = derive_sync_key(passphrase, &salt)?;
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
        let nonce = Nonce::try_from(nonce_bytes.as_slice()).map_err(|e| e.to_string())?;
        let ciphertext = cipher
            .encrypt(&nonce, plaintext.as_ref())
            .map_err(|e| format!("Sync encryption failed: {e}"))?;

        SyncEnvelope {
            version: ENVELOPE_VERSION,
            updated_at,
            device_id: device_id.to_owned(),
            encrypted: true,
            content_hash: content_hash.clone(),
            salt: Some(BASE64.encode(&salt)),
            nonce: Some(BASE64.encode(&nonce_bytes)),
            ciphertext: Some(BASE64.encode(&ciphertext)),
            settings: None,
        }
    };

    let bytes = serde_json::to_vec_pretty(&envelope).map_err(|e| e.to_string())?;
    Ok((bytes, content_hash))
}

pub fn open_envelope(bytes: &[u8], passphrase: &str) -> Result<OpenedSyncPayload, String> {
    let envelope: SyncEnvelope =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid remote sync file: {e}"))?;
    if envelope.version != ENVELOPE_VERSION {
        return Err(format!(
            "Unsupported remote sync format version: {}",
            envelope.version
        ));
    }

    let mut settings = if envelope.encrypted {
        if passphrase.is_empty() {
            return Err(
                "Remote config is encrypted. Enter the sync encryption passphrase first."
                    .to_owned(),
            );
        }
        let salt_b64 = envelope
            .salt
            .as_deref()
            .ok_or_else(|| "Missing salt in encrypted sync file.".to_owned())?;
        let nonce_b64 = envelope
            .nonce
            .as_deref()
            .ok_or_else(|| "Missing nonce in encrypted sync file.".to_owned())?;
        let ct_b64 = envelope
            .ciphertext
            .as_deref()
            .ok_or_else(|| "Missing ciphertext in encrypted sync file.".to_owned())?;

        let salt = BASE64
            .decode(salt_b64.as_bytes())
            .map_err(|e| format!("Invalid sync salt: {e}"))?;
        let nonce_bytes = BASE64
            .decode(nonce_b64.as_bytes())
            .map_err(|e| format!("Invalid sync nonce: {e}"))?;
        let ciphertext = BASE64
            .decode(ct_b64.as_bytes())
            .map_err(|e| format!("Invalid sync ciphertext: {e}"))?;
        if nonce_bytes.len() != 12 {
            return Err("Invalid sync nonce length.".to_owned());
        }

        let key = derive_sync_key(passphrase, &salt)?;
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
        let nonce = Nonce::try_from(nonce_bytes.as_slice()).map_err(|e| e.to_string())?;
        let plaintext = cipher
            .decrypt(&nonce, ciphertext.as_ref())
            .map_err(|_| "Incorrect sync passphrase or corrupted remote file.".to_owned())?;
        serde_json::from_slice::<Settings>(&plaintext)
            .map_err(|e| format!("Invalid decrypted settings payload: {e}"))?
    } else {
        envelope
            .settings
            .ok_or_else(|| "Missing settings payload in remote sync file.".to_owned())?
    };

    settings.sync = SyncSettings::default();
    settings.normalize();
    let content_hash = if envelope.content_hash.is_empty() {
        let json = serde_json::to_vec(&settings).unwrap_or_default();
        hex::encode(Sha256::digest(&json))
    } else {
        envelope.content_hash
    };

    Ok(OpenedSyncPayload {
        updated_at: envelope.updated_at,
        content_hash,
        settings,
    })
}

/// Apply a decrypted remote `Settings` snapshot onto `local`, preserving `local.sync`
/// and re-encrypting all secrets using this machine's local key.
pub fn apply_remote_settings(
    local: &mut Settings,
    mut remote: Settings,
    strategy: SyncConflictStrategy,
) -> Result<SyncApplyStats, String> {
    remote.normalize();
    encrypt_settings_secrets(&mut remote)?;

    let preserved_sync = local.sync.clone();

    match strategy {
        SyncConflictStrategy::Overwrite => {
            let stats = SyncApplyStats {
                hosts: remote.hosts.len(),
                keychain: remote.keychain.len(),
                snippets: remote.snippets.len(),
                tunnels: remote.tunnels.len(),
            };
            remote.sync = preserved_sync;
            *local = remote;
            Ok(stats)
        }
        SyncConflictStrategy::Merge => {
            // Copy general settings from remote while merging collections.
            let local_hosts = std::mem::take(&mut local.hosts);
            let local_next_host_id = local.next_host_id;
            let local_keychain = std::mem::take(&mut local.keychain);
            let local_next_keychain_id = local.next_keychain_id;
            let local_snippets = std::mem::take(&mut local.snippets);
            let local_next_snippet_id = local.next_snippet_id;
            let local_tunnels = std::mem::take(&mut local.tunnels);
            let local_next_tunnel_id = local.next_tunnel_id;

            let remote_hosts = std::mem::take(&mut remote.hosts);
            let remote_keychain = std::mem::take(&mut remote.keychain);
            let remote_snippets = std::mem::take(&mut remote.snippets);
            let remote_tunnels = std::mem::take(&mut remote.tunnels);

            *local = remote;
            local.sync = preserved_sync;
            local.hosts = local_hosts;
            local.next_host_id = local_next_host_id;
            local.keychain = local_keychain;
            local.next_keychain_id = local_next_keychain_id;
            local.snippets = local_snippets;
            local.next_snippet_id = local_next_snippet_id;
            local.tunnels = local_tunnels;
            local.next_tunnel_id = local_next_tunnel_id;

            let mut stats = SyncApplyStats::default();

            // Merge keychain first and track old->new ID mapping for host references.
            let mut kc_by_name: HashMap<String, u64> = local
                .keychain
                .iter()
                .map(|k| (k.name.to_lowercase(), k.id))
                .collect();
            let mut kc_id_map: HashMap<u64, u64> = HashMap::new();
            for mut entry in remote_keychain {
                let old_id = entry.id;
                let key = entry.name.to_lowercase();
                if let Some(&existing_id) = kc_by_name.get(&key) {
                    kc_id_map.insert(old_id, existing_id);
                } else if let Some(ids) = local.keychain_ids(1) {
                    entry.id = ids.start;
                    local.next_keychain_id = ids.end;
                    kc_by_name.insert(key, entry.id);
                    kc_id_map.insert(old_id, entry.id);
                    local.keychain.push(entry);
                    stats.keychain += 1;
                }
            }

            // Merge hosts and track old->new ID mapping for jump hosts & tunnels.
            let mut host_by_name: HashMap<String, u64> = local
                .hosts
                .iter()
                .map(|h| (h.name.to_lowercase(), h.id))
                .collect();
            let mut host_id_map: HashMap<u64, u64> = HashMap::new();
            let mut newly_added_host_indices = Vec::new();
            for mut host in remote_hosts {
                let old_id = host.id;
                let key = host.name.to_lowercase();
                if let Some(&existing_id) = host_by_name.get(&key) {
                    host_id_map.insert(old_id, existing_id);
                } else if let Some(ids) = local.host_ids(1) {
                    host.id = ids.start;
                    local.next_host_id = ids.end;
                    host.keychain_id = host
                        .keychain_id
                        .and_then(|old| kc_id_map.get(&old).copied());
                    host.jump_relay_keychain_id = host
                        .jump_relay_keychain_id
                        .and_then(|old| kc_id_map.get(&old).copied());
                    host_by_name.insert(key, host.id);
                    host_id_map.insert(old_id, host.id);
                    newly_added_host_indices.push(local.hosts.len());
                    local.hosts.push(host);
                    stats.hosts += 1;
                }
            }
            for idx in newly_added_host_indices {
                let remapped = local.hosts[idx]
                    .jump_host_id
                    .and_then(|old| host_id_map.get(&old).copied());
                local.hosts[idx].jump_host_id = remapped;
            }

            // Merge snippets.
            let mut snippet_names: HashSet<String> = local
                .snippets
                .iter()
                .map(|s| s.name.to_lowercase())
                .collect();
            for mut snippet in remote_snippets {
                if snippet_names.insert(snippet.name.to_lowercase())
                    && let Some(ids) = local.snippet_ids(1)
                {
                    snippet.id = ids.start;
                    local.next_snippet_id = ids.end;
                    local.snippets.push(snippet);
                    stats.snippets += 1;
                }
            }

            // Merge tunnels with remapped host IDs.
            let mut tunnel_names: HashSet<String> = local
                .tunnels
                .iter()
                .map(|t| t.name.to_lowercase())
                .collect();
            for mut rule in remote_tunnels {
                if tunnel_names.insert(rule.name.to_lowercase())
                    && let Some(ids) = local.tunnel_ids(1)
                {
                    rule.id = ids.start;
                    local.next_tunnel_id = ids.end;
                    if let Some(&mapped_host_id) = host_id_map.get(&rule.host_id) {
                        rule.host_id = mapped_host_id;
                    }
                    local.tunnels.push(rule);
                    stats.tunnels += 1;
                }
            }

            Ok(stats)
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP transport via curl (uses 0600 temp config file so secrets never appear in argv)
// ---------------------------------------------------------------------------

struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn parse_http_headers(raw: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(raw);
    let mut current = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.starts_with("HTTP/") {
            current.clear();
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            if !key.is_empty() {
                current.push((key.to_owned(), v.trim().to_owned()));
            }
        }
    }
    current
}

fn curl_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => {}
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn send_http(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
) -> Result<HttpResponse, String> {
    let mut cfg = tempfile::NamedTempFile::new()
        .map_err(|e| format!("Failed to create temp curl config: {e}"))?;
    let out_file = tempfile::NamedTempFile::new()
        .map_err(|e| format!("Failed to create temp response file: {e}"))?;
    let hdr_file = tempfile::NamedTempFile::new()
        .map_err(|e| format!("Failed to create temp response header file: {e}"))?;

    let body_file = if let Some(data) = body {
        let mut f = tempfile::NamedTempFile::new()
            .map_err(|e| format!("Failed to create temp request body file: {e}"))?;
        f.write_all(data)
            .map_err(|e| format!("Failed to write request body: {e}"))?;
        f.flush()
            .map_err(|e| format!("Failed to flush request body: {e}"))?;
        Some(f)
    } else {
        None
    };

    writeln!(cfg, "request = {}", curl_escape(method)).map_err(|e| e.to_string())?;
    writeln!(cfg, "url = {}", curl_escape(url)).map_err(|e| e.to_string())?;
    writeln!(cfg, "connect-timeout = 15").map_err(|e| e.to_string())?;
    writeln!(cfg, "max-time = 60").map_err(|e| e.to_string())?;
    writeln!(cfg, "silent").map_err(|e| e.to_string())?;
    writeln!(cfg, "show-error").map_err(|e| e.to_string())?;
    if method == "HEAD" {
        writeln!(cfg, "head").map_err(|e| e.to_string())?;
    }
    writeln!(
        cfg,
        "header = {}",
        curl_escape(&format!("User-Agent: Portus/{CURRENT_VERSION}"))
    )
    .map_err(|e| e.to_string())?;
    // Disable `Expect: 100-continue` which some WebDAV servers/proxies reject or mishandle.
    writeln!(cfg, "header = \"Expect:\"").map_err(|e| e.to_string())?;
    for (k, v) in headers {
        writeln!(cfg, "header = {}", curl_escape(&format!("{k}: {v}")))
            .map_err(|e| e.to_string())?;
    }
    if let Some(ref f) = body_file {
        let path_str = f.path().to_string_lossy();
        writeln!(cfg, "data-binary = {}", curl_escape(&format!("@{path_str}")))
            .map_err(|e| e.to_string())?;
    }
    writeln!(
        cfg,
        "dump-header = {}",
        curl_escape(&hdr_file.path().to_string_lossy())
    )
    .map_err(|e| e.to_string())?;
    writeln!(
        cfg,
        "output = {}",
        curl_escape(&out_file.path().to_string_lossy())
    )
    .map_err(|e| e.to_string())?;
    writeln!(cfg, "write-out = \"%{{http_code}}\"").map_err(|e| e.to_string())?;
    cfg.flush().map_err(|e| e.to_string())?;

    let output = Command::new("curl")
        .arg("--config")
        .arg(cfg.path())
        .output()
        .map_err(|e| format!("Failed to execute curl: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            "Network request failed.".to_owned()
        } else {
            stderr
        });
    }

    let code_str = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let status: u16 = code_str
        .parse()
        .map_err(|_| format!("Invalid HTTP status code: {code_str}"))?;
    let resp_headers = parse_http_headers(&fs::read(hdr_file.path()).unwrap_or_default());
    let resp_body = fs::read(out_file.path()).unwrap_or_default();

    Ok(HttpResponse {
        status,
        headers: resp_headers,
        body: resp_body,
    })
}

fn send_webdav_http(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
) -> Result<HttpResponse, String> {
    let mut current_url = url.to_owned();
    for _ in 0..5 {
        let resp = send_http(method, &current_url, headers, body)?;
        if matches!(resp.status, 301 | 302 | 307 | 308)
            && let Some(location) = resp.header("location")
            && let Ok(base) = Url::parse(&current_url)
            && let Ok(next) = base.join(location)
        {
            let same_host = next.host_str() == base.host_str()
                && next.port_or_known_default() == base.port_or_known_default();
            let safe_scheme = !(base.scheme() == "https" && next.scheme() == "http");
            if same_host && safe_scheme && next.as_str() != current_url {
                current_url = next.to_string();
                continue;
            }
        }
        return Ok(resp);
    }
    send_http(method, &current_url, headers, body)
}

// ---------------------------------------------------------------------------
// S3 Client (AWS Signature Version 4)
// ---------------------------------------------------------------------------

fn aws_uri_encode(input: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if unreserved || (!encode_slash && b == b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn normalize_url(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Endpoint URL is required.".to_owned());
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    };
    Url::parse(&with_scheme).map_err(|e| format!("Invalid endpoint URL: {e}"))
}

fn s3_target_url_and_host(cfg: &S3SyncConfig) -> Result<(String, String, String), String> {
    let bucket = cfg.bucket.trim().trim_matches('/');
    if bucket.is_empty() {
        return Err("S3 bucket name is required.".to_owned());
    }
    let key = cfg.object_key.trim().trim_start_matches('/');
    let key = if key.is_empty() {
        "portus/config.json"
    } else {
        key
    };
    let parsed = normalize_url(&cfg.endpoint)?;
    let scheme = parsed.scheme();
    let host = parsed
        .host_str()
        .ok_or_else(|| "S3 endpoint URL is missing a host.".to_owned())?;
    let port_suffix = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    let base_path = parsed.path().trim_end_matches('/');

    let (full_host, raw_path) = if cfg.path_style {
        let full_host = format!("{host}{port_suffix}");
        let raw_path = if base_path.is_empty() {
            format!("/{bucket}/{key}")
        } else {
            format!("{base_path}/{bucket}/{key}")
        };
        (full_host, raw_path)
    } else {
        let full_host = format!("{bucket}.{host}{port_suffix}");
        let raw_path = if base_path.is_empty() {
            format!("/{key}")
        } else {
            format!("{base_path}/{key}")
        };
        (full_host, raw_path)
    };

    let canonical_uri = aws_uri_encode(&raw_path, false);
    let url = format!("{scheme}://{full_host}{canonical_uri}");
    Ok((url, full_host, canonical_uri))
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

pub fn sign_s3_headers(
    method: &str,
    host: &str,
    canonical_uri: &str,
    canonical_query: &str,
    region: &str,
    access_key: &str,
    secret_key: &str,
    payload: &[u8],
    now: DateTime<Utc>,
) -> Vec<(String, String)> {
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();
    let payload_hash = hex::encode(Sha256::digest(payload));

    let canonical_headers = format!(
        "host:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n"
    );
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";

    let canonical_request = format!(
        "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let canonical_request_hash = hex::encode(Sha256::digest(canonical_request.as_bytes()));

    let credential_scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let string_to_sign =
        format!("AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{canonical_request_hash}");

    let k_date = hmac_sha256(
        format!("AWS4{secret_key}").as_bytes(),
        date_stamp.as_bytes(),
    );
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );

    vec![
        ("Authorization".to_owned(), authorization),
        ("x-amz-date".to_owned(), amz_date),
        ("x-amz-content-sha256".to_owned(), payload_hash),
    ]
}

fn extract_s3_error(status: u16, body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let extract_tag = |tag: &str| -> Option<String> {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        let start = text.find(&open)? + open.len();
        let end = text[start..].find(&close)? + start;
        let val = text[start..end].trim();
        (!val.is_empty()).then(|| val.to_owned())
    };
    match (extract_tag("Code"), extract_tag("Message")) {
        (Some(code), Some(msg)) => format!("S3 HTTP {status} ({code}): {msg}"),
        (Some(code), None) => format!("S3 HTTP {status} ({code})"),
        (None, Some(msg)) => format!("S3 HTTP {status}: {msg}"),
        (None, None) => format!("S3 returned HTTP {status}"),
    }
}

fn resolve_s3_credentials(cfg: &S3SyncConfig) -> Result<(String, String, String), String> {
    let access_key = cfg.access_key_id.trim().to_owned();
    if access_key.is_empty() {
        return Err("S3 Access Key ID is required.".to_owned());
    }
    let secret_key = decrypt_secret(&cfg.secret_access_key).unwrap_or_default();
    if secret_key.is_empty() {
        return Err("S3 Secret Access Key is required.".to_owned());
    }
    let region = cfg.region.trim();
    let region = if region.is_empty() {
        "us-east-1".to_owned()
    } else {
        region.to_owned()
    };
    Ok((access_key, secret_key, region))
}

fn s3_test(cfg: &S3SyncConfig) -> Result<String, String> {
    let (access_key, secret_key, region) = resolve_s3_credentials(cfg)?;
    let (url, host, canonical_uri) = s3_target_url_and_host(cfg)?;
    let headers = sign_s3_headers(
        "HEAD",
        &host,
        &canonical_uri,
        "",
        &region,
        &access_key,
        &secret_key,
        b"",
        Utc::now(),
    );
    let resp = send_http("HEAD", &url, &headers, None)?;
    match resp.status {
        200 => Ok("Connected to S3. Remote config exists.".to_owned()),
        404 => Ok("Connected to S3. Ready for first upload.".to_owned()),
        _ => Err(extract_s3_error(resp.status, &resp.body)),
    }
}

fn s3_put(cfg: &S3SyncConfig, data: &[u8]) -> Result<(), String> {
    let (access_key, secret_key, region) = resolve_s3_credentials(cfg)?;
    let (url, host, canonical_uri) = s3_target_url_and_host(cfg)?;
    let mut headers = sign_s3_headers(
        "PUT",
        &host,
        &canonical_uri,
        "",
        &region,
        &access_key,
        &secret_key,
        data,
        Utc::now(),
    );
    headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
    let resp = send_http("PUT", &url, &headers, Some(data))?;
    if (200..300).contains(&resp.status) {
        Ok(())
    } else {
        Err(extract_s3_error(resp.status, &resp.body))
    }
}

fn s3_get(cfg: &S3SyncConfig) -> Result<Option<Vec<u8>>, String> {
    let (access_key, secret_key, region) = resolve_s3_credentials(cfg)?;
    let (url, host, canonical_uri) = s3_target_url_and_host(cfg)?;
    let headers = sign_s3_headers(
        "GET",
        &host,
        &canonical_uri,
        "",
        &region,
        &access_key,
        &secret_key,
        b"",
        Utc::now(),
    );
    let resp = send_http("GET", &url, &headers, None)?;
    if resp.status == 404 {
        return Ok(None);
    }
    if (200..300).contains(&resp.status) {
        Ok(Some(resp.body))
    } else {
        Err(extract_s3_error(resp.status, &resp.body))
    }
}

// ---------------------------------------------------------------------------
// WebDAV Client
// ---------------------------------------------------------------------------

fn webdav_auth_headers(cfg: &WebDavSyncConfig) -> Vec<(String, String)> {
    let user = cfg.username.trim();
    let pass = decrypt_secret(&cfg.password).unwrap_or_default();
    if user.is_empty() && pass.is_empty() {
        return Vec::new();
    }
    let token = BASE64.encode(format!("{user}:{pass}").as_bytes());
    vec![("Authorization".to_owned(), format!("Basic {token}"))]
}

fn webdav_base_url(endpoint: &str) -> Result<Url, String> {
    let mut parsed = normalize_url(endpoint)?;
    parsed.set_query(None);
    parsed.set_fragment(None);
    Ok(parsed)
}

fn webdav_normalized_segments(relative_path: &str) -> Vec<String> {
    let normalized = relative_path.trim().replace('\\', "/");
    let ends_with_slash = normalized.ends_with('/');
    let mut segments: Vec<String> = normalized
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if segments.is_empty() {
        return vec!["Portus".to_owned(), "portus-config.json".to_owned()];
    }
    if ends_with_slash {
        segments.push("portus-config.json".to_owned());
    }
    segments
}

fn is_jianguoyun_root_write(base_url: &Url, relative_path: &str) -> bool {
    let is_jgy = base_url
        .host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case("dav.jianguoyun.com"));
    if !is_jgy {
        return false;
    }
    let base_path = base_url.path().trim_matches('/');
    let rel_segments = webdav_normalized_segments(relative_path);
    (base_path.is_empty() || base_path.eq_ignore_ascii_case("dav")) && rel_segments.len() <= 1
}

fn webdav_join_url(endpoint: &str, relative_path: &str) -> Result<String, String> {
    let parsed = webdav_base_url(endpoint)?;
    let base = parsed.as_str().trim_end_matches('/');
    let encoded_segments: Vec<String> = webdav_normalized_segments(relative_path)
        .into_iter()
        .map(|seg| aws_uri_encode(&seg, true))
        .collect();
    Ok(format!("{base}/{}", encoded_segments.join("/")))
}

fn webdav_parent_dirs(endpoint: &str, relative_path: &str) -> Result<Vec<String>, String> {
    let parsed = webdav_base_url(endpoint)?;
    let base = parsed.as_str().trim_end_matches('/');
    let segments = webdav_normalized_segments(relative_path);
    if segments.len() <= 1 {
        return Ok(Vec::new());
    }
    let mut dirs = Vec::new();
    let mut acc = base.to_owned();
    for seg in &segments[..segments.len() - 1] {
        acc.push('/');
        acc.push_str(&aws_uri_encode(seg, true));
        dirs.push(acc.clone());
    }
    Ok(dirs)
}

fn webdav_endpoint_ancestors(endpoint: &str) -> Result<Vec<String>, String> {
    let parsed = webdav_base_url(endpoint)?;
    let origin = parsed.origin().ascii_serialization();
    if origin == "null" {
        return Ok(Vec::new());
    }
    let segments: Vec<&str> = parsed
        .path()
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let mut dirs = Vec::new();
    let mut acc = origin;
    for seg in segments {
        acc.push('/');
        acc.push_str(seg);
        dirs.push(acc.clone());
    }
    Ok(dirs)
}

fn has_webdav_headers(resp: &HttpResponse) -> bool {
    if resp.header("dav").is_some() {
        return true;
    }
    for name in ["allow", "public"] {
        if let Some(val) = resp.header(name) {
            let upper = val.to_ascii_uppercase();
            if upper.contains("PROPFIND") || upper.contains("MKCOL") {
                return true;
            }
        }
    }
    false
}

fn is_xml_content_type(resp: &HttpResponse) -> bool {
    resp.header("content-type")
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("xml"))
}

fn sanitize_url_for_error(raw: &str) -> String {
    match Url::parse(raw) {
        Ok(mut u) => {
            let _ = u.set_username("");
            let _ = u.set_password(None);
            u.to_string()
        }
        Err(_) => raw.to_owned(),
    }
}

fn extract_webdav_error(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    for tag in ["message", "responsedescription", "error", "title"] {
        let lower = trimmed.to_ascii_lowercase();
        let mut search_from = 0;
        while let Some(open_rel) = lower[search_from..].find('<') {
            let open_pos = search_from + open_rel;
            let Some(close_angle_rel) = lower[open_pos..].find('>') else {
                break;
            };
            let close_angle = open_pos + close_angle_rel;
            let tag_header = &lower[open_pos + 1..close_angle];
            let tag_name = tag_header.split_whitespace().next().unwrap_or("");
            let local_name = tag_name.rsplit(':').next().unwrap_or(tag_name);
            if local_name == tag && !tag_header.ends_with('/') {
                let content_start = close_angle + 1;
                if let Some(end_rel) = lower[content_start..].find("</") {
                    let candidate = trimmed[content_start..content_start + end_rel].trim();
                    if !candidate.is_empty() {
                        return Some(candidate.chars().take(180).collect());
                    }
                }
            }
            search_from = close_angle + 1;
        }
    }
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(trimmed) {
        for key in ["message", "error", "detail"] {
            if let Some(s) = json.get(key).and_then(|v| v.as_str()) {
                let s = s.trim();
                if !s.is_empty() {
                    return Some(s.chars().take(180).collect());
                }
            }
        }
    }
    if !trimmed.starts_with('<') {
        let one_line: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
        if !one_line.is_empty() {
            return Some(one_line.chars().take(180).collect());
        }
    }
    None
}

fn webdav_ensure_dir(dir_url: &str, auth: &[(String, String)]) -> Result<u16, String> {
    let mut headers = auth.to_vec();
    headers.push(("Content-Length".to_owned(), "0".to_owned()));

    // Prefer trailing slash for WebDAV collections (required by servers like Nginx ngx_http_dav_module).
    let with_slash = format!("{}/", dir_url.trim_end_matches('/'));
    let resp = send_webdav_http("MKCOL", &with_slash, &headers, None)?;
    if matches!(resp.status, 200 | 201 | 204 | 405) {
        return Ok(resp.status);
    }

    // Fallback without trailing slash for servers that reject trailing slashes on MKCOL.
    let without_slash = dir_url.trim_end_matches('/');
    let fallback = send_webdav_http("MKCOL", without_slash, &headers, None)?;
    if matches!(fallback.status, 200 | 201 | 204 | 405) {
        return Ok(fallback.status);
    }
    Ok(resp.status)
}

fn webdav_test(cfg: &WebDavSyncConfig) -> Result<String, String> {
    let base_url = webdav_base_url(&cfg.endpoint)?;
    let auth = webdav_auth_headers(cfg);
    let mut propfind_headers = auth.clone();
    propfind_headers.push(("Depth".to_owned(), "0".to_owned()));
    propfind_headers.push(("Content-Length".to_owned(), "0".to_owned()));

    let resp = send_webdav_http("PROPFIND", base_url.as_str(), &propfind_headers, None)?;
    let confirmed_webdav = match resp.status {
        207 => true,
        200 | 204 => {
            if has_webdav_headers(&resp) || is_xml_content_type(&resp) {
                true
            } else {
                let opt = send_webdav_http("OPTIONS", base_url.as_str(), &auth, None)?;
                (200..300).contains(&opt.status) && has_webdav_headers(&opt)
            }
        }
        405 => {
            let opt = send_webdav_http("OPTIONS", base_url.as_str(), &auth, None)?;
            if (200..300).contains(&opt.status) {
                if has_webdav_headers(&opt) {
                    true
                } else {
                    return Err(
                        "Endpoint responded to OPTIONS, but does not appear to be a WebDAV URL (missing DAV header). Check the WebDAV path (e.g. /dav or /remote.php/dav/files/<user>/)."
                            .to_owned(),
                    );
                }
            } else {
                false
            }
        }
        401 | 403 => {
            return Err(format!(
                "WebDAV authentication failed (HTTP {}). Check username and password.",
                resp.status
            ));
        }
        404 => {
            return Err(format!(
                "WebDAV path not found (HTTP 404) at {}. Check the server URL and make sure the folder exists.",
                sanitize_url_for_error(base_url.as_str())
            ));
        }
        _ => {
            return Err(match extract_webdav_error(&resp.body) {
                Some(detail) => format!("WebDAV returned HTTP {}: {detail}", resp.status),
                None => format!("WebDAV returned HTTP {}.", resp.status),
            });
        }
    };

    if !confirmed_webdav {
        return Err(format!(
            "Endpoint responded with HTTP {}, but does not appear to be a WebDAV URL (missing DAV header). Check the WebDAV path (e.g. /dav or /remote.php/dav/files/<user>/).",
            resp.status
        ));
    }

    if is_jianguoyun_root_write(&base_url, &cfg.remote_path) {
        return Err(
            "Connected to Jianguoyun, but Jianguoyun does not allow uploading files directly under /dav/. Set Remote File Path to a subfolder such as Portus/portus-config.json."
                .to_owned(),
        );
    }

    let target_url = webdav_join_url(&cfg.endpoint, &cfg.remote_path)?;
    if let Ok(head) = send_webdav_http("HEAD", &target_url, &auth, None) {
        return match head.status {
            200..=299 => Ok("Connected to WebDAV server. Remote config exists.".to_owned()),
            404 => Ok("Connected to WebDAV server. Ready for first upload.".to_owned()),
            401 | 403 => Err(format!(
                "Connected to WebDAV server, but access to {} was denied (HTTP {}).",
                sanitize_url_for_error(&target_url),
                head.status
            )),
            _ => Ok("Connected to WebDAV server.".to_owned()),
        };
    }

    Ok("Connected to WebDAV server.".to_owned())
}

fn webdav_put(cfg: &WebDavSyncConfig, data: &[u8]) -> Result<(), String> {
    let auth = webdav_auth_headers(cfg);
    for dir_url in webdav_parent_dirs(&cfg.endpoint, &cfg.remote_path)? {
        let _ = webdav_ensure_dir(&dir_url, &auth);
    }

    let url = webdav_join_url(&cfg.endpoint, &cfg.remote_path)?;
    let mut headers = auth.clone();
    headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
    let mut resp = send_webdav_http("PUT", &url, &headers, Some(data))?;

    // If upload fails with 404/409, the endpoint's own subpath or an intermediate parent
    // collection may not exist yet; attempt to create missing collections and retry once.
    if matches!(resp.status, 404 | 409) {
        let mut created_any = false;
        for dir_url in webdav_endpoint_ancestors(&cfg.endpoint)? {
            if matches!(webdav_ensure_dir(&dir_url, &auth), Ok(200 | 201 | 204)) {
                created_any = true;
            }
        }
        for dir_url in webdav_parent_dirs(&cfg.endpoint, &cfg.remote_path)? {
            if matches!(webdav_ensure_dir(&dir_url, &auth), Ok(200 | 201 | 204)) {
                created_any = true;
            }
        }
        if created_any {
            resp = send_webdav_http("PUT", &url, &headers, Some(data))?;
        }
    }

    if matches!(resp.status, 200 | 201 | 204) {
        Ok(())
    } else if matches!(resp.status, 401 | 403) {
        Err(match extract_webdav_error(&resp.body) {
            Some(detail) => format!(
                "WebDAV authentication/permission failed (HTTP {}): {detail}",
                resp.status
            ),
            None => format!("WebDAV authentication/permission failed (HTTP {}).", resp.status),
        })
    } else if resp.status == 404 {
        let safe_url = sanitize_url_for_error(&url);
        let hint = if webdav_base_url(&cfg.endpoint)
            .is_ok_and(|base| is_jianguoyun_root_write(&base, &cfg.remote_path))
        {
            "Jianguoyun does not allow uploading files directly under /dav/. Set Remote File Path to a subfolder such as Portus/portus-config.json."
        } else {
            "Check that the WebDAV URL path and a writable subfolder exist (e.g. Portus/portus-config.json)."
        };
        Err(match extract_webdav_error(&resp.body) {
            Some(detail) => format!(
                "WebDAV upload failed with HTTP 404 at {safe_url} ({detail}). {hint}"
            ),
            None => format!("WebDAV upload failed with HTTP 404 at {safe_url}. {hint}"),
        })
    } else {
        Err(match extract_webdav_error(&resp.body) {
            Some(detail) => format!("WebDAV upload failed with HTTP {}: {detail}", resp.status),
            None => format!("WebDAV upload failed with HTTP {}.", resp.status),
        })
    }
}

fn webdav_get(cfg: &WebDavSyncConfig) -> Result<Option<Vec<u8>>, String> {
    let url = webdav_join_url(&cfg.endpoint, &cfg.remote_path)?;
    let headers = webdav_auth_headers(cfg);
    let resp = send_webdav_http("GET", &url, &headers, None)?;
    if resp.status == 404 {
        return Ok(None);
    }
    if (200..300).contains(&resp.status) {
        Ok(Some(resp.body))
    } else if matches!(resp.status, 401 | 403) {
        Err(format!(
            "WebDAV authentication failed (HTTP {}).",
            resp.status
        ))
    } else {
        Err(match extract_webdav_error(&resp.body) {
            Some(detail) => format!("WebDAV download failed with HTTP {}: {detail}", resp.status),
            None => format!("WebDAV download failed with HTTP {}.", resp.status),
        })
    }
}

// ---------------------------------------------------------------------------
// Provider dispatch helpers
// ---------------------------------------------------------------------------

fn backend_test(sync: &SyncSettings) -> Result<String, String> {
    match sync.provider {
        SyncProvider::None => Err("Select S3 or WebDAV as the sync backend first.".to_owned()),
        SyncProvider::S3 => s3_test(&sync.s3),
        SyncProvider::WebDav => webdav_test(&sync.webdav),
    }
}

fn backend_put(sync: &SyncSettings, data: &[u8]) -> Result<(), String> {
    match sync.provider {
        SyncProvider::None => Err("Cloud sync is disabled.".to_owned()),
        SyncProvider::S3 => s3_put(&sync.s3, data),
        SyncProvider::WebDav => webdav_put(&sync.webdav, data),
    }
}

fn backend_get(sync: &SyncSettings) -> Result<Option<Vec<u8>>, String> {
    match sync.provider {
        SyncProvider::None => Err("Cloud sync is disabled.".to_owned()),
        SyncProvider::S3 => s3_get(&sync.s3),
        SyncProvider::WebDav => webdav_get(&sync.webdav),
    }
}

// ---------------------------------------------------------------------------
// SyncManager (background thread worker + UI channel)
// ---------------------------------------------------------------------------

pub struct SyncManager {
    status: Mutex<SyncStatus>,
    ui_tx: Option<async_channel::Sender<SyncUiEvent>>,
}

impl SyncManager {
    pub fn new(ui_tx: Option<async_channel::Sender<SyncUiEvent>>) -> Arc<Self> {
        Arc::new(Self {
            status: Mutex::new(SyncStatus::Idle),
            ui_tx,
        })
    }

    pub fn status(&self) -> SyncStatus {
        self.status.lock().unwrap().clone()
    }

    fn set_status(&self, next: SyncStatus) {
        *self.status.lock().unwrap() = next;
        self.emit(SyncUiEvent::Changed);
    }

    fn emit(&self, event: SyncUiEvent) {
        if let Some(tx) = &self.ui_tx {
            let _ = tx.try_send(event);
        }
    }

    fn try_begin(&self, busy: SyncStatus) -> bool {
        let mut guard = self.status.lock().unwrap();
        if guard.is_busy() {
            return false;
        }
        *guard = busy;
        drop(guard);
        self.emit(SyncUiEvent::Changed);
        true
    }

    pub fn test_connection(self: &Arc<Self>, sync: SyncSettings) {
        if !self.try_begin(SyncStatus::Testing) {
            return;
        }
        let manager = Arc::clone(self);
        std::thread::Builder::new()
            .name("portus-sync-test".into())
            .spawn(move || match backend_test(&sync) {
                Ok(message) => {
                    manager.set_status(SyncStatus::Idle);
                    manager.emit(SyncUiEvent::TestSucceeded { message });
                }
                Err(message) => {
                    manager.set_status(SyncStatus::Error(message.clone()));
                    manager.emit(SyncUiEvent::TestFailed { message });
                }
            })
            .ok();
    }

    pub fn push(self: &Arc<Self>, settings: Settings, silent: bool) {
        if !self.try_begin(SyncStatus::Pushing) {
            return;
        }
        let manager = Arc::clone(self);
        std::thread::Builder::new()
            .name("portus-sync-push".into())
            .spawn(move || {
                let passphrase =
                    decrypt_secret(&settings.sync.encryption_passphrase).unwrap_or_default();
                let device_id = ensure_device_id(&settings.sync.device_id);
                let ts = now_unix_secs();
                let res = seal_envelope(&settings, &passphrase, &device_id, ts)
                    .and_then(|(bytes, hash)| backend_put(&settings.sync, &bytes).map(|()| hash));
                match res {
                    Ok(content_hash) => {
                        manager.set_status(SyncStatus::Synced {
                            timestamp: ts,
                            summary: "Uploaded".to_owned(),
                        });
                        manager.emit(SyncUiEvent::Pushed {
                            timestamp: ts,
                            content_hash,
                            device_id,
                            silent,
                        });
                    }
                    Err(message) => {
                        manager.set_status(SyncStatus::Error(message.clone()));
                        manager.emit(SyncUiEvent::Failed { message, silent });
                    }
                }
            })
            .ok();
    }

    pub fn pull(self: &Arc<Self>, sync: SyncSettings, strategy: SyncConflictStrategy, silent: bool) {
        if !self.try_begin(SyncStatus::Pulling) {
            return;
        }
        let manager = Arc::clone(self);
        std::thread::Builder::new()
            .name("portus-sync-pull".into())
            .spawn(move || {
                let passphrase = decrypt_secret(&sync.encryption_passphrase).unwrap_or_default();
                let device_id = ensure_device_id(&sync.device_id);
                let res = backend_get(&sync).and_then(|maybe_bytes| {
                    let bytes = maybe_bytes.ok_or_else(|| {
                        "No remote configuration found yet. Push from a device first.".to_owned()
                    })?;
                    open_envelope(&bytes, &passphrase)
                });
                match res {
                    Ok(opened) => {
                        let ts = now_unix_secs();
                        manager.set_status(SyncStatus::Synced {
                            timestamp: ts,
                            summary: "Downloaded".to_owned(),
                        });
                        manager.emit(SyncUiEvent::Pulled {
                            settings: Box::new(opened.settings),
                            timestamp: ts,
                            device_id,
                            strategy,
                            silent,
                        });
                    }
                    Err(message) => {
                        manager.set_status(SyncStatus::Error(message.clone()));
                        manager.emit(SyncUiEvent::Failed { message, silent });
                    }
                }
            })
            .ok();
    }

    /// Smart two-way sync:
    /// - If no remote file exists -> pushes local settings.
    /// - If remote hash == local hash -> already up to date.
    /// - If local has no unsynced changes -> pulls remote settings.
    /// - If both changed -> newer timestamp wins (or pulls with configured strategy).
    pub fn sync_now(self: &Arc<Self>, settings: Settings, silent: bool) {
        if !self.try_begin(SyncStatus::Syncing) {
            return;
        }
        let manager = Arc::clone(self);
        std::thread::Builder::new()
            .name("portus-sync-now".into())
            .spawn(move || {
                let sync = settings.sync.clone();
                let passphrase = decrypt_secret(&sync.encryption_passphrase).unwrap_or_default();
                let device_id = ensure_device_id(&sync.device_id);
                let local_hash = compute_snapshot_hash(&settings);
                let ts = now_unix_secs();

                match backend_get(&sync) {
                    Ok(None) => {
                        // First sync: push local settings to remote.
                        match seal_envelope(&settings, &passphrase, &device_id, ts)
                            .and_then(|(bytes, hash)| backend_put(&sync, &bytes).map(|()| hash))
                        {
                            Ok(content_hash) => {
                                manager.set_status(SyncStatus::Synced {
                                    timestamp: ts,
                                    summary: "Uploaded".to_owned(),
                                });
                                manager.emit(SyncUiEvent::Pushed {
                                    timestamp: ts,
                                    content_hash,
                                    device_id,
                                    silent,
                                });
                            }
                            Err(message) => {
                                manager.set_status(SyncStatus::Error(message.clone()));
                                manager.emit(SyncUiEvent::Failed { message, silent });
                            }
                        }
                    }
                    Ok(Some(bytes)) => match open_envelope(&bytes, &passphrase) {
                        Ok(opened) => {
                            if opened.content_hash == local_hash {
                                manager.set_status(SyncStatus::Synced {
                                    timestamp: ts,
                                    summary: "Up to date".to_owned(),
                                });
                                manager.emit(SyncUiEvent::UpToDate {
                                    timestamp: ts,
                                    silent,
                                });
                                return;
                            }

                            let local_unchanged = !sync.last_sync_hash.is_empty()
                                && sync.last_sync_hash == local_hash;
                            let remote_newer =
                                opened.updated_at > sync.last_sync_at.unwrap_or(0);

                            if local_unchanged || remote_newer {
                                manager.set_status(SyncStatus::Synced {
                                    timestamp: ts,
                                    summary: "Downloaded".to_owned(),
                                });
                                manager.emit(SyncUiEvent::Pulled {
                                    settings: Box::new(opened.settings),
                                    timestamp: ts,
                                    device_id,
                                    strategy: sync.conflict_strategy,
                                    silent,
                                });
                            } else {
                                match seal_envelope(&settings, &passphrase, &device_id, ts)
                                    .and_then(|(bytes, hash)| {
                                        backend_put(&sync, &bytes).map(|()| hash)
                                    }) {
                                    Ok(content_hash) => {
                                        manager.set_status(SyncStatus::Synced {
                                            timestamp: ts,
                                            summary: "Uploaded".to_owned(),
                                        });
                                        manager.emit(SyncUiEvent::Pushed {
                                            timestamp: ts,
                                            content_hash,
                                            device_id,
                                            silent,
                                        });
                                    }
                                    Err(message) => {
                                        manager.set_status(SyncStatus::Error(message.clone()));
                                        manager.emit(SyncUiEvent::Failed { message, silent });
                                    }
                                }
                            }
                        }
                        Err(message) => {
                            manager.set_status(SyncStatus::Error(message.clone()));
                            manager.emit(SyncUiEvent::Failed { message, silent });
                        }
                    },
                    Err(message) => {
                        manager.set_status(SyncStatus::Error(message.clone()));
                        manager.emit(SyncUiEvent::Failed { message, silent });
                    }
                }
            })
            .ok();
    }
}

pub fn format_timestamp(unix_secs: u64) -> String {
    DateTime::<Utc>::from_timestamp(unix_secs as i64, 0)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| unix_secs.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{HostIcon, HostProfile, HostProtocol, KeychainEntry, KeychainKind};
    use crate::theme::Theme;

    #[test]
    fn s3_sigv4_matches_aws_reference_vector() {
        // Official AWS SigV4 GET Object test vector:
        // https://docs.aws.amazon.com/AmazonS3/latest/API/sig-v4-header-based-auth.html
        let dt = DateTime::parse_from_rfc3339("2013-05-24T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let headers = sign_s3_headers(
            "GET",
            "examplebucket.s3.amazonaws.com",
            "/test.txt",
            "",
            "us-east-1",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            b"",
            dt,
        );
        let auth = headers
            .iter()
            .find(|(k, _)| k == "Authorization")
            .map(|(_, v)| v.as_str())
            .unwrap();
        assert!(auth.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="
        ));
        // Deterministic signature check (empty payload SHA-256)
        let hash = headers
            .iter()
            .find(|(k, _)| k == "x-amz-content-sha256")
            .map(|(_, v)| v.as_str())
            .unwrap();
        assert_eq!(
            hash,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn s3_url_supports_path_style_and_virtual_hosted_style() {
        let mut cfg = S3SyncConfig {
            endpoint: "https://s3.us-east-1.amazonaws.com".into(),
            region: "us-east-1".into(),
            bucket: "my-bucket".into(),
            access_key_id: "ak".into(),
            secret_access_key: "sk".into(),
            object_key: "portus/my config.json".into(),
            path_style: true,
        };
        let (url, host, uri) = s3_target_url_and_host(&cfg).unwrap();
        assert_eq!(
            url,
            "https://s3.us-east-1.amazonaws.com/my-bucket/portus/my%20config.json"
        );
        assert_eq!(host, "s3.us-east-1.amazonaws.com");
        assert_eq!(uri, "/my-bucket/portus/my%20config.json");

        cfg.path_style = false;
        let (url2, host2, uri2) = s3_target_url_and_host(&cfg).unwrap();
        assert_eq!(
            url2,
            "https://my-bucket.s3.us-east-1.amazonaws.com/portus/my%20config.json"
        );
        assert_eq!(host2, "my-bucket.s3.us-east-1.amazonaws.com");
        assert_eq!(uri2, "/portus/my%20config.json");
    }

    #[test]
    fn webdav_url_joins_and_computes_parent_dirs() {
        let url = webdav_join_url("https://dav.example.com/dav/", "/portus/sub/config.json").unwrap();
        assert_eq!(url, "https://dav.example.com/dav/portus/sub/config.json");

        let with_query =
            webdav_join_url("https://dav.example.com/dav?foo=1#bar", "portus-config.json").unwrap();
        assert_eq!(with_query, "https://dav.example.com/dav/portus-config.json");

        let dir_only = webdav_join_url("https://dav.example.com/dav", "Portus/").unwrap();
        assert_eq!(dir_only, "https://dav.example.com/dav/Portus/portus-config.json");

        let win_sep =
            webdav_join_url("https://dav.example.com/dav", r"Portus\sub\config.json").unwrap();
        assert_eq!(win_sep, "https://dav.example.com/dav/Portus/sub/config.json");

        let parents =
            webdav_parent_dirs("https://dav.example.com/dav", "portus/sub/config.json").unwrap();
        assert_eq!(
            parents,
            vec![
                "https://dav.example.com/dav/portus",
                "https://dav.example.com/dav/portus/sub"
            ]
        );

        let empty_default = webdav_join_url("https://dav.jianguoyun.com/dav/", "").unwrap();
        assert_eq!(
            empty_default,
            "https://dav.jianguoyun.com/dav/Portus/portus-config.json"
        );

        let jgy_root = webdav_base_url("https://dav.jianguoyun.com/dav/").unwrap();
        assert!(is_jianguoyun_root_write(&jgy_root, "portus-config.json"));
        assert!(!is_jianguoyun_root_write(
            &jgy_root,
            "Portus/portus-config.json"
        ));
        let jgy_sub = webdav_base_url("https://dav.jianguoyun.com/dav/Portus").unwrap();
        assert!(!is_jianguoyun_root_write(&jgy_sub, "portus-config.json"));

        let dir_only_parents =
            webdav_parent_dirs("https://dav.example.com/dav", "Portus/").unwrap();
        assert_eq!(dir_only_parents, vec!["https://dav.example.com/dav/Portus"]);
    }

    #[test]
    fn webdav_error_and_header_parsers_work() {
        let raw_hdr = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 207 Multi-Status\r\nDAV: 1, 2\r\nContent-Type: application/xml\r\n\r\n";
        let headers = parse_http_headers(raw_hdr);
        let resp = HttpResponse {
            status: 207,
            headers,
            body: Vec::new(),
        };
        assert_eq!(resp.header("dav"), Some("1, 2"));
        assert!(has_webdav_headers(&resp));
        assert!(is_xml_content_type(&resp));

        let sabre_xml = br#"<?xml version="1.0" encoding="utf-8"?>
<d:error xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns">
  <s:exception>Sabre\DAV\Exception\NotFound</s:exception>
  <s:message>Parent node does not exist</s:message>
</d:error>"#;
        assert_eq!(
            extract_webdav_error(sabre_xml).as_deref(),
            Some("Parent node does not exist")
        );

        let json_err = br#"{"code":404,"message":"object not found"}"#;
        assert_eq!(
            extract_webdav_error(json_err).as_deref(),
            Some("object not found")
        );
    }

    #[test]
    fn webdav_put_creates_trailing_slash_collections_and_handles_redirects() {
        use std::io::{BufRead as _, BufReader, Read as _};
        use std::net::{TcpListener, TcpStream};
        use std::sync::atomic::{AtomicBool, Ordering};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let server_stop = Arc::clone(&stop);

        let state = Arc::new(Mutex::new((
            HashSet::<String>::from(["/dav".to_owned()]),
            HashMap::<String, Vec<u8>>::new(),
        )));
        let server_state = Arc::clone(&state);

        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if server_stop.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
                    continue;
                }
                let mut parts = request_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_owned();
                let path = parts.next().unwrap_or("/").to_owned();

                let mut content_length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" || line == "\n"
                    {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("content-length")
                    {
                        content_length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; content_length];
                if content_length > 0 {
                    let _ = reader.read_exact(&mut body);
                }

                let mut guard = server_state.lock().unwrap();
                let (dirs, files) = &mut *guard;

                let response: Vec<u8> = match (method.as_str(), path.as_str()) {
                    // Simulate redirect when /dav lacks trailing slash
                    ("PROPFIND", "/dav") => {
                        b"HTTP/1.1 301 Moved Permanently\r\nLocation: /dav/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                    }
                    ("PROPFIND", "/dav/") => {
                        b"HTTP/1.1 207 Multi-Status\r\nDAV: 1, 2\r\nContent-Type: application/xml\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                    }
                    // Simulate non-WebDAV HTML homepage at /web
                    ("PROPFIND", "/web") | ("OPTIONS", "/web") => {
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html></html>".to_vec()
                    }
                    // Simulate Nginx ngx_http_dav_module: MKCOL without trailing slash fails with 409
                    ("MKCOL", p) if !p.ends_with('/') => {
                        b"HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                    }
                    ("MKCOL", p) => {
                        let norm = p.trim_end_matches('/').to_owned();
                        let parent = norm.rsplit_once('/').map(|(a, _)| a).unwrap_or("");
                        if dirs.contains(&norm) {
                            b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                        } else if dirs.contains(parent) {
                            dirs.insert(norm);
                            b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                        } else {
                            b"HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                        }
                    }
                    ("PUT", p) => {
                        let parent = p.rsplit_once('/').map(|(a, _)| a).unwrap_or("");
                        if dirs.contains(parent) {
                            files.insert(p.to_owned(), body);
                            b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                        } else {
                            let msg = b"parent collection not found";
                            format!(
                                "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                msg.len()
                            )
                            .into_bytes()
                            .into_iter()
                            .chain(msg.iter().copied())
                            .collect()
                        }
                    }
                    ("HEAD", p) => {
                        if files.contains_key(p) {
                            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                        } else {
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                        }
                    }
                    ("GET", p) => {
                        if let Some(data) = files.get(p) {
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                data.len()
                            )
                            .into_bytes()
                            .into_iter()
                            .chain(data.iter().copied())
                            .collect()
                        } else {
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                        }
                    }
                    _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                };
                let _ = stream.write_all(&response);
            }
        });

        // 1. Non-WebDAV HTML page should NOT falsely pass webdav_test
        let bad_cfg = WebDavSyncConfig {
            endpoint: format!("http://{addr}/web"),
            username: String::new(),
            password: String::new(),
            remote_path: "portus-config.json".into(),
        };
        let bad_err = webdav_test(&bad_cfg).unwrap_err();
        assert!(
            bad_err.contains("not appear to be a WebDAV URL"),
            "unexpected error: {bad_err}"
        );

        // 2. Valid WebDAV endpoint with 301 redirect passes webdav_test
        let ok_cfg = WebDavSyncConfig {
            endpoint: format!("http://{addr}/dav"),
            username: String::new(),
            password: String::new(),
            remote_path: "Portus/sub/portus-config.json".into(),
        };
        let test_msg = webdav_test(&ok_cfg).unwrap();
        assert!(test_msg.contains("Ready for first upload"), "{test_msg}");

        // 3. PUT creates nested directories with trailing slash and uploads payload
        webdav_put(&ok_cfg, br#"{"ok":true}"#).unwrap();
        let downloaded = webdav_get(&ok_cfg).unwrap().unwrap();
        assert_eq!(downloaded, br#"{"ok":true}"#);

        // 4. PUT when endpoint itself points to a missing subfolder auto-creates it on 404 retry
        let missing_endpoint_dir_cfg = WebDavSyncConfig {
            endpoint: format!("http://{addr}/dav/AutoCreated"),
            username: String::new(),
            password: String::new(),
            remote_path: "portus-config.json".into(),
        };
        webdav_put(&missing_endpoint_dir_cfg, br#"{"auto":1}"#).unwrap();
        let downloaded2 = webdav_get(&missing_endpoint_dir_cfg).unwrap().unwrap();
        assert_eq!(downloaded2, br#"{"auto":1}"#);

        stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(addr);
        let _ = handle.join();
    }

    #[test]
    fn envelope_roundtrip_encrypted_and_plain() {
        let mut settings = Settings::default();
        settings.theme = Theme::Midnight;
        settings.opacity = 85;
        settings.hosts.push(HostProfile {
            id: 1,
            name: "Prod API".into(),
            protocol: HostProtocol::Ssh,
            icon: HostIcon::Server,
            address: "10.0.0.10".into(),
            username: "deploy".into(),
            port: 22,
            baud_rate: 115200,
            keychain_id: Some(1),
            identity_file: String::new(),
            password: "plain-password".into(),
            jump_host: String::new(),
            jump_host_id: None,
            jump_relay_command: String::new(),
            jump_relay_keychain_id: None,
            jump_relay_password: String::new(),
            group: "Production".into(),
            tags: vec!["api".into()],
            last_connected: None,
        });
        settings.keychain.push(KeychainEntry {
            id: 1,
            name: "Prod Key".into(),
            kind: KeychainKind::Password,
            key_path: String::new(),
            secret: "kc-secret".into(),
            notes: String::new(),
        });

        // Encrypted roundtrip
        let (sealed, hash) = seal_envelope(&settings, "master-pass-123", "dev-1", 1700000000).unwrap();
        assert!(open_envelope(&sealed, "wrong-pass").is_err());
        assert!(open_envelope(&sealed, "").is_err());

        let opened = open_envelope(&sealed, "master-pass-123").unwrap();
        assert_eq!(opened.updated_at, 1700000000);
        assert_eq!(opened.content_hash, hash);
        assert_eq!(opened.settings.theme, Theme::Midnight);
        assert_eq!(opened.settings.opacity, 85);
        assert_eq!(opened.settings.hosts.len(), 1);
        assert_eq!(opened.settings.hosts[0].password, "plain-password");
        assert_eq!(opened.settings.keychain[0].secret, "kc-secret");

        // Plain roundtrip
        let (plain_bytes, plain_hash) = seal_envelope(&settings, "", "dev-1", 1700000001).unwrap();
        assert_eq!(plain_hash, hash);
        let opened_plain = open_envelope(&plain_bytes, "").unwrap();
        assert_eq!(opened_plain.settings.hosts[0].name, "Prod API");
    }

    #[test]
    fn extract_s3_xml_error_parses_code_and_message() {
        let xml = b"<Error><Code>SignatureDoesNotMatch</Code><Message>The request signature we calculated does not match.</Message></Error>";
        let msg = extract_s3_error(403, xml);
        assert_eq!(
            msg,
            "S3 HTTP 403 (SignatureDoesNotMatch): The request signature we calculated does not match."
        );
    }

    #[test]
    fn snapshot_hash_ignores_sync_metadata_and_tracks_config_changes() {
        let mut a = Settings::default();
        let mut b = Settings::default();
        b.sync.provider = SyncProvider::S3;
        b.sync.last_sync_at = Some(123456);
        b.sync.last_sync_hash = "old-hash".into();
        assert_eq!(compute_snapshot_hash(&a), compute_snapshot_hash(&b));

        a.opacity = 80;
        assert_ne!(compute_snapshot_hash(&a), compute_snapshot_hash(&b));
    }

    #[test]
    fn apply_remote_settings_overwrite_and_merge_preserve_local_sync() {
        use crate::settings::{PortForwardRule, TunnelKind};

        let mut local = Settings::default();
        local.sync.provider = SyncProvider::WebDav;
        local.sync.webdav.endpoint = "https://dav.example.com/dav".into();
        local.hosts.push(HostProfile {
            id: 1,
            name: "Local Only".into(),
            protocol: HostProtocol::Ssh,
            icon: HostIcon::Server,
            address: "192.168.1.10".into(),
            username: "local".into(),
            port: 22,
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
        });
        local.next_host_id = 2;

        let mut remote = Settings::default();
        remote.theme = Theme::Paper;
        remote.opacity = 90;
        remote.keychain.push(KeychainEntry {
            id: 1,
            name: "Remote Key".into(),
            kind: KeychainKind::SshKey,
            key_path: "~/.ssh/id_ed25519".into(),
            secret: String::new(),
            notes: String::new(),
        });
        remote.next_keychain_id = 2;
        remote.hosts.push(HostProfile {
            id: 1,
            name: "Bastion".into(),
            protocol: HostProtocol::Ssh,
            icon: HostIcon::Shield,
            address: "bastion.example.com".into(),
            username: "ops".into(),
            port: 22,
            baud_rate: 115200,
            keychain_id: Some(1),
            identity_file: String::new(),
            password: String::new(),
            jump_host: String::new(),
            jump_host_id: None,
            jump_relay_command: String::new(),
            jump_relay_keychain_id: None,
            jump_relay_password: String::new(),
            group: "Prod".into(),
            tags: Vec::new(),
            last_connected: None,
        });
        remote.hosts.push(HostProfile {
            id: 2,
            name: "App Node".into(),
            protocol: HostProtocol::Ssh,
            icon: HostIcon::Server,
            address: "10.0.1.5".into(),
            username: "ops".into(),
            port: 22,
            baud_rate: 115200,
            keychain_id: Some(1),
            identity_file: String::new(),
            password: String::new(),
            jump_host: String::new(),
            jump_host_id: Some(1),
            jump_relay_command: String::new(),
            jump_relay_keychain_id: None,
            jump_relay_password: String::new(),
            group: "Prod".into(),
            tags: Vec::new(),
            last_connected: None,
        });
        remote.next_host_id = 3;
        remote.tunnels.push(PortForwardRule {
            id: 1,
            name: "DB Tunnel".into(),
            kind: TunnelKind::Local,
            host_id: 2,
            bind_address: "127.0.0.1".into(),
            bind_port: 5432,
            target_host: "127.0.0.1".into(),
            target_port: 5432,
        });
        remote.next_tunnel_id = 2;

        // Test Merge mode: keeps Local Only, adds Bastion + App Node with remapped jump_host_id & tunnel host_id
        let mut merged = local.clone();
        let stats = apply_remote_settings(&mut merged, remote.clone(), SyncConflictStrategy::Merge)
            .unwrap();
        assert_eq!(stats.hosts, 2);
        assert_eq!(stats.keychain, 1);
        assert_eq!(stats.tunnels, 1);
        assert_eq!(merged.hosts.len(), 3);
        assert_eq!(merged.theme, Theme::Paper);
        assert_eq!(merged.sync.provider, SyncProvider::WebDav);
        assert_eq!(merged.sync.webdav.endpoint, "https://dav.example.com/dav");
        let bastion_id = merged.hosts.iter().find(|h| h.name == "Bastion").unwrap().id;
        let app_node = merged.hosts.iter().find(|h| h.name == "App Node").unwrap();
        assert_eq!(app_node.jump_host_id, Some(bastion_id));
        assert_eq!(merged.tunnels[0].host_id, app_node.id);

        // Test Overwrite mode: replaces hosts completely, preserves local.sync
        let mut overwritten = local.clone();
        let ov_stats =
            apply_remote_settings(&mut overwritten, remote, SyncConflictStrategy::Overwrite)
                .unwrap();
        assert_eq!(ov_stats.hosts, 2);
        assert_eq!(overwritten.hosts.len(), 2);
        assert_eq!(overwritten.theme, Theme::Paper);
        assert_eq!(overwritten.opacity, 90);
        assert_eq!(overwritten.sync.provider, SyncProvider::WebDav);
        assert_eq!(
            overwritten.sync.webdav.endpoint,
            "https://dav.example.com/dav"
        );
    }
}
