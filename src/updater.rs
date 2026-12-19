use std::cmp::Ordering;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering as AtomicOrdering},
};
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const DEFAULT_GITHUB_REPO: &str = "tyuan511/portus";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const CHINA_GITHUB_MIRRORS: &[&str] = &["https://ghfast.top", "https://gh-proxy.com"];
const DIRECT_CONNECT_TIMEOUT_SECS: u64 = 3;
const DIRECT_MAX_TIME_SECS: u64 = 6;
const MIRROR_CONNECT_TIMEOUT_SECS: u64 = 4;
const MIRROR_MAX_TIME_SECS: u64 = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl Version {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let trimmed = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        let without_build = trimmed.split('+').next().unwrap_or(trimmed);
        let (core, pre) = match without_build.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p.to_owned())),
            Some((c, _)) => (c, None),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    pub fn current() -> Self {
        Self::parse(CURRENT_VERSION).unwrap_or(Self {
            major: 0,
            minor: 0,
            patch: 0,
            pre: None,
        })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_prerelease(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut a_parts = a.split('.');
    let mut b_parts = b.split('.');
    loop {
        match (a_parts.next(), b_parts.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ap), Some(bp)) => {
                let ord = match (ap.parse::<u64>(), bp.parse::<u64>()) {
                    (Ok(an), Ok(bn)) => an.cmp(&bn),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => ap.cmp(bp),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub mirror_urls: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub name: String,
    pub notes: String,
    pub html_url: String,
    pub published_at: Option<String>,
    pub asset: Option<ReleaseAsset>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        release: ReleaseInfo,
        downloaded: u64,
        total: u64,
    },
    Preparing {
        release: ReleaseInfo,
    },
    ReadyToRestart {
        release: ReleaseInfo,
        staged_app: PathBuf,
        target_app: PathBuf,
        staging_root: PathBuf,
    },
    DownloadedInstaller {
        release: ReleaseInfo,
        installer_path: PathBuf,
    },
    Error(String),
}

impl UpdateStatus {
    pub fn has_pending_update(&self) -> bool {
        matches!(
            self,
            Self::Available(_)
                | Self::Downloading { .. }
                | Self::Preparing { .. }
                | Self::ReadyToRestart { .. }
                | Self::DownloadedInstaller { .. }
        )
    }

    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Preparing { .. }
        )
    }
}

