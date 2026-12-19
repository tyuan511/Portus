use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::{io, time::Duration};

use async_channel::Sender;
use russh::{Disconnect, client};
use russh_sftp::client::SftpSession;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio::task::JoinSet;

use crate::settings::{HostProfile, Settings, SftpConflictPolicy};
use crate::ssh::{
    ClientHandler, SshControl, SshPrompt, SshRoute, SshUiEvent, connect_target_with_forwarding,
    open_sftp_session, runtime,
};

const SFTP_TRANSFER_BUFFER_SIZE: usize = 256 * 1024;

/// Per-connection behaviour snapshot taken from settings when a client spawns.
#[derive(Clone, Copy)]
pub struct SftpOptions {
    pub conflict: SftpConflictPolicy,
    pub show_hidden: bool,
    pub concurrency: usize,
}

impl SftpOptions {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            conflict: settings.sftp_conflict,
            show_hidden: settings.sftp_show_hidden,
            concurrency: usize::from(settings.sftp_concurrency.clamp(1, 16)),
        }
    }
}

/// Shared by every transfer of one client: the concurrency budget, the
/// overwrite policy, and the channel used to ask the UI about conflicts.
#[derive(Clone)]
struct Transfers {
    slots: Arc<Semaphore>,
    conflict: SftpConflictPolicy,
    show_hidden: bool,
    events: Sender<SftpEvent>,
}

impl Transfers {
    fn new(options: SftpOptions, events: Sender<SftpEvent>) -> Self {
        Self {
            slots: Arc::new(Semaphore::new(options.concurrency)),
            conflict: options.conflict,
            show_hidden: options.show_hidden,
            events,
        }
    }

    /// Resolves the policy for an existing `destination`. Dismissing the
    /// prompt or losing the UI counts as skipping the file.
    async fn may_overwrite(&self, destination: &str) -> bool {
        match self.conflict {
            SftpConflictPolicy::Overwrite => true,
            SftpConflictPolicy::Skip => false,
            SftpConflictPolicy::Ask => {
                let (reply, answer) = oneshot::channel();
                self.events
                    .send(SftpEvent::ConfirmOverwrite {
                        destination: destination.to_owned(),
                        reply,
                    })
                    .await
                    .is_ok()
                    && answer.await.unwrap_or(false)
            }
        }
    }
}
static TRANSFER_TARGETS: LazyLock<TransferTargets> = LazyLock::new(TransferTargets::default);

type TransferReports = Sender<Result<String, String>>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum TransferTarget {
    Remote {
        address: String,
        port: u16,
        path: String,
    },
    Local(PathBuf),
}

#[derive(Default)]
struct TransferTargets(Mutex<HashSet<TransferTarget>>);

impl TransferTargets {
    fn reserve(&self, target: TransferTarget) -> Result<TargetReservation<'_>, String> {
        if !self.0.lock().unwrap().insert(target.clone()) {
            return Err("Another transfer is already writing to the destination.".into());
        }
        Ok(TargetReservation {
            targets: self,
            target,
        })
    }
}

struct TargetReservation<'a> {
    targets: &'a TransferTargets,
    target: TransferTarget,
}

impl Drop for TargetReservation<'_> {
    fn drop(&mut self) {
        self.targets.0.lock().unwrap().remove(&self.target);
    }
}

