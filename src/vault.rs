use std::collections::HashSet;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::Argon2;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::settings::{
    HostProfile, KeychainEntry, LOCAL_KEY_FILE, PortForwardRule, Settings, Snippet, config_dir,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VaultPayload {
    pub hosts: Vec<HostProfile>,
    #[serde(default)]
    pub keychain: Vec<KeychainEntry>,
    pub snippets: Vec<Snippet>,
    pub tunnels: Vec<PortForwardRule>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct EncryptedVaultFile {
    version: u8,
    salt: String,
    nonce: String,
    ciphertext: String,
}

/// Derives a 32-byte key with `Argon2::default()` using an `mmap`-backed
/// scratch buffer on macOS/Linux so the 19 MiB working memory is immediately
/// returned to the OS via `munmap` instead of being retained indefinitely by
/// `libmalloc` / `xzm` as dirty `Malloc Large (empty)` pages.
pub(crate) fn derive_argon2_key(passphrase: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let argon2 = Argon2::default();
    let mut key = [0u8; 32];

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use argon2::Block;
        use std::ffi::c_void;

        const PROT_READ: i32 = 0x01;
        const PROT_WRITE: i32 = 0x02;
        const MAP_PRIVATE: i32 = 0x0002;
        #[cfg(target_os = "macos")]
        const MAP_ANON: i32 = 0x1000;
        #[cfg(target_os = "linux")]
        const MAP_ANON: i32 = 0x0020;

        unsafe extern "C" {
            fn mmap(
                addr: *mut c_void,
                len: usize,
                prot: i32,
                flags: i32,
                fd: i32,
                offset: i64,
            ) -> *mut c_void;
            fn munmap(addr: *mut c_void, len: usize) -> i32;
        }

        struct MmapBlocks {
            ptr: *mut c_void,
            byte_len: usize,
            blocks_len: usize,
        }

        impl Drop for MmapBlocks {
            fn drop(&mut self) {
                unsafe {
                    let _ = munmap(self.ptr, self.byte_len);
                }
            }
        }

        let blocks_len = argon2.params().block_count();
        let byte_len = blocks_len
            .checked_mul(std::mem::size_of::<Block>())
            .ok_or_else(|| "Argon2 memory size overflow".to_string())?;
        let ptr = unsafe {
            mmap(
                std::ptr::null_mut(),
                byte_len,
                PROT_READ | PROT_WRITE,
                MAP_PRIVATE | MAP_ANON,
                -1,
                0,
            )
        };
        let map_failed = usize::MAX as *mut c_void;
        if !ptr.is_null() && ptr != map_failed {
            let guard = MmapBlocks {
                ptr,
                byte_len,
                blocks_len,
            };
            // `mmap(MAP_ANON)` returns page-aligned zeroed memory, and
            // `argon2::Block` is a `[u64; 128]` wrapper where all-zeros is valid.
            let slice = unsafe {
                std::slice::from_raw_parts_mut(guard.ptr.cast::<Block>(), guard.blocks_len)
            };
            argon2
                .hash_password_into_with_memory(passphrase.as_bytes(), salt, &mut key, slice)
                .map_err(|e| format!("Key derivation failed: {e}"))?;
            drop(guard);
            return Ok(key);
        }
    }

    argon2
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|e| format!("Key derivation failed: {e}"))?;
    Ok(key)
}

fn derive_key(passphrase: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    derive_argon2_key(passphrase, salt)
}

pub fn export_vault(settings: &Settings, passphrase: &str) -> Result<Vec<u8>, String> {
    if passphrase.is_empty() {
        return Err("Enter a master passphrase to encrypt the vault.".into());
    }
    let payload = VaultPayload {
        hosts: settings.hosts.clone(),
        keychain: settings.keychain.clone(),
        snippets: settings.snippets.clone(),
        tunnels: settings.tunnels.clone(),
    };
    let plaintext = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;

    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; 12];
    let mut rng = rand::rng();
    rng.fill_bytes(&mut salt);
    rng.fill_bytes(&mut nonce_bytes);

    let key = derive_key(passphrase, &salt)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let nonce = Nonce::try_from(nonce_bytes.as_slice()).map_err(|e| e.to_string())?;
    let ciphertext = cipher
        .encrypt(&nonce, plaintext.as_ref())
        .map_err(|e| format!("Encryption failed: {e}"))?;

    let envelope = EncryptedVaultFile {
        version: 1,
        salt: BASE64.encode(&salt),
        nonce: BASE64.encode(&nonce_bytes),
        ciphertext: BASE64.encode(&ciphertext),
    };
    serde_json::to_vec_pretty(&envelope).map_err(|e| e.to_string())
}