#[derive(Clone, Debug)]
pub enum UpdateUiEvent {
    Changed,
    UpdateFound {
        release: ReleaseInfo,
        silent: bool,
    },
    UpToDate {
        silent: bool,
    },
    ReadyToRestart {
        release: ReleaseInfo,
    },
    InstallerDownloaded {
        release: ReleaseInfo,
    },
    CheckFailed {
        message: String,
        silent: bool,
    },
    InstallFailed {
        message: String,
    },
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default, alias = "digest")]
    sha256: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ManifestAsset {
    name: String,
    url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    sha256: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LatestManifest {
    #[serde(default)]
    version: Option<String>,
    tag: String,
    release_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<ManifestAsset>,
}

#[derive(Deserialize)]
struct MirrorReleaseHint {
    #[serde(alias = "tag_name")]
    tag: String,
    #[serde(default)]
    draft: bool,
}

impl ReleaseAsset {
    fn from_metadata(name: String, download_url: String, size: u64, sha256: Option<String>) -> Self {
        Self {
            name,
            download_url,
            size,
            sha256: normalize_sha256(sha256.as_deref()),
            mirror_urls: Vec::new(),
        }
    }
}

pub struct UpdateManager {
    status: Mutex<UpdateStatus>,
    checking: Arc<AtomicBool>,
    ui_tx: Option<async_channel::Sender<UpdateUiEvent>>,
    cancel_download: Arc<AtomicBool>,
}

struct CheckingGuard(Arc<AtomicBool>);

impl Drop for CheckingGuard {
    fn drop(&mut self) {
        self.0.store(false, AtomicOrdering::SeqCst);
    }
}

fn release_version(status: &UpdateStatus) -> Option<Version> {
    let tag = match status {
        UpdateStatus::Available(r)
        | UpdateStatus::Downloading { release: r, .. }
        | UpdateStatus::Preparing { release: r }
        | UpdateStatus::ReadyToRestart { release: r, .. }
        | UpdateStatus::DownloadedInstaller { release: r, .. } => &r.tag_name,
        _ => return None,
    };
    Version::parse(tag)
}

fn staging_root_of(status: &UpdateStatus) -> Option<PathBuf> {
    match status {
        UpdateStatus::ReadyToRestart { staging_root, .. } => Some(staging_root.clone()),
        _ => None,
    }
}

#[derive(Debug)]
enum CheckTransition {
    Update {
        next: UpdateStatus,
        event: UpdateUiEvent,
        cleanup_staging: Option<PathBuf>,
    },
    KeepExisting {
        event: Option<UpdateUiEvent>,
    },
}

fn resolve_check_result(
    previous: &UpdateStatus,
    current: &Version,
    result: Result<Option<ReleaseInfo>, String>,
    silent: bool,
) -> CheckTransition {
    match result {
        Ok(Some(release)) => {
            let latest = Version::parse(&release.tag_name);
            if let Some(latest_ver) = latest.filter(|v| v > current) {
                let prev_ver = release_version(previous);
                if prev_ver.as_ref() == Some(&latest_ver) {
                    // Upgrade an advisory Available entry if an official verified asset arrived.
                    if let UpdateStatus::Available(prev_release) = previous
                        && prev_release.asset.is_none()
                        && release.asset.is_some()
                    {
                        return CheckTransition::Update {
                            next: UpdateStatus::Available(release.clone()),
                            event: UpdateUiEvent::UpdateFound { release, silent },
                            cleanup_staging: None,
                        };
                    }
                    let event = (!silent).then_some(UpdateUiEvent::UpdateFound { release, silent });
                    return CheckTransition::KeepExisting { event };
                }
                // Either no pending update, or a newer version (e.g. v0.5.0 -> v0.6.0) appeared.
                CheckTransition::Update {
                    next: UpdateStatus::Available(release.clone()),
                    event: UpdateUiEvent::UpdateFound { release, silent },
                    cleanup_staging: staging_root_of(previous),
                }
            } else {
                CheckTransition::Update {
                    next: UpdateStatus::UpToDate,
                    event: UpdateUiEvent::UpToDate { silent },
                    cleanup_staging: staging_root_of(previous),
                }
            }
        }
        Ok(None) => CheckTransition::Update {
            next: UpdateStatus::UpToDate,
            event: UpdateUiEvent::UpToDate { silent },
            cleanup_staging: staging_root_of(previous),
        },
        Err(err) => {
            if previous.has_pending_update() {
                CheckTransition::KeepExisting {
                    event: Some(UpdateUiEvent::CheckFailed {
                        message: err,
                        silent,
                    }),
                }
            } else if silent {
                CheckTransition::Update {
                    next: UpdateStatus::Idle,
                    event: UpdateUiEvent::CheckFailed {
                        message: err,
                        silent: true,
                    },
                    cleanup_staging: None,
                }
            } else {
                CheckTransition::Update {
                    next: UpdateStatus::Error(err.clone()),
                    event: UpdateUiEvent::CheckFailed {
                        message: err,
                        silent: false,
                    },
                    cleanup_staging: None,
                }
            }
        }
    }
}

impl UpdateManager {
    pub fn new(ui_tx: Option<async_channel::Sender<UpdateUiEvent>>) -> Arc<Self> {
        Arc::new(Self {
            status: Mutex::new(UpdateStatus::Idle),
            checking: Arc::new(AtomicBool::new(false)),
            ui_tx,
            cancel_download: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn status(&self) -> UpdateStatus {
        self.status.lock().unwrap().clone()
    }

    fn set_status(&self, next: UpdateStatus) {
        *self.status.lock().unwrap() = next;
        self.emit(UpdateUiEvent::Changed);
    }

    fn emit(&self, event: UpdateUiEvent) {
        if let Some(tx) = &self.ui_tx {
            let _ = tx.try_send(event);
        }
    }

    pub fn check_for_updates(self: &Arc<Self>, silent: bool) {
        if self
            .checking
            .compare_exchange(false, true, AtomicOrdering::SeqCst, AtomicOrdering::SeqCst)
            .is_err()
        {
            return;
        }
        let checking_guard = CheckingGuard(Arc::clone(&self.checking));
        let has_pending = {
            let mut guard = self.status.lock().unwrap();
            if matches!(
                *guard,
                UpdateStatus::Downloading { .. } | UpdateStatus::Preparing { .. }
            ) {
                return;
            }
            let pending = guard.has_pending_update();
            // Only show the `Checking` spinner when nothing actionable is already displayed;
            // re-checks over `Available` / `ReadyToRestart` / `DownloadedInstaller` run in the
            // background so the user never loses a ready update if a check fails transiently.
            if !pending {
                *guard = UpdateStatus::Checking;
            }
            pending
        };
        if !has_pending {
            self.emit(UpdateUiEvent::Changed);
        }

        let manager = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("portus-update-check".into())
            .spawn(move || {
                let _guard = checking_guard;
                let result = fetch_latest_release();
                let current = Version::current();
                let (cleanup_staging, event_opt, changed) = {
                    let mut guard = manager.status.lock().unwrap();
                    if matches!(
                        *guard,
                        UpdateStatus::Downloading { .. } | UpdateStatus::Preparing { .. }
                    ) {
                        return;
                    }
                    match resolve_check_result(&guard, &current, result, silent) {
                        CheckTransition::Update {
                            next,
                            event,
                            cleanup_staging,
                        } => {
                            *guard = next;
                            (cleanup_staging, Some(event), true)
                        }
                        CheckTransition::KeepExisting { event } => (None, event, false),
                    }
                };
                if let Some(dir) = cleanup_staging {
                    let _ = fs::remove_dir_all(&dir);
                }
                if changed {
                    manager.emit(UpdateUiEvent::Changed);
                }
                if let Some(event) = event_opt {
                    manager.emit(event);
                }
            });
        if spawned.is_err() && !has_pending {
            self.set_status(UpdateStatus::Idle);
        }
    }

    pub fn download_and_prepare(self: &Arc<Self>, release: ReleaseInfo) {
        let Some(asset) = release.asset.clone() else {
            let _ = open_external_url(&release.html_url);
            return;
        };

        {
            let mut guard = self.status.lock().unwrap();
            if guard.is_busy() {
                return;
            }
            *guard = UpdateStatus::Downloading {
                release: release.clone(),
                downloaded: 0,
                total: asset.size,
            };
        }
        self.cancel_download.store(false, AtomicOrdering::SeqCst);
        self.emit(UpdateUiEvent::Changed);

        let manager = Arc::clone(self);
        let cancel_flag = Arc::clone(&self.cancel_download);

        std::thread::Builder::new()
            .name("portus-update-download".into())
            .spawn(move || {
                // Re-check before downloading so a stale cached banner (e.g. v0.5.0)
                // automatically upgrades straight to the newest official release (v0.6.0).
                let (release, asset) = match fetch_latest_release() {
                    Ok(Some(latest))
                        if Version::parse(&latest.tag_name)
                            .zip(Version::parse(&release.tag_name))
                            .is_some_and(|(l, r)| l > r)
                            && latest.asset.is_some() =>
                    {
                        let latest_asset = latest.asset.clone().expect("checked is_some");
                        manager.set_status(UpdateStatus::Downloading {
                            release: latest.clone(),
                            downloaded: 0,
                            total: latest_asset.size,
                        });
                        (latest, latest_asset)
                    }
                    _ => (release, asset),
                };
                let result = download_and_stage_asset(&manager, &release, &asset, &cancel_flag);
                match result {
                    Ok(StageOutcome::Cancelled) => {
                        manager.set_status(UpdateStatus::Available(release));
                    }
                    Ok(StageOutcome::ReadyToRestart {
                        staged_app,
                        target_app,
                        staging_root,
                    }) => {
                        manager.set_status(UpdateStatus::ReadyToRestart {
                            release: release.clone(),
                            staged_app,
                            target_app,
                            staging_root,
                        });
                        manager.emit(UpdateUiEvent::ReadyToRestart { release });
                    }
                    Ok(StageOutcome::DownloadedInstaller { installer_path }) => {
                        let _ = open_external_path(&installer_path);
                        manager.set_status(UpdateStatus::DownloadedInstaller {
                            release: release.clone(),
                            installer_path,
                        });
                        manager.emit(UpdateUiEvent::InstallerDownloaded { release });
                    }
                    Err(err) => {
                        manager.set_status(UpdateStatus::Error(err.clone()));
                        manager.emit(UpdateUiEvent::InstallFailed { message: err });
                    }
                }
            })
            .ok();
    }

    pub fn cancel_download(&self) {
        self.cancel_download.store(true, AtomicOrdering::SeqCst);
    }

    pub fn launch_installer_and_prepare_quit(&self) -> Result<(), String> {
        let status = self.status();
        match status {
            UpdateStatus::ReadyToRestart {
                staged_app,
                target_app,
                staging_root,
                ..
            } => spawn_macos_relaunch_helper(&staged_app, &target_app, &staging_root),
            UpdateStatus::DownloadedInstaller { installer_path, .. } => {
                open_external_path(&installer_path)
            }
            _ => Err("No staged update ready to install.".to_owned()),
        }
    }
}

enum StageOutcome {
    Cancelled,
    ReadyToRestart {
        staged_app: PathBuf,
        target_app: PathBuf,
        staging_root: PathBuf,
    },
    DownloadedInstaller {
        installer_path: PathBuf,
    },
}

fn update_repo() -> String {
    std::env::var("PORTUS_UPDATE_REPO")
        .ok()
        .map(|repo| repo.trim().to_owned())
        .filter(|repo| !repo.is_empty())
        .unwrap_or_else(|| DEFAULT_GITHUB_REPO.to_owned())
}

fn custom_update_api_url() -> Option<String> {
    std::env::var("PORTUS_UPDATE_API_URL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn latest_manifest_url(repo: &str) -> String {
    format!("https://github.com/{repo}/releases/latest/download/latest.json")
}

fn github_latest_release_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases/latest")
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MirrorPreference {
    Auto,
    DirectOnly,
    Custom(String),
}

fn mirror_preference() -> MirrorPreference {
    match std::env::var("PORTUS_UPDATE_MIRROR") {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                MirrorPreference::Auto
            } else if trimmed.eq_ignore_ascii_case("direct")
                || trimmed.eq_ignore_ascii_case("off")
                || trimmed.eq_ignore_ascii_case("none")
            {
                MirrorPreference::DirectOnly
            } else {
                MirrorPreference::Custom(trimmed.trim_end_matches('/').to_owned())
            }
        }
        Err(_) => MirrorPreference::Auto,
    }
}

fn mirror_prefixed_url(mirror_base: &str, target_url: &str) -> String {
    let base = mirror_base.trim_end_matches('/');
    if base.is_empty() || !target_url.starts_with("https://") {
        return target_url.to_owned();
    }
    format!("{base}/{target_url}")
}

fn normalize_sha256(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let hex_part = trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))
        .unwrap_or(trimmed);
    if hex_part.len() == 64 && hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex_part.to_ascii_lowercase())
    } else {
        None
    }
}

