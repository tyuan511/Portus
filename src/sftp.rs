use std::sync::Arc;
use std::time::Duration;
use std::{io, path::PathBuf};

use async_channel::Sender;
use russh::{Disconnect, client};
use russh_sftp::client::SftpSession;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc};

use crate::settings::HostProfile;
use crate::ssh::{
    ClientHandler, SshControl, SshPrompt, SshUiEvent, connect_target, open_sftp_session, runtime,
};

const SFTP_TRANSFER_BUFFER_SIZE: usize = 256 * 1024;
const SFTP_MAX_CONCURRENT_TRANSFERS: usize = 4;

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
    Status(String),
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

#[derive(Clone)]
pub struct SftpClient {
    tx: mpsc::UnboundedSender<SftpRequest>,
}

impl SftpClient {
    pub fn spawn(
        host: HostProfile,
        all_hosts: Vec<HostProfile>,
        reusable: Option<SshControl>,
        events: Sender<SftpEvent>,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        runtime().spawn(async move {
            run_sftp(host, all_hosts, reusable, events, rx).await;
        });
        Self { tx }
    }

    pub fn send(&self, req: SftpRequest) {
        let _ = self.tx.send(req);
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

async fn read_remote_dir(sftp: &SftpSession, path: &str) -> Result<Vec<FileEntry>, String> {
    let dir = sftp.read_dir(path).await.map_err(|e| e.to_string())?;
    let mut entries: Vec<FileEntry> = dir
        .filter_map(|entry| {
            let name = entry.file_name();
            if name == "." || name == ".." {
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

async fn upload_files(
    sftp: Arc<SftpSession>,
    semaphore: Arc<Semaphore>,
    events: Sender<SftpEvent>,
    local_paths: Vec<PathBuf>,
    remote_dir: String,
) {
    let mut handles = Vec::with_capacity(local_paths.len());
    for local in local_paths {
        let sftp = Arc::clone(&sftp);
        let sem = Arc::clone(&semaphore);
        let events = events.clone();
        let remote_dir = remote_dir.clone();
        handles.push(tokio::spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return false;
            };
            let name = local
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let remote = join_remote_path(&remote_dir, &name);
            let mut touched = false;
            let result = async {
                let mut src = tokio::fs::File::open(&local)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut dst = sftp.create(&remote).await.map_err(|e| e.to_string())?;
                touched = true;
                copy_sftp_file(&mut src, &mut dst)
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            let event = match result {
                Ok(()) => SftpEvent::Status(format!("Uploaded {name}")),
                Err(err) => SftpEvent::Error(format!("Upload {name} failed: {err}")),
            };
            let _ = events.send(event).await;
            touched
        }));
    }

    let mut needs_refresh = false;
    for handle in handles {
        if matches!(handle.await, Ok(true)) {
            needs_refresh = true;
        }
    }

    if needs_refresh && let Ok(entries) = read_remote_dir(&sftp, &remote_dir).await {
        let _ = events
            .send(SftpEvent::Refreshed {
                path: remote_dir,
                entries,
            })
            .await;
    }
}

enum SftpConnection {
    Shared(SshControl),
    Dedicated(client::Handle<ClientHandler>),
}

async fn connect_sftp(
    host: &HostProfile,
    all_hosts: &[HostProfile],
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

    let session = connect_target(host, all_hosts, &ssh_tx).await?;
    let sftp = open_sftp_session(&session).await?;
    Ok((sftp, SftpConnection::Dedicated(session)))
}

async fn run_sftp(
    host: HostProfile,
    all_hosts: Vec<HostProfile>,
    reusable: Option<SshControl>,
    events: Sender<SftpEvent>,
    mut rx: mpsc::UnboundedReceiver<SftpRequest>,
) {
    let (sftp, connection) = match connect_sftp(&host, &all_hosts, reusable, &events).await {
        Ok(connection) => connection,
        Err(err) => {
            let _ = events.send(SftpEvent::Error(err)).await;
            return;
        }
    };

    let sftp = Arc::new(sftp);
    let transfer_sem = Arc::new(Semaphore::new(SFTP_MAX_CONCURRENT_TRANSFERS));

    let home = sftp
        .canonicalize(".")
        .await
        .unwrap_or_else(|_| "/".to_owned());
    match read_remote_dir(&sftp, &home).await {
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
        let request = match &connection {
            SftpConnection::Shared(control) => tokio::select! {
                request = rx.recv() => request,
                _ = control.closed() => {
                    let _ = events.send(SftpEvent::Disconnected).await;
                    break;
                }
            },
            SftpConnection::Dedicated(_) => rx.recv().await,
        };
        let Some(req) = request else {
            break;
        };
        match req {
            SftpRequest::ListDir(path) => match read_remote_dir(&sftp, &path).await {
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
                // Run uploads in a background task so browsing/mkdir/close stay responsive.
                tokio::spawn(upload_files(
                    Arc::clone(&sftp),
                    Arc::clone(&transfer_sem),
                    events.clone(),
                    local_paths,
                    remote_dir,
                ));
            }
            SftpRequest::Download { remote, local } => {
                let sftp = Arc::clone(&sftp);
                let sem = Arc::clone(&transfer_sem);
                let events = events.clone();
                tokio::spawn(async move {
                    let Ok(_permit) = sem.acquire_owned().await else {
                        return;
                    };
                    let name = local
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let res: Result<(), String> = async {
                        let mut src = sftp.open(&remote).await.map_err(|e| e.to_string())?;
                        let mut dst = tokio::fs::File::create(&local)
                            .await
                            .map_err(|e| e.to_string())?;
                        copy_sftp_file(&mut src, &mut dst)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(())
                    }
                    .await;
                    match res {
                        Ok(()) => {
                            let _ = events
                                .send(SftpEvent::Status(format!("Downloaded {name}")))
                                .await;
                        }
                        Err(err) => {
                            let _ = events
                                .send(SftpEvent::Error(format!("Download {name} failed: {err}")))
                                .await;
                        }
                    }
                });
            }
            SftpRequest::Mkdir(path) => match sftp.create_dir(&path).await {
                Ok(()) => {
                    let parent = parent_remote_path(&path);
                    if let Ok(entries) = read_remote_dir(&sftp, &parent).await {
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
                        if let Ok(entries) = read_remote_dir(&sftp, &parent).await {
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