pub fn import_vault(bytes: &[u8], passphrase: &str) -> Result<VaultPayload, String> {
    if passphrase.is_empty() {
        return Err("Enter the vault master passphrase.".into());
    }
    let envelope: EncryptedVaultFile =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid vault file: {e}"))?;
    if envelope.version != 1 {
        return Err(format!("Unsupported vault version: {}", envelope.version));
    }
    let salt = BASE64
        .decode(envelope.salt.as_bytes())
        .map_err(|e| format!("Invalid vault salt: {e}"))?;
    let nonce_bytes = BASE64
        .decode(envelope.nonce.as_bytes())
        .map_err(|e| format!("Invalid vault nonce: {e}"))?;
    let ciphertext = BASE64
        .decode(envelope.ciphertext.as_bytes())
        .map_err(|e| format!("Invalid vault ciphertext: {e}"))?;

    if nonce_bytes.len() != 12 {
        return Err("Invalid vault nonce length.".into());
    }
    let key = derive_key(passphrase, &salt)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let nonce = Nonce::try_from(nonce_bytes.as_slice()).map_err(|e| e.to_string())?;
    let plaintext = cipher
        .decrypt(&nonce, ciphertext.as_ref())
        .map_err(|_| "Incorrect passphrase or corrupted vault file.".to_string())?;
    serde_json::from_slice(&plaintext).map_err(|e| format!("Invalid vault payload: {e}"))
}

pub fn merge_vault_into(settings: &mut Settings, payload: VaultPayload) -> (usize, usize, usize) {
    let mut host_names: HashSet<String> = settings
        .hosts
        .iter()
        .map(|h| h.name.to_lowercase())
        .collect();
    let mut added_hosts = 0;
    for mut host in payload.hosts {
        if host_names.insert(host.name.to_lowercase())
            && let Some(ids) = settings.host_ids(1)
        {
            host.id = ids.start;
            settings.next_host_id = ids.end;
            settings.hosts.push(host);
            added_hosts += 1;
        }
    }

    let mut snippet_names: HashSet<String> = settings
        .snippets
        .iter()
        .map(|s| s.name.to_lowercase())
        .collect();
    let mut added_snippets = 0;
    for mut snippet in payload.snippets {
        if snippet_names.insert(snippet.name.to_lowercase())
            && let Some(ids) = settings.snippet_ids(1)
        {
            snippet.id = ids.start;
            settings.next_snippet_id = ids.end;
            settings.snippets.push(snippet);
            added_snippets += 1;
        }
    }

    let mut tunnel_names: HashSet<String> = settings
        .tunnels
        .iter()
        .map(|t| t.name.to_lowercase())
        .collect();
    let mut added_tunnels = 0;
    for mut rule in payload.tunnels {
        if tunnel_names.insert(rule.name.to_lowercase())
            && let Some(ids) = settings.tunnel_ids(1)
        {
            rule.id = ids.start;
            settings.next_tunnel_id = ids.end;
            settings.tunnels.push(rule);
            added_tunnels += 1;
        }
    }

    let mut kc_names: HashSet<String> = settings
        .keychain
        .iter()
        .map(|k| k.name.to_lowercase())
        .collect();
    for mut entry in payload.keychain {
        if kc_names.insert(entry.name.to_lowercase())
            && let Some(ids) = settings.keychain_ids(1)
        {
            entry.id = ids.start;
            settings.next_keychain_id = ids.end;
            settings.keychain.push(entry);
        }
    }

    (added_hosts, added_snippets, added_tunnels)
}

const SECRET_PREFIX: &str = "enc:v1:";

static CACHED_LOCAL_KEY: OnceLock<Mutex<Option<[u8; 32]>>> = OnceLock::new();

fn local_key_cache() -> &'static Mutex<Option<[u8; 32]>> {
    CACHED_LOCAL_KEY.get_or_init(|| Mutex::new(None))
}

fn read_local_key(path: &Path) -> io::Result<[u8; 32]> {
    fs::read(path)?
        .try_into()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid local key length"))
}

fn cached_read_local_key() -> io::Result<[u8; 32]> {
    if let Ok(guard) = local_key_cache().lock()
        && let Some(key) = *guard
    {
        return Ok(key);
    }
    let key = read_local_key(&config_dir()?.join(LOCAL_KEY_FILE))?;
    if let Ok(mut guard) = local_key_cache().lock() {
        *guard = Some(key);
    }
    Ok(key)
}