fn curl_get_text(
    url: &str,
    headers: &[(&str, &str)],
    connect_timeout_secs: u64,
    max_time_secs: u64,
) -> Result<(u16, String), String> {
    let user_agent = format!("Portus/{CURRENT_VERSION}");
    let connect_arg = connect_timeout_secs.to_string();
    let max_arg = max_time_secs.to_string();
    let mut cmd = Command::new("curl");
    cmd.args([
        "-q",
        "-sS",
        "-L",
        "--proto",
        "=http,https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        &connect_arg,
        "--max-time",
        &max_arg,
    ]);
    for (name, value) in headers {
        cmd.arg("-H").arg(format!("{name}: {value}"));
    }
    cmd.arg("-H")
        .arg(format!("User-Agent: {user_agent}"))
        .args(["-w", "\n%{http_code}\n%{url_effective}", "--", url]);

    let output = cmd
        .output()
        .map_err(|err| format!("Failed to invoke curl: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            "Network request failed while checking for updates.".to_owned()
        } else {
            stderr
        });
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let (response, effective_url) = raw
        .rsplit_once('\n')
        .ok_or_else(|| "Unexpected response from update server.".to_owned())?;
    verify_metadata_origin(url, effective_url)?;
    let (body, code_str) = response
        .rsplit_once('\n')
        .ok_or_else(|| "Unexpected response from update server.".to_owned())?;
    let status_code: u16 = code_str
        .trim()
        .parse()
        .map_err(|_| "Invalid HTTP status code from update server.".to_owned())?;

    Ok((status_code, body.to_owned()))
}

fn verify_metadata_origin(request_url: &str, effective_url: &str) -> Result<(), String> {
    let requested = url::Url::parse(request_url).map_err(|err| err.to_string())?;
    let effective = url::Url::parse(effective_url).map_err(|err| err.to_string())?;
    let valid = match requested.host_str() {
        Some("api.github.com") => effective.origin() == requested.origin(),
        Some("github.com") => {
            effective.scheme() == "https"
                && effective.port().is_none()
                && matches!(effective.host_str(), Some("github.com" | "release-assets.githubusercontent.com" | "objects.githubusercontent.com"))
        }
        // Other endpoints only provide advisory metadata.
        _ => true,
    };
    if valid {
        Ok(())
    } else {
        Err("GitHub update metadata redirected to an untrusted origin.".to_owned())
    }
}

type MetadataRequest = fn(&str, &[(&str, &str)], u64, u64) -> Result<(u16, String), String>;

fn fetch_release_from_api(
    request: MetadataRequest,
    url: &str,
    server_label: &str,
    connect_timeout_secs: u64,
    max_time_secs: u64,
) -> Result<Option<ReleaseInfo>, String> {
    let (status_code, body) = request(
        url,
        &[
            ("Accept", "application/vnd.github+json, application/json"),
            ("Cache-Control", "no-cache"),
            ("X-GitHub-Api-Version", "2022-11-28"),
        ],
        connect_timeout_secs,
        max_time_secs,
    )?;

    if status_code == 403 {
        return Err("GitHub API rate limit reached. Please try again later.".to_owned());
    }
    if !(200..300).contains(&status_code) {
        return Err(format!("{server_label} returned HTTP {status_code}."));
    }

    parse_release_response(&body)
}

fn apply_mirror_routes(release: &mut ReleaseInfo, preferred_mirror: Option<&str>, allow_mirrors: bool) {
    let Some(asset) = release.asset.as_mut() else {
        return;
    };
    if !allow_mirrors || asset.sha256.is_none() {
        asset.mirror_urls.clear();
        return;
    }

    let mut ordered_mirrors = Vec::new();
    if let Some(pref) = preferred_mirror {
        ordered_mirrors.push(mirror_prefixed_url(pref, &asset.download_url));
    }
    for &mirror in CHINA_GITHUB_MIRRORS {
        if preferred_mirror == Some(mirror) {
            continue;
        }
        let candidate = mirror_prefixed_url(mirror, &asset.download_url);
        if !ordered_mirrors.contains(&candidate) {
            ordered_mirrors.push(candidate);
        }
    }

    if !ordered_mirrors.is_empty() {
        // Default to mirror-first for fast downloads; keep direct GitHub as the last fallback.
        // Every downloaded artifact is still verified against the official GitHub SHA-256.
        let direct = asset.download_url.clone();
        asset.download_url = ordered_mirrors.remove(0);
        ordered_mirrors.push(direct);
    }

    asset.mirror_urls = ordered_mirrors;
}

// A mirror can advertise a new release, but cannot authorize installation or confirm freshness.
fn mirror_release_hint(repo: &str, body: &str) -> Option<ReleaseInfo> {
    let hint: MirrorReleaseHint = serde_json::from_str(body).ok()?;
    let tag = hint.tag.trim();
    if hint.draft || parse_release_tag(tag)? <= Version::current() {
        return None;
    }
    Some(ReleaseInfo {
        tag_name: tag.to_owned(),
        version: strip_tag_prefix(tag),
        name: format!("Portus {tag}"),
        notes: String::new(),
        html_url: official_release_url(repo, tag),
        published_at: None,
        asset: None,
    })
}

fn fetch_via_mirrors(
    request: MetadataRequest,
    repo: &str,
    mirrors: &[&str],
) -> Result<Option<ReleaseInfo>, String> {
    let manifest_url = latest_manifest_url(repo);
    let api_url = github_latest_release_url(repo);
    for target in [&manifest_url, &api_url] {
        for mirror in mirrors {
            let proxied = mirror_prefixed_url(mirror, target);
            if let Ok((status, body)) = request(
                &proxied,
                &[("Accept", "application/json"), ("Cache-Control", "no-cache")],
                MIRROR_CONNECT_TIMEOUT_SECS,
                MIRROR_MAX_TIME_SECS,
            ) && (200..300).contains(&status)
                && let Some(release) = mirror_release_hint(repo, &body)
            {
                return Ok(Some(release));
            }
        }
    }
    Err("Could not verify the latest release via GitHub or find a newer release via the update mirrors.".to_owned())
}

fn fetch_latest_release() -> Result<Option<ReleaseInfo>, String> {
    let repo = update_repo();
    validate_update_repo(&repo)?;
    if let Some(custom_url) = custom_update_api_url() {
        // Alternate metadata endpoints are advisory unless GitHub confirms the release.
        let (status, body) = curl_get_text(
            &custom_url,
            &[("Accept", "application/json"), ("Cache-Control", "no-cache")],
            MIRROR_CONNECT_TIMEOUT_SECS,
            MIRROR_MAX_TIME_SECS,
        )?;
        if !(200..300).contains(&status) {
            return Err(format!("Update server returned HTTP {status}."));
        }
        return mirror_release_hint(&repo, &body).map(Some)
            .ok_or_else(|| "The alternate update server did not confirm a newer release.".to_owned());
    }
    fetch_standard_release(curl_get_text, &repo, mirror_preference())
}