async fn local_target_key(path: &Path) -> io::Result<PathBuf> {
    match tokio::fs::canonicalize(path).await {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let name = path.file_name().ok_or(error)?;
            let parent = path.parent().filter(|dir| !dir.as_os_str().is_empty());
            Ok(tokio::fs::canonicalize(parent.unwrap_or(Path::new(".")))
                .await?
                .join(name))
        }
        Err(error) => Err(error),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

impl FileEntry {
    pub fn sort(entries: &mut [Self]) {
        entries.sort_by_cached_key(|entry| (!entry.is_dir, entry.name.to_lowercase()));
    }
}

#[derive(Debug)]
pub enum SftpEvent {
    Connecting(String),
    Prompt(SshPrompt),
    Ready {
        path: String,
        entries: Vec<FileEntry>,
        shared: bool,
    },
    Listed {
        path: String,
        entries: Vec<FileEntry>,
    },
    Refreshed {
        path: String,
        entries: Vec<FileEntry>,
    },
    /// A transfer found an existing destination and the policy is `Ask`.
    /// Dropping `reply` without answering skips the file.
    ConfirmOverwrite {
        destination: String,
        reply: oneshot::Sender<bool>,
    },
    Error(String),
    Disconnected,
}

pub enum SftpRequest {
    ListDir(String),
    UploadFiles {
        local_paths: Vec<PathBuf>,
        remote_dir: String,
    },
    Download {
        remote: String,
        local: PathBuf,
    },
    Mkdir(String),
    Remove {
        path: String,
        is_dir: bool,
    },
    Close,
}

impl SftpRequest {
    fn is_transfer(&self) -> bool {
        matches!(self, Self::UploadFiles { .. } | Self::Download { .. })
    }
}

fn report_closed_transfer(request: &SftpRequest, reports: &TransferReports) {
    if request.is_transfer() {
        let _ = reports.try_send(Err(
            "File transfer could not start: SFTP connection closed.".into(),
        ));
    }
}

#[derive(Clone)]
pub struct SftpClient {
    tx: mpsc::UnboundedSender<SftpRequest>,
    reports: TransferReports,
}

impl SftpClient {
    pub fn spawn(
        host: HostProfile,
        route: SshRoute,
        reusable: Option<SshControl>,
        options: SftpOptions,
        events: Sender<SftpEvent>,
        reports: TransferReports,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let transfer_reports = reports.clone();
        runtime().spawn(async move {
            run_sftp(host, route, reusable, options, events, transfer_reports, rx).await;
        });
        Self { tx, reports }
    }

    pub fn send(&self, req: SftpRequest) {
        if let Err(error) = self.tx.send(req) {
            report_closed_transfer(&error.0, &self.reports);
        }
    }
}

pub fn join_remote_path(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", dir.trim_end_matches('/'))
    }
}

pub fn parent_remote_path(dir: &str) -> String {
    let trimmed = dir.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "/" {
        return "/".into();
    }
    match trimmed.rsplit_once('/') {
        Some(("", _)) => "/".into(),
        Some((parent, _)) => parent.to_owned(),
        None => "/".into(),
    }
}

/// `.` and `..` are never listed; dotfiles only when requested.
fn is_listed(name: &str, show_hidden: bool) -> bool {
    name != "." && name != ".." && (show_hidden || !name.starts_with('.'))
}

async fn read_remote_dir(
    sftp: &SftpSession,
    path: &str,
    show_hidden: bool,
) -> Result<Vec<FileEntry>, String> {
    let dir = sftp.read_dir(path).await.map_err(|e| e.to_string())?;
    let mut entries: Vec<FileEntry> = dir
        .filter_map(|entry| {
            let name = entry.file_name();
            if !is_listed(&name, show_hidden) {
                return None;
            }
            let meta = entry.metadata();
            let is_dir = meta.is_dir();
            let size = meta.size.unwrap_or(0);
            Some(FileEntry {
                path: join_remote_path(path, &name),
                name,
                is_dir,
                size,
            })
        })
        .collect();
    FileEntry::sort(&mut entries);
    Ok(entries)
}

async fn copy_sftp_file(
    source: &mut (impl AsyncRead + Unpin),
    destination: &mut (impl AsyncWrite + Unpin),
) -> io::Result<()> {
    let mut buffer = vec![0; SFTP_TRANSFER_BUFFER_SIZE];
    loop {
        let size = source.read(&mut buffer).await?;
        if size == 0 {
            // Waiting for another read does not require a remote fsync.
            return destination.flush().await;
        }
        destination.write_all(&buffer[..size]).await?;
    }
}

