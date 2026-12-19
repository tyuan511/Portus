use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use super::SavedSession;

pub(crate) enum SessionWriter {
    Background {
        pending: Arc<Mutex<Option<SavedSession>>>,
        wake: mpsc::SyncSender<()>,
        worker: JoinHandle<()>,
    },
    Synchronous(PathBuf),
}

impl SessionWriter {
    pub(crate) fn start(dir: PathBuf) -> Self {
        let pending = Arc::new(Mutex::new(None::<SavedSession>));
        let (wake, updates) = mpsc::sync_channel(1);
        let queued = Arc::clone(&pending);
        let worker_dir = dir.clone();
        let worker = thread::Builder::new()
            .name("portus-session-writer".into())
            .spawn(move || {
                let mut saved = None;
                while updates.recv().is_ok() {
                    let next = queued.lock().unwrap().take();
                    if let Some(next) = next
                        && saved.as_ref() != Some(&next)
                    {
                        match next.save_to_dir(&worker_dir) {
                            Ok(()) => saved = Some(next),
                            Err(error) => eprintln!("Could not save the session. {error}"),
                        }
                    }
                }
            });
        match worker {
            Ok(worker) => Self::Background {
                pending,
                wake,
                worker,
            },
            Err(error) => {
                eprintln!("Could not start the session writer. {error}");
                Self::Synchronous(dir)
            }
        }
    }

    pub(crate) fn queue(&self, session: SavedSession) {
        match self {
            Self::Background { pending, wake, .. } => {
                *pending.lock().unwrap() = Some(session);
                // A queued signal also covers snapshots that replace the pending one.
                let _ = wake.try_send(());
            }
            Self::Synchronous(dir) => {
                if let Err(error) = session.save_to_dir(dir) {
                    eprintln!("Could not save the session. {error}");
                }
            }
        }
    }

    pub(crate) fn finish(self, session: SavedSession) {
        self.queue(session);
        if let Self::Background { wake, worker, .. } = self {
            drop(wake);
            if worker.join().is_err() {
                eprintln!("The session writer stopped unexpectedly.");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{SavedPane, SavedTab};

    #[test]
    fn shutdown_drains_the_latest_session_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let writer = SessionWriter::start(dir.path().to_owned());
        let tabs = vec![
            SavedTab::Terminal {
                panes: vec![
                    SavedPane::Local {
                        cwd: Some("/tmp/one".into()),
                    },
                    SavedPane::Local { cwd: None },
                ],
                active_pane: 1,
                layout: None,
                custom_title: None,
                pinned: false,
            };
            4
        ];
        for index in 0..256 {
            writer.queue(SavedSession {
                tabs: tabs.clone(),
                active: index % tabs.len(),
                in_vault: index % 2 == 0,
            });
        }
        let latest = SavedSession {
            tabs,
            active: 2,
            in_vault: true,
        };
        writer.finish(latest.clone());
        assert_eq!(SavedSession::load_from_dir(dir.path()), Some(latest));
    }
}