fn fetch_direct_official_release(
    request: MetadataRequest,
    repo: &str,
    preferred_mirror: Option<&str>,
    allow_mirrors: bool,
) -> Result<Option<ReleaseInfo>, String> {
    let manifest_url = latest_manifest_url(repo);
    let api_url = github_latest_release_url(repo);

    if let Ok((status, body)) = request(
        &manifest_url,
        &[("Accept", "application/json"), ("Cache-Control", "no-cache")],
        DIRECT_CONNECT_TIMEOUT_SECS,
        DIRECT_MAX_TIME_SECS,
    ) && (200..300).contains(&status)
        && let Ok(Some(mut release)) = parse_latest_manifest_json(&body)
    {
        authorize_official_release(&mut release, repo);
        apply_mirror_routes(&mut release, preferred_mirror, allow_mirrors);
        return Ok(Some(release));
    }

    // The releases CDN and the API use different hosts; try both.
    match fetch_release_from_api(
        request,
        &api_url,
        "GitHub API",
        DIRECT_CONNECT_TIMEOUT_SECS + 1,
        DIRECT_MAX_TIME_SECS + 2,
    ) {
        Ok(Some(mut release)) => {
            authorize_official_release(&mut release, repo);
            apply_mirror_routes(&mut release, preferred_mirror, allow_mirrors);
            Ok(Some(release))
        }
        Ok(None) => Ok(None),
        Err(err) => Err(err),
    }
}

fn fetch_standard_release(
    request: MetadataRequest,
    repo: &str,
    pref: MirrorPreference,
) -> Result<Option<ReleaseInfo>, String> {
    validate_update_repo(repo)?;
    let allow_mirrors = pref != MirrorPreference::DirectOnly;
    let preferred_mirror = match &pref {
        MirrorPreference::Custom(url) => Some(url.as_str()),
        _ => None,
    };

    if allow_mirrors {
        let mirror_hint = match preferred_mirror {
            Some(mirror) => fetch_via_mirrors(request, repo, &[mirror]),
            None => fetch_via_mirrors(request, repo, CHINA_GITHUB_MIRRORS),
        }
        .ok()
        .flatten();
        // Still confirm with GitHub to authorize the SHA-256 asset (with mirror-first
        // download URLs). If GitHub is unreachable or slower than the mirror hint, fall
        // back to the advisory mirror release so users are notified promptly.
        return match fetch_direct_official_release(request, repo, preferred_mirror, allow_mirrors) {
            Ok(Some(release)) => {
                if let Some(hint) = mirror_hint
                    && Version::parse(&hint.tag_name)
                        .zip(Version::parse(&release.tag_name))
                        .is_some_and(|(m, g)| m > g)
                {
                    Ok(Some(hint))
                } else {
                    Ok(Some(release))
                }
            }
            Ok(None) => Ok(mirror_hint),
            Err(err) => match mirror_hint {
                Some(hint) => Ok(Some(hint)),
                None => Err(err),
            },
        };
    }

    match fetch_direct_official_release(request, repo, preferred_mirror, false) {
        Ok(Some(release)) => Ok(Some(release)),
        Ok(None) => Err("GitHub did not return a published release.".to_owned()),
        Err(err) => Err(err),
    }
}

fn validate_update_repo(repo: &str) -> Result<(), String> {
    let valid_part = |part: &str| {
        !part.is_empty() && part != "." && part != ".."
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    if repo.split_once('/').is_some_and(|(owner, name)| valid_part(owner) && valid_part(name)) {
        Ok(())
    } else {
        Err("Invalid GitHub update repository; expected owner/repository.".to_owned())
    }
}

fn official_release_url(repo: &str, tag: &str) -> String {
    format!("https://github.com/{repo}/releases/tag/{tag}")
}

fn parse_release_tag(tag: &str) -> Option<Version> {
    if tag.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)) {
        Version::parse(tag)
    } else {
        None
    }
}

fn authorize_official_release(release: &mut ReleaseInfo, repo: &str) {
    // This function is called only for metadata fetched directly from GitHub.
    release.html_url = official_release_url(repo, &release.tag_name);
    release.asset = release.asset.take().filter(|asset| {
        if asset.sha256.is_none()
            || asset.name.is_empty()
            || !asset.name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.+".contains(&b))
        {
            return false;
        }
        let prefix = format!("https://github.com/{repo}/releases/download/");
        let suffix = format!("{}/{}", release.tag_name, asset.name);
        asset.download_url.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(&prefix))
            && asset.download_url.get(prefix.len()..) == Some(suffix.as_str())
    });
}

fn strip_tag_prefix(tag: &str) -> String {
    tag.strip_prefix('v')
        .or_else(|| tag.strip_prefix('V'))
        .unwrap_or(tag)
        .to_owned()
}

fn parse_release_response(json_str: &str) -> Result<Option<ReleaseInfo>, String> {
    if let Ok(Some(manifest)) = parse_latest_manifest_json(json_str) {
        return Ok(Some(manifest));
    }
    parse_github_release_json(json_str)
}

impl From<ManifestAsset> for ReleaseAsset {
    fn from(asset: ManifestAsset) -> Self {
        Self::from_metadata(asset.name, asset.url, asset.size, asset.sha256)
    }
}

impl From<GithubAsset> for ReleaseAsset {
    fn from(asset: GithubAsset) -> Self {
        Self::from_metadata(asset.name, asset.browser_download_url, asset.size, asset.sha256)
    }
}

fn parse_latest_manifest_json(json_str: &str) -> Result<Option<ReleaseInfo>, String> {
    let manifest: LatestManifest =
        serde_json::from_str(json_str).map_err(|err| format!("Failed to parse manifest JSON: {err}"))?;
    let tag = manifest.tag.trim().to_owned();
    parse_release_tag(&tag).ok_or_else(|| "Invalid release tag in update manifest.".to_owned())?;
    if manifest.assets.is_empty() {
        return Ok(None);
    }
    let version = manifest
        .version
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| strip_tag_prefix(&tag));
    let assets: Vec<_> = manifest.assets.into_iter().map(ReleaseAsset::from).collect();
    let asset = select_platform_asset(&assets, std::env::consts::OS, std::env::consts::ARCH);
    let name = format!("Portus {tag}");
    Ok(Some(ReleaseInfo {
        tag_name: tag,
        version,
        name,
        notes: String::new(),
        html_url: manifest.release_url,
        published_at: manifest.published_at,
        asset,
    }))
}

fn parse_github_release_json(json_str: &str) -> Result<Option<ReleaseInfo>, String> {
    let release: GithubRelease =
        serde_json::from_str(json_str).map_err(|err| format!("Failed to parse release JSON: {err}"))?;
    if release.draft {
        return Ok(None);
    }
    parse_release_tag(&release.tag_name).ok_or_else(|| "Invalid release tag from GitHub.".to_owned())?;
    let version = strip_tag_prefix(&release.tag_name);
    let assets: Vec<_> = release.assets.into_iter().map(ReleaseAsset::from).collect();
    let asset = select_platform_asset(&assets, std::env::consts::OS, std::env::consts::ARCH);
    let name = release
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("Portus {}", release.tag_name));
    Ok(Some(ReleaseInfo {
        tag_name: release.tag_name,
        version,
        name,
        notes: release.body.unwrap_or_default().trim().to_owned(),
        html_url: release.html_url,
        published_at: release.published_at,
        asset,
    }))
}