/// Returns `false` when the upload was skipped because the destination exists.
async fn upload_file(
    sftp: &SftpSession,
    endpoint: &(String, u16),
    local: &Path,
    remote_dir: &str,
    name: &str,
    transfers: &Transfers,
) -> Result<bool, String> {
    // Resolve existing destinations (including symlinks) and use the canonical
    // parent when the destination hasn't been created yet.
    let parent = sftp
        .canonicalize(remote_dir)
        .await
        .map_err(|e| e.to_string())?;
    let remote = join_remote_path(&parent, name);
    let path = sftp
        .canonicalize(&remote)
        .await
        .unwrap_or_else(|_| remote.clone());
    let _destination = TRANSFER_TARGETS.reserve(TransferTarget::Remote {
        address: endpoint.0.clone(),
        port: endpoint.1,
        path,
    })?;
    if sftp.metadata(&remote).await.is_ok() && !transfers.may_overwrite(&remote).await {
        return Ok(false);
    }
    // Acquire the slot only once any conflict prompt has been answered.
    let _slot = transfers
        .slots
        .acquire()
        .await
        .expect("transfer slots stay open");
    let mut src = tokio::fs::File::open(local)
        .await
        .map_err(|e| e.to_string())?;
    let mut dst = sftp.create(remote).await.map_err(|e| e.to_string())?;
    let result = copy_sftp_file(&mut src, &mut dst).await;
    // Wait for the remote file handle to close before releasing the destination
    // or allowing the transfer's SFTP channel to be torn down.
    let close = dst.shutdown().await;
    result.and(close).map_err(|e| e.to_string())?;
    Ok(true)
}

async fn upload_files(
    sftp: Arc<SftpSession>,
    endpoint: (String, u16),
    transfers: Transfers,
    reports: TransferReports,
    local_paths: Vec<PathBuf>,
    remote_dir: String,
) {
    let mut jobs = JoinSet::new();
    for local in local_paths {
        let sftp = Arc::clone(&sftp);
        let endpoint = endpoint.clone();
        let reports = reports.clone();
        let transfers = transfers.clone();
        let remote_dir = remote_dir.clone();
        jobs.spawn(async move {
            let name = local.file_name().unwrap_or_default().to_string_lossy();
            let result =
                upload_file(&sftp, &endpoint, &local, &remote_dir, &name, &transfers).await;
            let _ = reports.try_send(match result {
                Ok(true) => Ok(format!("Uploaded {name}")),
                Ok(false) => Ok(format!("Skipped {name}: already exists")),
                Err(err) => Err(format!("Upload {name} failed: {err}")),
            });
        });
    }
    drain_transfers(&mut jobs, &reports).await;

    if !transfers.events.is_closed()
        && let Ok(entries) = read_remote_dir(&sftp, &remote_dir, transfers.show_hidden).await
    {
        let _ = transfers.events.try_send(SftpEvent::Refreshed {
            path: remote_dir,
            entries,
        });
    }
}

/// Returns `false` when the download was skipped because the file exists.
async fn download_file(
    sftp: &SftpSession,
    remote: &str,
    local: &Path,
    transfers: &Transfers,
) -> Result<bool, String> {
    if tokio::fs::try_exists(local).await.unwrap_or(false)
        && !transfers
            .may_overwrite(&local.to_string_lossy())
            .await
    {
        return Ok(false);
    }
    let _slot = transfers
        .slots
        .acquire()
        .await
        .expect("transfer slots stay open");
    let path = local_target_key(local).await.map_err(|e| e.to_string())?;
    let _destination = TRANSFER_TARGETS.reserve(TransferTarget::Local(path))?;
    let mut src = sftp.open(remote).await.map_err(|e| e.to_string())?;
    let mut dst = tokio::fs::File::create(local)
        .await
        .map_err(|e| e.to_string())?;
    copy_sftp_file(&mut src, &mut dst)
        .await
        .map_err(|e| e.to_string())?;
    Ok(true)
}

fn report_join(result: Result<(), tokio::task::JoinError>, reports: &TransferReports) {
    if let Err(error) = result {
        let _ = reports.try_send(Err(format!("SFTP transfer stopped unexpectedly: {error}")));
    }
}

async fn drain_transfers(jobs: &mut JoinSet<()>, reports: &TransferReports) {
    while let Some(result) = jobs.join_next().await {
        report_join(result, reports);
    }
}

fn close_requests(requests: &mut mpsc::UnboundedReceiver<SftpRequest>, reports: &TransferReports) {
    requests.close();
    while let Ok(request) = requests.try_recv() {
        report_closed_transfer(&request, reports);
    }
}