fn load_or_create_local_key() -> io::Result<[u8; 32]> {
    if let Ok(guard) = local_key_cache().lock()
        && let Some(key) = *guard
    {
        return Ok(key);
    }
    let directory = config_dir()?;
    let path = directory.join(LOCAL_KEY_FILE);
    match read_local_key(&path) {
        Ok(key) => {
            if let Ok(mut guard) = local_key_cache().lock() {
                *guard = Some(key);
            }
            return Ok(key);
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    fs::create_dir_all(&directory)?;
    let mut key = [0u8; 32];
    rand::rng().fill_bytes(&mut key);
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(&key)?;
    file.as_file().sync_all()?;
    let resolved = match file.persist_noclobber(&path) {
        Ok(_) => key,
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => read_local_key(&path)?,
        Err(error) => return Err(error.error),
    };
    if let Ok(mut guard) = local_key_cache().lock() {
        *guard = Some(resolved);
    }
    Ok(resolved)
}

pub fn encrypt_secret_with_key(plaintext: &str, key: &[u8; 32]) -> Result<String, String> {
    if plaintext.is_empty() {
        return Ok(String::new());
    }
    let mut nonce_bytes = [0u8; 12];
    rand::rng().fill_bytes(&mut nonce_bytes);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let nonce = Nonce::try_from(nonce_bytes.as_slice()).map_err(|e| e.to_string())?;
    let ciphertext = cipher
        .encrypt(&nonce, plaintext.as_bytes())
        .map_err(|e| format!("Secret encryption failed: {e}"))?;
    let mut combined = Vec::with_capacity(12 + ciphertext.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ciphertext);
    Ok(format!("{SECRET_PREFIX}{}", BASE64.encode(&combined)))
}

pub fn decrypt_secret_with_key(stored: &str, key: &[u8; 32]) -> Option<String> {
    if stored.is_empty() {
        return None;
    }
    let Some(encoded) = stored.strip_prefix(SECRET_PREFIX) else {
        return Some(stored.to_owned());
    };
    let raw = BASE64.decode(encoded.as_bytes()).ok()?;
    if raw.len() <= 12 {
        return None;
    }
    let (nonce_bytes, ciphertext) = raw.split_at(12);
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let nonce = Nonce::try_from(nonce_bytes).ok()?;
    let plaintext = cipher.decrypt(&nonce, ciphertext).ok()?;
    String::from_utf8(plaintext).ok()
}

pub fn encrypt_secret(plaintext: &str) -> Result<String, String> {
    if plaintext.is_empty() {
        return Ok(String::new());
    }
    let key =
        load_or_create_local_key().map_err(|error| format!("Could not load local key: {error}"))?;
    encrypt_secret_with_key(plaintext, &key)
}

pub fn decrypt_secret(stored: &str) -> Option<String> {
    if stored.is_empty() {
        return None;
    }
    if !stored.starts_with(SECRET_PREFIX) {
        return Some(stored.to_owned());
    }
    let key = cached_read_local_key().ok()?;
    decrypt_secret_with_key(stored, &key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{HostIcon, HostProtocol};

    #[test]
    fn encrypts_and_decrypts_host_secret_roundtrip() {
        let key = [0x42u8; 32];
        let encrypted = encrypt_secret_with_key("s3cr3t-pw!", &key).unwrap();
        assert!(encrypted.starts_with(SECRET_PREFIX));
        assert_ne!(encrypted, "s3cr3t-pw!");
        assert_eq!(
            decrypt_secret_with_key(&encrypted, &key).as_deref(),
            Some("s3cr3t-pw!")
        );
        assert_eq!(decrypt_secret_with_key(&encrypted, &[0x99u8; 32]), None);
        assert_eq!(encrypt_secret_with_key("", &key).unwrap(), "");
        assert_eq!(decrypt_secret_with_key("", &key), None);
    }

    #[test]
    fn encrypts_and_decrypts_vault_roundtrip() {
        let mut settings = Settings::default();
        settings.hosts.push(HostProfile {
            id: 1,
            name: "Edge".into(),
            protocol: HostProtocol::Ssh,
            icon: HostIcon::Server,
            address: "edge.example.com".into(),
            username: "ops".into(),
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
            group: "Prod".into(),
            tags: vec!["edge".into()],
            last_connected: None,
            ..Default::default()
        });

        let sealed = export_vault(&settings, "correct-horse-battery").unwrap();
        assert!(import_vault(&sealed, "wrong-pass").is_err());

        let opened = import_vault(&sealed, "correct-horse-battery").unwrap();
        assert_eq!(opened.hosts.len(), 1);
        assert_eq!(opened.hosts[0].name, "Edge");

        let mut target = Settings::default();
        let (h, s, t) = merge_vault_into(&mut target, opened);
        assert_eq!((h, s, t), (1, 0, 0));
        assert_eq!(target.hosts[0].name, "Edge");
    }

    #[test]
    fn derive_argon2_key_matches_default_argon2() {
        let salt = b"0123456789abcdef";
        let mut expected = [0u8; 32];
        Argon2::default()
            .hash_password_into(b"portus-passphrase", salt, &mut expected)
            .unwrap();
        let actual = derive_argon2_key("portus-passphrase", salt).unwrap();
        assert_eq!(actual, expected);
    }
}