fn select_platform_asset(assets: &[ReleaseAsset], os: &str, arch: &str) -> Option<ReleaseAsset> {
    let arch_tokens: &[&str] = match arch {
        "aarch64" => &["arm64", "aarch64"],
        "x86_64" => &["x86_64", "x64", "amd64"],
        other => &[other],
    };

    if os == "macos" {
        let is_dmg = |a: &&ReleaseAsset| a.name.to_ascii_lowercase().ends_with(".dmg");
        let matches_arch = |a: &&ReleaseAsset| {
            let lower = a.name.to_ascii_lowercase();
            arch_tokens.iter().any(|tok| lower.contains(tok))
        };
        return assets
            .iter()
            .find(|a| is_dmg(a) && matches_arch(a))
            .or_else(|| {
                assets.iter().find(|a| {
                    is_dmg(a) && a.name.to_ascii_lowercase().contains("universal")
                })
            })
            .cloned();
    }

    assets
        .iter()
        .find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.contains(os) && arch_tokens.iter().any(|tok| lower.contains(tok))
        })
        .cloned()
}

fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let mut file = fs::File::open(path)
        .map_err(|err| format!("Could not open downloaded file for checksum verification: {err}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|err| format!("Failed reading downloaded file for verification: {err}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex::encode(hasher.finalize());
    if actual.eq_ignore_ascii_case(expected_hex) {
        Ok(())
    } else {
        Err(format!(
            "Downloaded installer SHA-256 mismatch (expected {expected_hex}, got {actual})."
        ))
    }
}

fn build_download_candidates(asset: &ReleaseAsset) -> Vec<String> {
    let mut candidates = Vec::with_capacity(1 + asset.mirror_urls.len());
    candidates.push(asset.download_url.clone());
    for url in &asset.mirror_urls {
        if !candidates.contains(url) {
            candidates.push(url.clone());
        }
    }
    candidates
}

fn download_from_url(
    url: &str,
    dest_path: &Path,
    manager: &UpdateManager,
    release: &ReleaseInfo,
    total_size: u64,
    cancel_flag: &AtomicBool,
) -> Result<bool, String> {
    let _ = fs::remove_file(dest_path);
    let user_agent = format!("Portus/{CURRENT_VERSION}");
    let mut child = Command::new("curl")
        .args([
            "-q",
            "-sS",
            "-L",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--fail",
            "--connect-timeout",
            "8",
            "--speed-limit",
            "8192",
            "--speed-time",
            "10",
            "-H",
            &format!("User-Agent: {user_agent}"),
            "-o",
        ])
        .arg(dest_path)
        .arg("--")
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Failed to start download: {err}"))?;

    let mut last_reported = 0u64;
    let exit_status = loop {
        if cancel_flag.load(AtomicOrdering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(dest_path);
            return Ok(false);
        }
        if let Ok(meta) = fs::metadata(dest_path) {
            let len = meta.len();
            if len != last_reported {
                last_reported = len;
                manager.set_status(UpdateStatus::Downloading {
                    release: release.clone(),
                    downloaded: len,
                    total: total_size.max(len),
                });
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(120)),
            Err(err) => {
                let _ = fs::remove_file(dest_path);
                return Err(format!("Download interrupted: {err}"));
            }
        }
    };

    if !exit_status.success() {
        let mut err_buf = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut err_buf);
        }
        let _ = fs::remove_file(dest_path);
        let msg = err_buf.trim();
        return Err(if msg.is_empty() {
            "Failed to download update package.".to_owned()
        } else {
            format!("Download failed: {msg}")
        });
    }

    if let Ok(meta) = fs::metadata(dest_path) {
        manager.set_status(UpdateStatus::Downloading {
            release: release.clone(),
            downloaded: meta.len(),
            total: total_size.max(meta.len()),
        });
    }

    Ok(true)
}

fn download_and_stage_asset(
    manager: &UpdateManager,
    release: &ReleaseInfo,
    asset: &ReleaseAsset,
    cancel_flag: &AtomicBool,
) -> Result<StageOutcome, String> {
    let expected_sha = asset.sha256.as_deref()
        .ok_or_else(|| "No trusted SHA-256 available for this update.".to_owned())?;
    let base_dir = std::env::temp_dir().join("portus-updates");
    fs::create_dir_all(&base_dir)
        .map_err(|err| format!("Could not create update temp directory: {err}"))?;
    let staging_dir = tempfile::Builder::new()
        .prefix("portus-update-")
        .tempdir_in(&base_dir)
        .map_err(|err| format!("Could not create staging directory: {err}"))?;
    let staging_root = staging_dir.keep();

    let safe_name = Path::new(&asset.name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Portus-update.dmg");
    let dmg_path = staging_root.join(safe_name);

    let candidates = build_download_candidates(asset);
    let mut last_err = "Failed to download update package.".to_owned();
    let mut downloaded = false;

    for url in candidates {
        match download_from_url(&url, &dmg_path, manager, release, asset.size, cancel_flag) {
            Ok(false) => {
                let _ = fs::remove_dir_all(&staging_root);
                return Ok(StageOutcome::Cancelled);
            }
            Ok(true) => {
                if let Err(err) = verify_file_sha256(&dmg_path, expected_sha) {
                    let _ = fs::remove_file(&dmg_path);
                    last_err = err;
                    continue;
                }
                downloaded = true;
                break;
            }
            Err(err) => {
                last_err = err;
            }
        }
    }

    if !downloaded {
        let _ = fs::remove_dir_all(&staging_root);
        return Err(last_err);
    }

    #[cfg(target_os = "macos")]
    {
        if dmg_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("dmg"))
            && let Some(target_app) = current_app_bundle_path()
            && is_parent_writable(&target_app)
        {
            manager.set_status(UpdateStatus::Preparing {
                release: release.clone(),
            });
            match extract_app_from_dmg(&dmg_path, &staging_root) {
                Ok(staged_app) => {
                    let _ = fs::remove_file(&dmg_path);
                    return Ok(StageOutcome::ReadyToRestart {
                        staged_app,
                        target_app,
                        staging_root,
                    });
                }
                Err(err) => {
                    let _ = fs::remove_dir_all(&staging_root);
                    return Err(err);
                }
            }
        }
    }

    Ok(StageOutcome::DownloadedInstaller {
        installer_path: dmg_path,
    })
}

pub fn current_app_bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    app_bundle_from_exe(&exe)
}

fn app_bundle_from_exe(exe: &Path) -> Option<PathBuf> {
    // Expected layout: /Applications/Portus.app/Contents/MacOS/portus
    let macos_dir = exe.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    if app_dir.extension()?.to_str()? != "app" {
        return None;
    }
    Some(app_dir.to_path_buf())
}

#[cfg(target_os = "macos")]
fn is_parent_writable(target_app: &Path) -> bool {
    let Some(parent) = target_app.parent() else {
        return false;
    };
    tempfile::NamedTempFile::new_in(parent).is_ok()
}