async fn finish_requests(
    requests: &mut mpsc::UnboundedReceiver<SftpRequest>,
    transfers: &mut JoinSet<()>,
    reports: &TransferReports,
) {
    // Closing the drawer stops browsing, not the transfers it already accepted.
    close_requests(requests, reports);
    drain_transfers(transfers, reports).await;
}

enum SftpConnection {
    Shared(SshControl),
    Dedicated(client::Handle<ClientHandler>),
}

async fn connect_sftp(
    host: &HostProfile,
    route: &SshRoute,
    reusable: Option<SshControl>,
    events: &Sender<SftpEvent>,
) -> Result<(SftpSession, SftpConnection), String> {
    if let Some(control) = reusable
        && let Ok(Ok(Ok(sftp))) =
            tokio::time::timeout(Duration::from_secs(5), control.open_sftp()).await
    {
        return Ok((sftp, SftpConnection::Shared(control)));
    }

    let (ssh_tx, ssh_rx) = async_channel::unbounded::<SshUiEvent>();
    let bridge_events = events.clone();
    tokio::spawn(async move {
        while let Ok(ev) = ssh_rx.recv().await {
            match ev {
                SshUiEvent::Connecting(target) => {
                    let _ = bridge_events.send(SftpEvent::Connecting(target)).await;
                }
                SshUiEvent::Prompt(prompt) => {
                    let _ = bridge_events.send(SftpEvent::Prompt(prompt)).await;
                }
                SshUiEvent::Error(err) => {
                    let _ = bridge_events.send(SftpEvent::Error(err)).await;
                }
                SshUiEvent::Connected | SshUiEvent::Telemetry(_) => {}
            }
        }
    });

    let session = connect_target_with_forwarding(host, route, &ssh_tx, None).await?;
    let sftp = open_sftp_session(&session).await?;
    Ok((sftp, SftpConnection::Dedicated(session)))
}