#[cfg(target_os = "macos")]
fn extract_app_from_dmg(dmg_path: &Path, staging_root: &Path) -> Result<PathBuf, String> {
    let mount_dir = staging_root.join("mnt");
    fs::create_dir_all(&mount_dir)
        .map_err(|err| format!("Failed to create mount point: {err}"))?;

    let attach = Command::new("hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-quiet", "-mountpoint"])
        .arg(&mount_dir)
        .arg(dmg_path)
        .output()
        .map_err(|err| format!("Failed to run hdiutil: {err}"))?;
    if !attach.status.success() {
        let stderr = String::from_utf8_lossy(&attach.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            "Failed to mount downloaded DMG.".to_owned()
        } else {
            format!("Failed to mount DMG: {stderr}")
        });
    }

    let copy_result = (|| -> Result<PathBuf, String> {
        let source_app = find_app_in_dir(&mount_dir)
            .ok_or_else(|| "No .app bundle found inside downloaded DMG.".to_owned())?;
        let app_name = source_app
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Portus.app");
        let staged_app = staging_root.join(app_name);

        let ditto = Command::new("ditto")
            .arg(&source_app)
            .arg(&staged_app)
            .output()
            .map_err(|err| format!("Failed to run ditto: {err}"))?;
        if !ditto.status.success() {
            let stderr = String::from_utf8_lossy(&ditto.stderr).trim().to_owned();
            return Err(format!("Failed to copy app bundle: {stderr}"));
        }

        // Best-effort removal of quarantine attribute so relaunch is smooth.
        let _ = Command::new("xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&staged_app)
            .status();

        Ok(staged_app)
    })();

    // Always detach the DMG before returning.
    let detach = Command::new("hdiutil")
        .args(["detach", "-quiet"])
        .arg(&mount_dir)
        .status();
    if !detach.is_ok_and(|s| s.success()) {
        let _ = Command::new("hdiutil")
            .args(["detach", "-force", "-quiet"])
            .arg(&mount_dir)
            .status();
    }

    copy_result
}

#[cfg(target_os = "macos")]
fn find_app_in_dir(dir: &Path) -> Option<PathBuf> {
    let preferred = dir.join("Portus.app");
    if preferred.is_dir() {
        return Some(preferred);
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        {
            return Some(path);
        }
    }
    None
}

fn spawn_macos_relaunch_helper(
    staged_app: &Path,
    target_app: &Path,
    staging_root: &Path,
) -> Result<(), String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (staged_app, target_app, staging_root);
        Err("Automatic .app replacement is only supported on macOS.".to_owned())
    }
    #[cfg(target_os = "macos")]
    {
        let pid = std::process::id();
        let backup_app = staging_root.join("Portus.app.bak");
        let script = r#"
pid="$1"
staged="$2"
target="$3"
backup="$4"
staging_root="$5"

# Wait for the running app to exit (up to 20s)
i=0
while kill -0 "$pid" 2>/dev/null; do
  if [ "$i" -ge 100 ]; then
    break
  fi
  sleep 0.2
  i=$((i + 1))
done

rm -rf "$backup"
if [ -e "$target" ]; then
  mv "$target" "$backup" || exit 1
fi

if mv "$staged" "$target"; then
  rm -rf "$backup" "$staging_root"
  open -n "$target" >/dev/null 2>&1 || open "$target" >/dev/null 2>&1
else
  if [ -e "$backup" ] && [ ! -e "$target" ]; then
    mv "$backup" "$target"
  fi
  exit 1
fi
"#;
        Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .arg("portus-updater")
            .arg(pid.to_string())
            .arg(staged_app)
            .arg(target_app)
            .arg(&backup_app)
            .arg(staging_root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("Failed to launch update helper: {err}"))?;
        Ok(())
    }
}

pub fn open_external_url(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|err| err.to_string())?;
    if parsed.scheme() != "https" || parsed.host_str() != Some("github.com") {
        return Err("Expected an official GitHub release URL.".to_owned());
    }
    let url = parsed.as_str();
    #[cfg(target_os = "macos")]
    let res = Command::new("open").arg(url).spawn();
    #[cfg(target_os = "linux")]
    let res = Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let res = Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    res.map(|_| ()).map_err(|err| err.to_string())
}

pub fn open_external_path(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let res = Command::new("open").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let res = Command::new("xdg-open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let res = Command::new("explorer").arg(path).spawn();
    res.map(|_| ()).map_err(|err| err.to_string())
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares_semver() {
        let v010 = Version::parse("v0.1.0").unwrap();
        let v011 = Version::parse("0.1.1").unwrap();
        let v020_alpha = Version::parse("v0.2.0-alpha.1").unwrap();
        let v020_beta = Version::parse("v0.2.0-beta.2").unwrap();
        let v020_beta10 = Version::parse("v0.2.0-beta.10").unwrap();
        let v020 = Version::parse("v0.2.0").unwrap();
        let v100 = Version::parse("V1.0.0+build.42").unwrap();

        assert!(v010 < v011);
        assert!(v011 < v020_alpha);
        assert!(v020_alpha < v020_beta);
        assert!(v020_beta < v020_beta10);
        assert!(v020_beta10 < v020);
        assert!(v020 < v100);
        assert_eq!(Version::parse("v0.1.0"), Version::parse("0.1.0"));
        assert!(Version::parse("invalid").is_none());
        assert!(Version::parse("1.2").is_none());
    }

    #[test]
    fn parses_github_release_and_picks_macos_arm64_dmg() {
        let json = r###"{
            "tag_name": "v0.2.0",
            "name": "Portus v0.2.0",
            "body": "## What's New\n- In-app updates",
            "html_url": "https://github.com/tyuan511/portus/releases/tag/v0.2.0",
            "published_at": "2026-11-27T00:00:00Z",
            "draft": false,
            "assets": [
                {
                    "name": "Portus-v0.2.0-macos-x86_64.dmg",
                    "browser_download_url": "https://example.com/x86_64.dmg",
                    "size": 1000
                },
                {
                    "name": "Portus-v0.2.0-macos-arm64.dmg",
                    "url": "https://api.github.com/repos/tyuan511/portus/releases/assets/123",
                    "browser_download_url": "https://example.com/arm64.dmg",
                    "digest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "size": 2048
                }
            ]
        }"###;
        let parsed = parse_github_release_json(json).unwrap().unwrap();
        assert_eq!(parsed.tag_name, "v0.2.0");
        assert_eq!(parsed.version, "0.2.0");
        assert_eq!(parsed.name, "Portus v0.2.0");
        assert!(parsed.notes.contains("In-app updates"));

        let release: GithubRelease = serde_json::from_str(json).unwrap();
        let assets: Vec<_> = release.assets.into_iter().map(ReleaseAsset::from).collect();
        let arm = select_platform_asset(&assets, "macos", "aarch64").unwrap();
        assert_eq!(arm.name, "Portus-v0.2.0-macos-arm64.dmg");
        assert_eq!(arm.download_url, "https://example.com/arm64.dmg");
        assert_eq!(arm.sha256, Some("a".repeat(64)));
        assert_eq!(arm.size, 2048);

        let intel = select_platform_asset(&assets, "macos", "x86_64").unwrap();
        assert_eq!(intel.name, "Portus-v0.2.0-macos-x86_64.dmg");
    }

    #[test]
    fn parses_latest_manifest_json_and_picks_platform_asset() {
        let json = r###"{
            "version": "0.2.4",
            "tag": "v0.2.4",
            "releaseUrl": "https://github.com/tyuan511/Portus/releases/tag/v0.2.4",
            "publishedAt": "2026-12-03T11:40:00Z",
            "assets": [
                {
                    "name": "Portus-v0.2.4-macos-arm64.dmg",
                    "size": 4910884,
                    "sha256": "00017c",
                    "url": "https://github.com/tyuan511/Portus/releases/download/v0.2.4/Portus-v0.2.4-macos-arm64.dmg"
                },
                {
                    "name": "Portus-v0.2.4-windows-x86_64.zip",
                    "size": 6106708,
                    "sha256": "840e27",
                    "url": "https://github.com/tyuan511/Portus/releases/download/v0.2.4/Portus-v0.2.4-windows-x86_64.zip"
                }
            ]
        }"###;
        let parsed = parse_release_response(json).unwrap().unwrap();
        assert_eq!(parsed.tag_name, "v0.2.4");
        assert_eq!(parsed.version, "0.2.4");
        assert_eq!(parsed.name, "Portus v0.2.4");
        assert_eq!(
            parsed.html_url,
            "https://github.com/tyuan511/Portus/releases/tag/v0.2.4"
        );

        let manifest: LatestManifest = serde_json::from_str(json).unwrap();
        let assets: Vec<_> = manifest.assets.into_iter().map(ReleaseAsset::from).collect();
        let arm = select_platform_asset(&assets, "macos", "aarch64").unwrap();
        assert_eq!(
            arm.download_url,
            "https://github.com/tyuan511/Portus/releases/download/v0.2.4/Portus-v0.2.4-macos-arm64.dmg"
        );
        let win = select_platform_asset(&assets, "windows", "x86_64").unwrap();
        assert_eq!(win.name, "Portus-v0.2.4-windows-x86_64.zip");
    }

    #[test]
    fn tries_direct_api_when_manifest_times_out() {
        let request: MetadataRequest = |url, _, _, _| {
            if url.starts_with("https://github.com/")
                || url.starts_with("https://ghfast.top/")
                || url.starts_with("https://gh-proxy.com/")
            {
                Err("Timed out".to_owned())
            } else {
                assert!(url.starts_with("https://api.github.com/"));
                Ok((200, r#"{"tag_name":"v0.3.1","html_url":"https://github.com/tyuan511/portus/releases/tag/v0.3.1"}"#.to_owned()))
            }
        };
        for pref in [MirrorPreference::Auto, MirrorPreference::DirectOnly] {
            let release = fetch_standard_release(request, DEFAULT_GITHUB_REPO, pref)
                .unwrap()
                .unwrap();
            assert_eq!(release.tag_name, "v0.3.1");
        }
    }

    #[test]
    fn failed_update_requests_never_treat_a_404_as_up_to_date() {
        let request: MetadataRequest = |url, _, _, _| {
            if url.ends_with("latest.json") || url.starts_with("https://api.github.com/") {
                Ok((404, "Not Found".to_owned()))
            } else {
                Err("Timed out".to_owned())
            }
        };
        for pref in [
            MirrorPreference::Auto,
            MirrorPreference::DirectOnly,
            MirrorPreference::Custom("https://ghfast.top".to_owned()),
        ] {
            assert!(fetch_standard_release(request, DEFAULT_GITHUB_REPO, pref).is_err());
        }
    }

    #[test]
    fn mirrors_only_report_newer_versions_and_never_authorize_installation() {
        let request: MetadataRequest = |url, _, _, _| {
            if url.starts_with("https://ghfast.top/") {
                Ok((200, serde_json::json!({"tag": CURRENT_VERSION}).to_string()))
            } else if url.starts_with("https://gh-proxy.com/") && url.contains("api.github.com") {
                let tag = format!("v{}.0.0", Version::current().major + 1);
                Ok((200, serde_json::json!({
                    "tag_name": tag,
                    "html_url": "https://example.com/releases",
                    "assets": [{"name": "Portus-macos-arm64.dmg", "digest": "a".repeat(64)}]
                }).to_string()))
            } else {
                Ok((404, "Not Found".to_owned()))
            }
        };
        let release = fetch_standard_release(request, DEFAULT_GITHUB_REPO, MirrorPreference::Auto)
            .unwrap().unwrap();
        assert!(Version::parse(&release.tag_name).unwrap() > Version::current());
        assert!(release.asset.is_none());
        assert_eq!(release.html_url, official_release_url(DEFAULT_GITHUB_REPO, &release.tag_name));
        assert!(fetch_via_mirrors(request, DEFAULT_GITHUB_REPO, &[CHINA_GITHUB_MIRRORS[0]]).is_err());
    }

    #[test]
    fn macos_never_picks_a_lone_dmg_for_the_other_architecture() {
        let asset = |name: &str| ReleaseAsset::from_metadata(name.to_owned(), String::new(), 0, None);
        let arm = asset("Portus-v0.3.1-macos-arm64.dmg");
        let intel = asset("Portus-v0.3.1-macos-x86_64.dmg");
        let universal = asset("Portus-v0.3.1-macos-universal.dmg");
        assert!(select_platform_asset(&[arm], "macos", "x86_64").is_none());
        assert!(select_platform_asset(&[intel], "macos", "aarch64").is_none());
        assert_eq!(select_platform_asset(&[universal.clone()], "macos", "aarch64"), Some(universal));
    }

    #[test]
    fn only_verified_official_assets_are_installable() {
        let tag = "v0.3.1";
        let name = "Portus-v0.3.1-macos-arm64.dmg";
        let official = format!("https://github.com/tyuan511/Portus/releases/download/{tag}/{name}");
        let hash = Some("a".repeat(64));
        for (url, checksum, valid) in [
            (official.clone(), hash.clone(), true),
            (official.clone(), None, false),
            (official.replace("github.com", "example.com"), hash.clone(), false),
            (official.replace("/download/v0.3.1/", "/download/v0.3.0/"), hash, false),
        ] {
            let mut release = ReleaseInfo {
                tag_name: tag.to_owned(),
                version: "0.3.1".to_owned(),
                name: "Portus v0.3.1".to_owned(),
                notes: String::new(),
                html_url: "https://example.com/releases".to_owned(),
                published_at: None,
                asset: Some(ReleaseAsset::from_metadata(name.to_owned(), url, 100, checksum)),
            };
            authorize_official_release(&mut release, DEFAULT_GITHUB_REPO);
            assert_eq!(release.asset.is_some(), valid);
            assert_eq!(release.html_url, official_release_url(DEFAULT_GITHUB_REPO, tag));
        }
    }

    #[test]
    fn verifies_final_origin_of_github_metadata_requests() {
        let manifest = latest_manifest_url(DEFAULT_GITHUB_REPO);
        let api = github_latest_release_url(DEFAULT_GITHUB_REPO);
        assert!(verify_metadata_origin(&manifest, "https://release-assets.githubusercontent.com/file").is_ok());
        assert!(verify_metadata_origin(&api, &api).is_ok());
        assert!(verify_metadata_origin(&manifest, "https://example.com/latest.json").is_err());
        assert!(verify_metadata_origin(&api, &manifest).is_err());
    }

    #[test]
    fn builds_mirror_first_and_direct_first_download_candidates() {
        let direct_url = "https://github.com/tyuan511/Portus/releases/download/v0.2.4/Portus-v0.2.4-macos-arm64.dmg";
        let mut release = ReleaseInfo {
            tag_name: "v0.2.4".into(),
            version: "0.2.4".into(),
            name: "Portus v0.2.4".into(),
            notes: String::new(),
            html_url: "https://github.com/tyuan511/Portus/releases/tag/v0.2.4".into(),
            published_at: None,
            asset: Some(ReleaseAsset {
                name: "Portus-v0.2.4-macos-arm64.dmg".into(),
                download_url: direct_url.into(),
                size: 100,
                sha256: Some("a".repeat(64)),
                mirror_urls: Vec::new(),
            }),
        };

        apply_mirror_routes(&mut release, None, true);
        let default_candidates = build_download_candidates(release.asset.as_ref().unwrap());
        assert_eq!(
            default_candidates,
            vec![
                format!("https://ghfast.top/{direct_url}"),
                format!("https://gh-proxy.com/{direct_url}"),
                direct_url.to_owned(),
            ]
        );

        let mut custom_release = ReleaseInfo {
            asset: Some(ReleaseAsset {
                name: "Portus-v0.2.4-macos-arm64.dmg".into(),
                download_url: direct_url.into(),
                size: 100,
                sha256: Some("a".repeat(64)),
                mirror_urls: Vec::new(),
            }),
            ..release.clone()
        };
        apply_mirror_routes(&mut custom_release, Some("https://gh-proxy.com"), true);
        assert_eq!(
            build_download_candidates(custom_release.asset.as_ref().unwrap()),
            vec![
                format!("https://gh-proxy.com/{direct_url}"),
                format!("https://ghfast.top/{direct_url}"),
                direct_url.to_owned(),
            ]
        );

        let mut direct_release = ReleaseInfo {
            asset: Some(ReleaseAsset {
                name: "Portus-v0.2.4-macos-arm64.dmg".into(),
                download_url: direct_url.into(),
                size: 100,
                sha256: Some("a".repeat(64)),
                mirror_urls: Vec::new(),
            }),
            ..release
        };
        apply_mirror_routes(&mut direct_release, None, false);
        assert_eq!(
            build_download_candidates(direct_release.asset.as_ref().unwrap()),
            vec![direct_url.to_owned()]
        );
    }

    #[test]
    fn verifies_downloaded_file_sha256() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("payload.bin");
        fs::write(&file_path, b"portus-release-check").unwrap();
        let expected = hex::encode(Sha256::digest(b"portus-release-check"));
        assert!(verify_file_sha256(&file_path, &expected).is_ok());
        assert!(verify_file_sha256(&file_path, &"0".repeat(64)).is_err());
    }

    #[test]
    fn detects_app_bundle_from_exe_path() {
        let bundled = Path::new("/Applications/Portus.app/Contents/MacOS/portus");
        assert_eq!(
            app_bundle_from_exe(bundled),
            Some(PathBuf::from("/Applications/Portus.app"))
        );
        let dev = Path::new("/Users/dev/portus/target/debug/Portus");
        assert_eq!(app_bundle_from_exe(dev), None);
    }

    #[test]
    fn formats_byte_sizes() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(15 * 1024 * 1024), "15.0 MB");
    }

    #[test]
    fn recheck_upgrades_pending_older_release_and_cleans_stale_staging() {
        fn sample_release(tag: &str, with_asset: bool) -> ReleaseInfo {
            let ver = tag.trim_start_matches('v').to_owned();
            ReleaseInfo {
                tag_name: tag.to_owned(),
                version: ver,
                name: format!("Portus {tag}"),
                notes: String::new(),
                html_url: format!("https://github.com/tyuan511/Portus/releases/tag/{tag}"),
                published_at: None,
                asset: with_asset.then(|| ReleaseAsset {
                    name: format!("Portus-{tag}-macos-arm64.dmg"),
                    download_url: format!(
                        "https://github.com/tyuan511/Portus/releases/download/{tag}/Portus-{tag}-macos-arm64.dmg"
                    ),
                    size: 100,
                    sha256: Some("a".repeat(64)),
                    mirror_urls: Vec::new(),
                }),
            }
        }

        let current = Version::parse("0.4.1").unwrap();
        let v050 = sample_release("v0.5.0", true);
        let v060 = sample_release("v0.6.0", true);
        let staging_old = PathBuf::from("/tmp/portus-stale-050");

        // Silent check over Available(v0.5.0) upgrades to Available(v0.6.0).
        match resolve_check_result(
            &UpdateStatus::Available(v050.clone()),
            &current,
            Ok(Some(v060.clone())),
            true,
        ) {
            CheckTransition::Update {
                next: UpdateStatus::Available(r),
                event: UpdateUiEvent::UpdateFound { release, silent: true },
                cleanup_staging: None,
            } => {
                assert_eq!(r.tag_name, "v0.6.0");
                assert_eq!(release.tag_name, "v0.6.0");
            }
            other => panic!("unexpected transition: {other:?}"),
        }

        // Silent check over ReadyToRestart(v0.5.0) upgrades to v0.6.0 and schedules cleanup.
        let staged = UpdateStatus::ReadyToRestart {
            release: v050.clone(),
            staged_app: staging_old.join("Portus.app"),
            target_app: PathBuf::from("/Applications/Portus.app"),
            staging_root: staging_old.clone(),
        };
        match resolve_check_result(&staged, &current, Ok(Some(v060.clone())), true) {
            CheckTransition::Update {
                next: UpdateStatus::Available(r),
                cleanup_staging,
                ..
            } => {
                assert_eq!(r.tag_name, "v0.6.0");
                assert_eq!(cleanup_staging, Some(staging_old.clone()));
            }
            other => panic!("unexpected transition: {other:?}"),
        }

        // Silent check finding the same version keeps the staged ReadyToRestart installer intact.
        let staged_060 = UpdateStatus::ReadyToRestart {
            release: v060.clone(),
            staged_app: PathBuf::from("/tmp/s/Portus.app"),
            target_app: PathBuf::from("/Applications/Portus.app"),
            staging_root: PathBuf::from("/tmp/s"),
        };
        match resolve_check_result(&staged_060, &current, Ok(Some(v060.clone())), true) {
            CheckTransition::KeepExisting { event: None } => {}
            other => panic!("unexpected transition: {other:?}"),
        }

        // Network error during re-check preserves existing Available(v0.5.0).
        match resolve_check_result(
            &UpdateStatus::Available(v050.clone()),
            &current,
            Err("timeout".into()),
            true,
        ) {
            CheckTransition::KeepExisting {
                event: Some(UpdateUiEvent::CheckFailed { silent: true, .. }),
            } => {}
            other => panic!("unexpected transition: {other:?}"),
        }

        // Advisory mirror-only Available(v0.5.0) upgrades when official verified asset arrives.
        let v050_mirror = sample_release("v0.5.0", false);
        match resolve_check_result(
            &UpdateStatus::Available(v050_mirror),
            &current,
            Ok(Some(v050)),
            true,
        ) {
            CheckTransition::Update {
                next: UpdateStatus::Available(r),
                ..
            } => assert!(r.asset.is_some()),
            other => panic!("unexpected transition: {other:?}"),
        }
    }
}