async fn run_sftp(
    host: HostProfile,
    route: SshRoute,
    reusable: Option<SshControl>,
    options: SftpOptions,
    events: Sender<SftpEvent>,
    reports: TransferReports,
    mut rx: mpsc::UnboundedReceiver<SftpRequest>,
) {
    let (sftp, connection) = match connect_sftp(&host, &route, reusable, &events).await {
        Ok(connection) => connection,
        Err(err) => {
            let _ = events.send(SftpEvent::Error(err)).await;
            close_requests(&mut rx, &reports);
            return;
        }
    };

    let sftp = Arc::new(sftp);
    let endpoint = (
        host.address.trim_end_matches('.').to_ascii_lowercase(),
        host.port,
    );
    let transfers = Transfers::new(options, events.clone());
    let show_hidden = options.show_hidden;
    let mut tasks = JoinSet::new();

    let home = sftp
        .canonicalize(".")
        .await
        .unwrap_or_else(|_| "/".to_owned());
    match read_remote_dir(&sftp, &home, show_hidden).await {
        Ok(entries) => {
            let _ = events
                .send(SftpEvent::Ready {
                    path: home,
                    entries,
                    shared: matches!(&connection, SftpConnection::Shared(_)),
                })
                .await;
        }
        Err(err) => {
            let _ = events.send(SftpEvent::Error(err)).await;
        }
    }

    loop {
        let disconnected = async {
            match &connection {
                SftpConnection::Shared(control) => control.closed().await,
                SftpConnection::Dedicated(_) => std::future::pending().await,
            }
        };
        let request = tokio::select! {
            request = rx.recv() => request,
            _ = disconnected => {
                let _ = events.try_send(SftpEvent::Disconnected);
                break;
            }
            Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                report_join(result, &reports);
                continue;
            }
        };
        let Some(req) = request else {
            break;
        };
        match req {
            SftpRequest::ListDir(path) => match read_remote_dir(&sftp, &path, show_hidden).await {
                Ok(entries) => {
                    let _ = events.send(SftpEvent::Listed { path, entries }).await;
                }
                Err(err) => {
                    let _ = events.send(SftpEvent::Error(err)).await;
                }
            },
            SftpRequest::UploadFiles {
                local_paths,
                remote_dir,
            } => {
                tasks.spawn(upload_files(
                    Arc::clone(&sftp),
                    endpoint.clone(),
                    transfers.clone(),
                    reports.clone(),
                    local_paths,
                    remote_dir,
                ));
            }
            SftpRequest::Download { remote, local } => {
                let sftp = Arc::clone(&sftp);
                let reports = reports.clone();
                let transfers = transfers.clone();
                tasks.spawn(async move {
                    let name = local.file_name().unwrap_or_default().to_string_lossy();
                    let _ = reports.try_send(match download_file(&sftp, &remote, &local, &transfers).await {
                        Ok(true) => Ok(format!("Downloaded {name}")),
                        Ok(false) => Ok(format!("Skipped {name}: already exists")),
                        Err(err) => Err(format!("Download {name} failed: {err}")),
                    });
                });
            }
            SftpRequest::Mkdir(path) => match sftp.create_dir(&path).await {
                Ok(()) => {
                    let parent = parent_remote_path(&path);
                    if let Ok(entries) = read_remote_dir(&sftp, &parent, show_hidden).await {
                        let _ = events
                            .send(SftpEvent::Listed {
                                path: parent,
                                entries,
                            })
                            .await;
                    }
                }
                Err(err) => {
                    let _ = events.send(SftpEvent::Error(err.to_string())).await;
                }
            },
            SftpRequest::Remove { path, is_dir } => {
                let res = if is_dir {
                    sftp.remove_dir(&path).await
                } else {
                    sftp.remove_file(&path).await
                };
                match res {
                    Ok(()) => {
                        let parent = parent_remote_path(&path);
                        if let Ok(entries) = read_remote_dir(&sftp, &parent, show_hidden).await {
                            let _ = events
                                .send(SftpEvent::Listed {
                                    path: parent,
                                    entries,
                                })
                                .await;
                        }
                    }
                    Err(err) => {
                        let _ = events.send(SftpEvent::Error(err.to_string())).await;
                    }
                }
            }
            SftpRequest::Close => break,
        }
    }

    finish_requests(&mut rx, &mut tasks, &reports).await;
    let _ = sftp.close().await;
    if let SftpConnection::Dedicated(session) = connection {
        let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::{Future, poll_fn};
    use std::pin::pin;
    use std::task::Poll;
    use tokio::io::{BufWriter, duplex};

    #[test]
    fn joins_and_walks_remote_paths() {
        assert_eq!(join_remote_path("/", "etc"), "/etc");
        assert_eq!(join_remote_path("/var/log/", "syslog"), "/var/log/syslog");
        assert_eq!(parent_remote_path("/var/log/syslog"), "/var/log");
        assert_eq!(parent_remote_path("/var"), "/");
        assert_eq!(parent_remote_path("/"), "/");
    }

    #[test]
    fn hidden_files_are_listed_only_on_request() {
        let names = [".", "..", ".env", ".config", "app.log"];
        let visible: Vec<_> = names
            .iter()
            .filter(|name| is_listed(name, false))
            .copied()
            .collect();
        assert_eq!(visible, ["app.log"]);
        let all: Vec<_> = names
            .iter()
            .filter(|name| is_listed(name, true))
            .copied()
            .collect();
        assert_eq!(all, [".env", ".config", "app.log"]);
    }

    #[test]
    fn conflict_policy_asks_the_ui_only_when_configured() {
        runtime().block_on(async {
            let options = SftpOptions::from_settings(&Settings {
                sftp_concurrency: 0,
                sftp_show_hidden: false,
                ..Settings::default()
            });
            assert_eq!(options.concurrency, 1, "at least one transfer slot");
            assert!(!options.show_hidden);

            for (policy, answer, expected) in [
                (SftpConflictPolicy::Overwrite, None, true),
                (SftpConflictPolicy::Skip, None, false),
                (SftpConflictPolicy::Ask, Some(true), true),
                (SftpConflictPolicy::Ask, Some(false), false),
                // Dismissing the prompt (dropping the reply) skips the file.
                (SftpConflictPolicy::Ask, None, false),
            ] {
                let (events, event_rx) = async_channel::unbounded();
                let ui = tokio::spawn(async move {
                    let mut prompts = 0;
                    while let Ok(SftpEvent::ConfirmOverwrite {
                        destination,
                        reply,
                    }) = event_rx.recv().await
                    {
                        assert_eq!(destination, "/srv/app.log");
                        prompts += 1;
                        if let Some(answer) = answer {
                            let _ = reply.send(answer);
                        }
                    }
                    prompts
                });
                let transfers = Transfers::new(
                    SftpOptions {
                        conflict: policy,
                        ..options
                    },
                    events.clone(),
                );
                assert_eq!(
                    transfers.may_overwrite("/srv/app.log").await,
                    expected,
                    "{policy:?}"
                );
                drop(transfers);
                drop(events);
                assert_eq!(
                    ui.await.unwrap(),
                    usize::from(policy == SftpConflictPolicy::Ask)
                );
            }
        });
    }

    #[test]
    fn concurrent_transfers_cannot_reserve_the_same_destination() {
        runtime().block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let targets = TransferTargets::default();
            let local = dir.path().join("file");
            let alias = dir.path().join(".").join("file");
            let key = TransferTarget::Local(local_target_key(&local).await.unwrap());
            let writing = targets.reserve(key.clone()).unwrap();
            assert!(
                targets
                    .reserve(TransferTarget::Local(
                        local_target_key(&alias).await.unwrap()
                    ))
                    .is_err()
            );
            let other =
                TransferTarget::Local(local_target_key(&dir.path().join("other")).await.unwrap());
            assert!(targets.reserve(other).is_ok());
            std::fs::write(&local, b"started").unwrap();
            assert!(
                targets
                    .reserve(TransferTarget::Local(
                        local_target_key(&local).await.unwrap()
                    ))
                    .is_err()
            );
            drop(writing);
            assert!(targets.reserve(key).is_ok());

            let remote = TransferTarget::Remote {
                address: "host.example".into(),
                port: 22,
                path: "/uploads/file".into(),
            };
            let uploading = targets.reserve(remote.clone()).unwrap();
            assert!(targets.reserve(remote.clone()).is_err());
            drop(uploading);
            assert!(targets.reserve(remote).is_ok());
        });
    }

    #[test]
    fn closing_request_stream_waits_for_active_transfers_and_reports_results() {
        runtime().block_on(async {
            let (tx, mut rx) = mpsc::unbounded_channel();
            let (reports, results) = async_channel::unbounded();
            // A request from a file picker completing after Close must not be
            // silently discarded, even while a prior transfer is draining.
            tx.send(SftpRequest::Download {
                remote: "/already-closing".into(),
                local: "file".into(),
            })
            .unwrap();
            let (complete, let_finish) = tokio::sync::oneshot::channel();
            let mut jobs = JoinSet::new();
            let transfer_reports = reports.clone();
            jobs.spawn(async move {
                let_finish.await.unwrap();
                transfer_reports
                    .try_send(Ok("transfer finished".into()))
                    .unwrap();
            });
            let mut close = pin!(finish_requests(&mut rx, &mut jobs, &reports));
            let waiting = poll_fn(|cx| Poll::Ready(close.as_mut().poll(cx))).await;
            assert!(waiting.is_pending());
            assert!(tx.is_closed());
            assert!(results.try_recv().unwrap().is_err());
            complete.send(()).unwrap();
            close.await;
            assert_eq!(results.try_recv().unwrap(), Ok("transfer finished".into()));
        });
    }

    #[test]
    fn file_transfer_flushes_after_eof() {
        runtime().block_on(async {
            let (mut producer, mut source) = duplex(32);
            let (writer, mut consumer) = duplex(32);
            let mut destination = BufWriter::with_capacity(32, writer);

            producer.write_all(b"hello ").await.unwrap();
            let mut transfer = pin!(copy_sftp_file(&mut source, &mut destination));
            let stalled = poll_fn(|cx| Poll::Ready(transfer.as_mut().poll(cx))).await;
            assert!(stalled.is_pending());
            {
                let mut probe = [0];
                let mut read = pin!(consumer.read(&mut probe));
                let unread = poll_fn(|cx| Poll::Ready(read.as_mut().poll(cx))).await;
                assert!(unread.is_pending());
            }

            producer.write_all(b"world").await.unwrap();
            drop(producer);
            transfer.await.unwrap();

            let mut result = [0; 11];
            consumer.read_exact(&mut result).await.unwrap();
            assert_eq!(&result, b"hello world");
        });
    }
}
