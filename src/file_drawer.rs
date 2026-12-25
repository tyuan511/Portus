use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use gpui_kit::{
    AppContext as _, ClickEvent, Context, Entity, EventEmitter, ExternalPaths, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    div, px, rgb, transparent_black, uniform_list,
};

use crate::file_icons::classify_file;
use crate::icons::Icon;
use crate::settings::{HostProfile, SettingsStore};
use crate::sftp::{
    FileEntry, SftpClient, SftpEvent, SftpOptions, SftpRequest, TransferDirection,
    TransferProgress, join_remote_path, parent_remote_path,
};
use crate::ssh::{SshControl, SshRoute};
use crate::terminal::TerminalSession;
use crate::theme::Colors;

const MAX_DIFF_LINES: usize = 180;
const MAX_DIFF_BYTES: u64 = 64 * 1024;
const GIT_STATUS_ARGS: &[&str] = &["status", "--porcelain=v1", "-b"];

pub enum FileDrawerEvent {
    InsertPath(String),
}

impl EventEmitter<FileDrawerEvent> for FileDrawer {}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum DrawerTab {
    #[default]
    Files,
    Changes,
}

#[derive(Clone)]
enum Mode {
    Local {
        root: PathBuf,
    },
    Remote {
        host: HostProfile,
        root: String,
    },
}

#[derive(Clone, Debug)]
struct GitChangeItem {
    status: String,
    path: String,
}

type GitStatus = (Option<String>, Vec<GitChangeItem>);

pub struct FileDrawer {
    store: Entity<SettingsStore>,
    tab: DrawerTab,
    mode: Mode,
    ssh_session: Option<Entity<TerminalSession>>,
    sftp_control: Option<SshControl>,
    client: Option<SftpClient>,
    sftp_events: Option<Task<()>>,
    connected: bool,
    entries: Vec<FileEntry>,
    local_scan_seq: u64,
    selected_path: Option<String>,
    filter_input: Entity<InputState>,
    filter_query: String,
    mkdir_input: Entity<InputState>,
    mkdir_open: bool,
    rename_target: Option<String>,
    rename_input: Entity<InputState>,
    chmod_target: Option<String>,
    chmod_input: Entity<InputState>,
    transfers: HashMap<u64, TransferProgress>,
    pending_uploads: Vec<PathBuf>,
    edit_watchers: HashMap<String, Task<()>>,
    prompt_sub: Option<Subscription>,
    git_branch: Option<String>,
    git_changes: Vec<GitChangeItem>,
    git_loading: bool,
    git_error: Option<String>,
    git_seq: u64,
    selected_diff_file: Option<String>,
    diff_content: String,
    diff_loading: bool,
    diff_seq: u64,
    _filter_events: Subscription,
    _mkdir_events: Subscription,
    _rename_events: Subscription,
    _chmod_events: Subscription,
    _updates: Subscription,
}

impl FileDrawer {
    pub fn new(store: Entity<SettingsStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let language = store.read(cx).current.language;
        let root = std::env::current_dir()
            .ok()
            .filter(|p| p.parent().is_some())
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(language.text("Filter files…", "过滤文件…"))
        });
        let filter_events = cx.subscribe(&filter_input, |this, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter_query = input.read(cx).value().trim().to_lowercase();
                cx.notify();
            }
        });
        let mkdir_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(language.text("New folder…", "新建文件夹…"))
        });
        let mkdir_events = cx.subscribe_in(&mkdir_input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.create_folder(window, cx);
            }
        });
        let rename_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(language.text("New name…", "新名称…"))
        });
        let rename_events = cx.subscribe_in(&rename_input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_rename(window, cx);
            }
        });
        let chmod_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(language.text("Octal mode, e.g. 644 or 755", "八进制权限，如 644 或 755"))
        });
        let chmod_events = cx.subscribe_in(&chmod_input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_chmod(window, cx);
            }
        });
        let updates = cx.observe(&store, |_, _, cx| cx.notify());
        let mut drawer = Self {
            store,
            tab: DrawerTab::Files,
            mode: Mode::Local { root },
            ssh_session: None,
            sftp_control: None,
            client: None,
            sftp_events: None,
            connected: true,
            entries: Vec::new(),
            local_scan_seq: 0,
            selected_path: None,
            filter_input,
            filter_query: String::new(),
            mkdir_input,
            mkdir_open: false,
            rename_target: None,
            rename_input,
            chmod_target: None,
            chmod_input,
            transfers: HashMap::new(),
            pending_uploads: Vec::new(),
            edit_watchers: HashMap::new(),
            prompt_sub: None,
            git_branch: None,
            git_changes: Vec::new(),
            git_loading: false,
            git_error: None,
            git_seq: 0,
            selected_diff_file: None,
            diff_content: String::new(),
            diff_loading: false,
            diff_seq: 0,
            _filter_events: filter_events,
            _mkdir_events: mkdir_events,
            _rename_events: rename_events,
            _chmod_events: chmod_events,
            _updates: updates,
        };
        drawer.reload_local(cx);
        drawer
    }

    fn reload_local(&mut self, cx: &mut Context<Self>) {
        let Mode::Local { root } = &self.mode else {
            return;
        };
        self.local_scan_seq = self.local_scan_seq.wrapping_add(1);
        let seq = self.local_scan_seq;
        let dir = root.clone();
        let bg = cx.background_executor().spawn(async move { collect_local_dir(&dir) });
        cx.spawn(async move |view, cx| {
            let items = bg.await;
            let _ = view.update(cx, |this, cx| {
                if this.local_scan_seq == seq {
                    this.entries = items;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn sync_target(
        &mut self,
        host: Option<&HostProfile>,
        cwd: Option<&str>,
        ssh_session: Option<Entity<TerminalSession>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reusable = ssh_session
            .as_ref()
            .and_then(|terminal| terminal.read(cx).connected_ssh_control());
        let same_connection = self.sftp_control.as_ref().is_none_or(|previous| {
            reusable
                .as_ref()
                .is_some_and(|current| previous.same_session(current))
        });
        self.ssh_session = ssh_session;
        match (host, &mut self.mode) {
            (Some(target), Mode::Remote { host: current, root })
                if current == target && same_connection && self.client.is_some() =>
            {
                if let Some(dir) = cwd.filter(|d| !d.is_empty() && *d != root.as_str()) {
                    *root = dir.to_owned();
                    if self.connected
                        && let Some(client) = &self.client
                    {
                        client.send(SftpRequest::ListDir(root.clone()));
                    }
                    if self.tab == DrawerTab::Changes {
                        self.refresh_git_changes(cx);
                    }
                    cx.notify();
                }
                return;
            }
            (None, Mode::Local { root }) => {
                let mut needs_reload = self.entries.is_empty();
                if let Some(dir) = cwd
                    .map(PathBuf::from)
                    .filter(|p| p.is_dir() && p != root)
                {
                    *root = dir;
                    needs_reload = true;
                }
                if needs_reload {
                    self.reload_local(cx);
                    if self.tab == DrawerTab::Changes {
                        self.refresh_git_changes(cx);
                    }
                    cx.notify();
                }
                return;
            }
            _ => {}
        }

        self.shutdown_sftp();
        self.local_scan_seq = self.local_scan_seq.wrapping_add(1);
        self.entries.clear();
        self.selected_path = None;
        self.mkdir_open = false;
        self.git_seq = self.git_seq.wrapping_add(1);
        self.git_branch = None;
        self.git_changes.clear();
        self.git_loading = false;
        self.git_error = None;
        self.diff_seq = self.diff_seq.wrapping_add(1);
        self.selected_diff_file = None;
        self.diff_content.clear();
        self.diff_loading = false;

        if let Some(host) = host {
            let initial_root = cwd
                .filter(|d| !d.is_empty())
                .unwrap_or("/")
                .to_owned();
            self.mode = Mode::Remote {
                host: host.clone(),
                root: initial_root,
            };
            self.connected = false;
            self.connect_sftp(host.clone(), reusable, window, cx);
        } else {
            let root = cwd
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
                .or_else(|| {
                    std::env::current_dir()
                        .ok()
                        .filter(|p| p.parent().is_some())
                })
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| PathBuf::from("/"));
            self.mode = Mode::Local { root };
            self.connected = true;
            self.reload_local(cx);
            if self.tab == DrawerTab::Changes {
                self.refresh_git_changes(cx);
            }
            cx.notify();
        }
    }

    pub fn focus_path(&mut self, raw_path: &str, cx: &mut Context<Self>) {
        self.tab = DrawerTab::Files;
        let path = Path::new(raw_path);
        match &mut self.mode {
            Mode::Local { root } => {
                if path.is_dir() {
                    *root = path.to_path_buf();
                    self.selected_path = None;
                    self.reload_local(cx);
                } else if let Some(parent) = path.parent().filter(|p| p.is_dir()) {
                    *root = parent.to_path_buf();
                    self.selected_path = Some(raw_path.to_owned());
                    self.reload_local(cx);
                }
            }
            Mode::Remote { root, .. } => {
                let target_dir = if raw_path.ends_with('/') {
                    raw_path.to_owned()
                } else {
                    parent_remote_path(raw_path)
                };
                *root = target_dir.clone();
                self.selected_path = Some(raw_path.to_owned());
                if let Some(client) = &self.client {
                    client.send(SftpRequest::ListDir(target_dir));
                }
            }
        }
        cx.notify();
    }

    pub fn shutdown_sftp(&mut self) {
        self.sftp_events = None;
        self.sftp_control = None;
        self.prompt_sub = None;
        self.transfers.clear();
        self.pending_uploads.clear();
        self.edit_watchers.clear();
        self.rename_target = None;
        self.chmod_target = None;
        if let Some(client) = self.client.take() {
            client.send(SftpRequest::Close);
        }
    }

    /// Releases SFTP connections, strong terminal references, and cached file/diff
    /// buffers when the Files drawer is closed without triggering a new local scan.
    pub fn close_and_release(&mut self) {
        self.shutdown_sftp();
        self.ssh_session = None;
        self.connected = false;
        self.local_scan_seq = self.local_scan_seq.wrapping_add(1);
        self.git_seq = self.git_seq.wrapping_add(1);
        self.diff_seq = self.diff_seq.wrapping_add(1);
        self.entries.clear();
        self.entries.shrink_to_fit();
        self.git_changes.clear();
        self.git_changes.shrink_to_fit();
        self.diff_content.clear();
        self.diff_content.shrink_to_fit();
        self.selected_path = None;
        self.selected_diff_file = None;
        self.git_branch = None;
        self.git_loading = false;
        self.git_error = None;
    }

    fn connect_sftp(
        &mut self,
        host: HostProfile,
        reusable: Option<SshControl>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = self.store.read(cx).current.language;
        crate::notify::info(
            format!(
                "{} {}…",
                language.text("Connecting", "正在连接"),
                host.endpoint()
            ),
            window,
            cx,
        );
        let (resolved, route, options) = {
            let saved = &self.store.read(cx).current;
            let (resolved, route) = SshRoute::prepare(&host, saved);
            (resolved, route, SftpOptions::from_settings(saved))
        };
        let (tx, rx) = async_channel::unbounded::<SftpEvent>();
        let (report_tx, report_rx) = async_channel::unbounded::<Result<String, String>>();
        self.sftp_control.clone_from(&reusable);
        let client = SftpClient::spawn(resolved, route, reusable, options, tx, report_tx);
        self.client = Some(client);

        // Keep completion toasts alive independently of the drawer and its
        // connection-specific listing task. This ends when the client and
        // its outstanding transfers release their report senders.
        cx.spawn_in(window, async move |_, cx| {
            while let Ok(report) = report_rx.recv().await {
                if cx
                    .update(|window, cx| match report {
                        Ok(message) => crate::notify::success(message, window, cx),
                        Err(error) => crate::notify::error(error, window, cx),
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        self.sftp_events = Some(cx.spawn_in(window, async move |view, cx| {
            while let Ok(ev) = rx.recv().await {
                let keep = cx.update(|window, cx| {
                    view.update(cx, |this, cx| this.handle_sftp_event(ev, window, cx))
                        .is_ok()
                });
                if !keep.unwrap_or(false) {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn handle_sftp_event(
        &mut self,
        event: SftpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language = self.store.read(cx).current.language;
        match event {
            SftpEvent::Connecting(target) => {
                if !self.connected {
                    crate::notify::info(target, window, cx);
                }
            }
            SftpEvent::Prompt(prompt) => {
                self.prompt_sub = crate::notify::push_ssh_prompt(prompt, language, window, cx);
            }
            SftpEvent::Ready {
                path,
                entries,
                shared,
            } => {
                self.connected = true;
                if !shared {
                    self.sftp_control = None;
                }
                self.prompt_sub = None;
                self.selected_path = None;
                if let Mode::Remote { root, .. } = &mut self.mode {
                    *root = path.clone();
                }
                self.entries = entries;
                if !self.pending_uploads.is_empty()
                    && let Some(client) = &self.client
                {
                    let queued = std::mem::take(&mut self.pending_uploads);
                    client.send(SftpRequest::UploadFiles {
                        local_paths: queued,
                        remote_dir: path,
                    });
                }
            }
            SftpEvent::Listed { path, entries } => {
                self.selected_path = None;
                if let Mode::Remote { root, .. } = &mut self.mode {
                    *root = path.clone();
                }
                self.entries = entries;
                if !self.pending_uploads.is_empty()
                    && let Some(client) = &self.client
                {
                    let queued = std::mem::take(&mut self.pending_uploads);
                    client.send(SftpRequest::UploadFiles {
                        local_paths: queued,
                        remote_dir: path,
                    });
                }
            }
            SftpEvent::Refreshed { path, entries } => {
                if !matches!(&self.mode, Mode::Remote { root, .. } if *root == path) {
                    return;
                }
                self.selected_path = None;
                self.entries = entries;
            }
            SftpEvent::Error(err) => {
                self.prompt_sub = None;
                crate::notify::error(err, window, cx);
            }
            SftpEvent::ConfirmOverwrite { destination, reply } => {
                // Dismissing the notification drops `reply`, which skips the file.
                let reply = std::sync::Mutex::new(Some(reply));
                crate::notify::confirm(
                    language.text("File Already Exists", "同名文件已存在"),
                    format!(
                        "{} {destination}?",
                        language.text("Overwrite existing file", "覆盖已存在的文件")
                    ),
                    language.text("Overwrite", "覆盖"),
                    move |_, _| {
                        if let Some(reply) = reply.lock().unwrap().take() {
                            let _ = reply.send(true);
                        }
                    },
                    window,
                    cx,
                );
            }
            SftpEvent::TransferProgress(prog) => {
                if prog.finished {
                    self.transfers.remove(&prog.id);
                } else {
                    self.transfers.insert(prog.id, prog);
                }
            }
            SftpEvent::EditReady {
                remote_path,
                local_path,
            } => {
                self.launch_local_editor_and_watch(remote_path, local_path, window, cx);
            }
            SftpEvent::Disconnected => {
                self.connected = false;
                self.client = None;
                self.sftp_control = None;
                self.prompt_sub = None;
                self.selected_path = None;
                self.transfers.clear();
                self.edit_watchers.clear();
                self.entries.clear();
            }
        }
        cx.notify();
    }

    fn go_up(&mut self, cx: &mut Context<Self>) {
        self.selected_path = None;
        let mut reload_local = false;
        match &mut self.mode {
            Mode::Local { root } => {
                if let Some(parent) = root.parent() {
                    *root = parent.to_path_buf();
                    reload_local = true;
                }
            }
            Mode::Remote { root, .. } => {
                let parent = parent_remote_path(root);
                if parent != *root {
                    *root = parent.clone();
                    if let Some(client) = &self.client {
                        client.send(SftpRequest::ListDir(parent));
                    }
                }
            }
        }
        if reload_local {
            self.reload_local(cx);
        }
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.tab == DrawerTab::Changes {
            self.refresh_git_changes(cx);
            return;
        }
        match &self.mode {
            Mode::Local { .. } => self.reload_local(cx),
            Mode::Remote { root, .. } => {
                if let Some(client) = &self.client {
                    client.send(SftpRequest::ListDir(root.clone()));
                }
            }
        }
        cx.notify();
    }

    fn refresh_git_changes(&mut self, cx: &mut Context<Self>) {
        self.git_seq = self.git_seq.wrapping_add(1);
        let seq = self.git_seq;
        self.git_loading = true;
        self.git_error = None;

        let background = cx.background_executor();
        let status = match &self.mode {
            Mode::Local { root } => {
                let dir = root.clone();
                background.spawn(async move {
                    let status = |extra: &[&str]| {
                        Command::new("git")
                            .arg("-C")
                            .arg(&dir)
                            .args(GIT_STATUS_ARGS)
                            .args(extra)
                            .output()
                    };
                    let output = status(&["--no-ahead-behind"])
                        .and_then(|output| {
                            // Git reports an unsupported option as a usage error.
                            if output.status.code() == Some(129) {
                                status(&[])
                            } else {
                                Ok(output)
                            }
                        })
                        .map_err(|e| format!("Failed to run git: {e}"))?;
                    if !output.status.success() {
                        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                        return Err(if stderr.is_empty() {
                            "Not a Git repository.".to_owned()
                        } else {
                            stderr
                        });
                    }
                    parse_git_status(&String::from_utf8_lossy(&output.stdout))
                })
            }
            Mode::Remote { root, .. } => {
                let Some(session) = &self.ssh_session else {
                    self.git_loading = false;
                    self.git_error = Some("No active SSH session.".to_owned());
                    cx.notify();
                    return;
                };
                let status = format!(
                    "git -C {} {}",
                    shell_words::quote(root),
                    GIT_STATUS_ARGS.join(" ")
                );
                let cmd = format!("{status} --no-ahead-behind 2>/dev/null || {status} 2>&1");
                let Some(rx) = session.read(cx).exec_remote_command(cmd) else {
                    self.git_loading = false;
                    self.git_error = Some("SSH command channel unavailable.".to_owned());
                    cx.notify();
                    return;
                };
                background.spawn(async move {
                    let stdout = rx.await.map_err(|_| "SSH session closed.".to_owned())??;
                    parse_git_status(&stdout)
                })
            }
        };
        cx.spawn(async move |view, cx| {
            let result = status.await;
            let _ = view.update(cx, |this, cx| {
                if this.git_seq == seq {
                    this.apply_git_status_result(result, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn apply_git_status_result(
        &mut self,
        result: Result<GitStatus, String>,
        cx: &mut Context<Self>,
    ) {
        self.git_loading = false;
        match result {
            Ok((branch, items)) => {
                self.git_branch = branch;
                self.git_changes = items;
                self.git_error = None;
                if self.selected_diff_file.is_none()
                    && let Some(first) = self.git_changes.first()
                {
                    self.load_file_diff(first.path.clone(), first.status == "??", cx);
                }
            }
            Err(err) => {
                self.git_branch = None;
                self.git_changes.clear();
                self.git_error = Some(err);
            }
        }
        cx.notify();
    }

    fn load_file_diff(&mut self, rel_path: String, is_untracked: bool, cx: &mut Context<Self>) {
        self.diff_seq = self.diff_seq.wrapping_add(1);
        let seq = self.diff_seq;
        self.selected_diff_file = Some(rel_path.clone());
        self.diff_loading = true;
        self.diff_content.clear();

        match &self.mode {
            Mode::Local { root } => {
                let dir = root.clone();
                let bg = cx.background_executor().spawn(async move {
                    if is_untracked {
                        return Ok(read_untracked_preview(&dir.join(&rel_path)));
                    }
                    let diff = |args: &[&str]| {
                        let mut command = Command::new("git");
                        command
                            .arg("-C")
                            .arg(&dir)
                            .args(args)
                            .arg("--")
                            .arg(&rel_path);
                        read_git_diff_preview(command).map_err(|error| error.to_string())
                    };
                    let text = diff(&["diff", "HEAD"])?;
                    if text.trim().is_empty() {
                        diff(&["diff"])
                    } else {
                        Ok(text)
                    }
                });
                cx.spawn(async move |view, cx| {
                    let result = bg.await;
                    let _ = view.update(cx, |this, cx| {
                        if this.diff_seq != seq {
                            return;
                        }
                        this.diff_loading = false;
                        this.diff_content = result.unwrap_or_else(|e| e);
                        cx.notify();
                    });
                })
                .detach();
            }
            Mode::Remote { root, .. } => {
                let Some(session) = &self.ssh_session else {
                    self.diff_loading = false;
                    return;
                };
                let cmd = if is_untracked {
                    format!(
                        "head -c {MAX_DIFF_BYTES} -- {} 2>&1 | sed 's/^/+/'",
                        shell_words::quote(&join_remote_path(root, &rel_path))
                    )
                } else {
                    format!(
                        "git -C {} diff HEAD -- {} 2>&1",
                        shell_words::quote(root),
                        shell_words::quote(&rel_path)
                    )
                };
                let cmd = format!("{cmd} | head -c {MAX_DIFF_BYTES} | head -n {MAX_DIFF_LINES}");
                let Some(rx) = session.read(cx).exec_remote_command(cmd) else {
                    self.diff_loading = false;
                    return;
                };
                cx.spawn(async move |view, cx| {
                    let result = rx
                        .await
                        .unwrap_or_else(|_| Err("SSH session closed.".to_owned()));
                    let _ = view.update(cx, |this, cx| {
                        if this.diff_seq != seq {
                            return;
                        }
                        this.diff_loading = false;
                        this.diff_content = result.unwrap_or_else(|e| e);
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn enter_dir(&mut self, path: String, cx: &mut Context<Self>) {
        self.selected_path = None;
        let mut reload_local = false;
        match &mut self.mode {
            Mode::Local { root } => {
                *root = PathBuf::from(path);
                reload_local = true;
            }
            Mode::Remote { root, .. } => {
                *root = path.clone();
                if let Some(client) = &self.client {
                    client.send(SftpRequest::ListDir(path));
                }
            }
        }
        if reload_local {
            self.reload_local(cx);
        }
        cx.notify();
    }

    fn create_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.mkdir_input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let mut reload_local = false;
        match &self.mode {
            Mode::Local { root } => {
                let target = root.join(&name);
                if let Err(err) = fs::create_dir_all(&target) {
                    crate::notify::error(err.to_string(), window, cx);
                } else {
                    reload_local = true;
                }
            }
            Mode::Remote { root, .. } => {
                if let Some(client) = &self.client {
                    client.send(SftpRequest::Mkdir(join_remote_path(root, &name)));
                }
            }
        }
        if reload_local {
            self.reload_local(cx);
        }
        self.mkdir_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.mkdir_open = false;
        cx.notify();
    }

    pub fn upload_external_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let Mode::Remote { root, .. } = &self.mode else {
            return;
        };
        if !self.connected {
            self.pending_uploads.extend(paths);
            cx.notify();
            return;
        }
        if let Some(client) = &self.client {
            client.send(SftpRequest::UploadFiles {
                local_paths: paths,
                remote_dir: root.clone(),
            });
            cx.notify();
        }
    }

    fn upload_to_remote(&mut self, cx: &mut Context<Self>) {
        let Mode::Remote { root, .. } = &self.mode else {
            return;
        };
        if !self.connected {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let remote_dir = root.clone();
        let language = self.store.read(cx).current.language;
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some(
                language
                    .text("Upload files or folders to server", "选择要上传的文件或文件夹")
                    .into(),
            ),
        });
        cx.spawn(async move |_, _| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                client.send(SftpRequest::UploadFiles {
                    local_paths: paths,
                    remote_dir,
                });
            }
        })
        .detach();
    }

    fn edit_remote_file(&mut self, remote_path: String, name: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let safe_name: String = name
            .chars()
            .map(|c| if c == '/' || c == '\\' || c == '\0' { '_' } else { c })
            .collect();
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let base_dir = std::env::temp_dir().join("portus-remote-edit");
        let edit_dir = base_dir.join(format!("{nonce}"));
        let _ = fs::create_dir_all(&edit_dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&base_dir, fs::Permissions::from_mode(0o700));
            let _ = fs::set_permissions(&edit_dir, fs::Permissions::from_mode(0o700));
        }
        let local_path = edit_dir.join(safe_name);
        client.send(SftpRequest::EditRemote {
            remote_path,
            local_path,
        });
        cx.notify();
    }

    fn launch_local_editor_and_watch(
        &mut self,
        remote_path: String,
        local_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&local_path, fs::Permissions::from_mode(0o600));
        }
        let (editor_cmd, language) = {
            let s = &self.store.read(cx).current;
            (s.remote_editor.trim().to_owned(), s.language)
        };
        let launched = if !editor_cmd.is_empty() {
            let parts = shell_words::split(&editor_cmd)
                .unwrap_or_else(|_| vec![editor_cmd.clone()]);
            parts
                .first()
                .map(|bin| Command::new(bin).args(&parts[1..]).arg(&local_path).spawn())
                .transpose()
        } else if cfg!(target_os = "macos") {
            Command::new("open").arg("-t").arg(&local_path).spawn().map(Some)
        } else if cfg!(windows) {
            Command::new("cmd")
                .args(["/C", "start", ""])
                .arg(&local_path)
                .spawn()
                .map(Some)
        } else {
            Command::new("xdg-open").arg(&local_path).spawn().map(Some)
        };

        if let Err(err) = launched {
            crate::notify::error(
                format!(
                    "{}: {err}",
                    language.text("Failed to open editor", "打开本地编辑器失败")
                ),
                window,
                cx,
            );
            return;
        }
        crate::notify::info(
            language.text(
                "Opened remote file locally — saving will sync back automatically.",
                "已在本地打开远程文件 — 保存（⌘S）将自动同步回服务器。",
            ),
            window,
            cx,
        );

        let Some(client) = self.client.clone() else {
            return;
        };
        let initial_mtime = fs::metadata(&local_path).and_then(|m| m.modified()).ok();
        let watch_key = remote_path.clone();
        let watcher = cx.spawn(async move |_, cx| {
            let mut last_mtime = initial_mtime;
            // Watch for up to 2 hours (poll every 1s) while the SFTP session stays open.
            for _ in 0..7200 {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let current_mtime = fs::metadata(&local_path).and_then(|m| m.modified()).ok();
                if current_mtime.is_none() {
                    break;
                }
                if current_mtime != last_mtime {
                    last_mtime = current_mtime;
                    client.send(SftpRequest::UploadOverwrite {
                        local_path: local_path.clone(),
                        remote_path: remote_path.clone(),
                    });
                }
            }
        });
        self.edit_watchers.insert(watch_key, watcher);
    }

    fn submit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old_path) = self.rename_target.take() else {
            return;
        };
        let new_name = self.rename_input.read(cx).value().trim().to_owned();
        if new_name.is_empty() || new_name.contains('/') {
            cx.notify();
            return;
        }
        let parent = parent_remote_path(&old_path);
        let new_path = join_remote_path(&parent, &new_name);
        if let Some(client) = &self.client {
            client.send(SftpRequest::Rename {
                from: old_path,
                to: new_path,
            });
        }
        self.rename_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        cx.notify();
    }

    fn submit_chmod(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.chmod_target.take() else {
            return;
        };
        let raw = self.chmod_input.read(cx).value().trim().to_owned();
        let lang = self.store.read(cx).current.language;
        match u32::from_str_radix(&raw, 8) {
            Ok(mode) if mode <= 0o7777 => {
                if let Some(client) = &self.client {
                    client.send(SftpRequest::Chmod { path, mode });
                }
            }
            _ => {
                crate::notify::error(
                    lang.text(
                        "Enter a valid octal mode like 644 or 755.",
                        "请输入有效的八进制权限，例如 644 或 755。",
                    ),
                    window,
                    cx,
                );
            }
        }
        self.chmod_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        cx.notify();
    }

    fn download_remote_file(&mut self, remote: String, name: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let configured = crate::ssh::expand_tilde(&self.store.read(cx).current.sftp_download_dir);
        let default_dir = Some(configured)
            .filter(|dir| dir.is_dir())
            .or_else(dirs::download_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&default_dir, Some(&name));
        cx.spawn(async move |_, _| {
            if let Ok(Ok(Some(local))) = receiver.await {
                client.send(SftpRequest::Download { remote, local });
            }
        })
        .detach();
    }

    pub fn show_files(&mut self, cx: &mut Context<Self>) {
        self.tab = DrawerTab::Files;
        cx.notify();
    }

    fn file_row(
        &self,
        ix: usize,
        item: &FileEntry,
        is_parent: bool,
        colors: Colors,
        mono_font: &str,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let is_remote = matches!(self.mode, Mode::Remote { .. });
        let icon = classify_file(&item.name, item.is_dir, false);
        let path = item.path.clone();
        let is_dir = item.is_dir;
        let is_selected = self.selected_path.as_deref() == Some(item.path.as_str());
        let display_name = if is_dir && !is_parent {
            format!("{}/", item.name)
        } else {
            item.name.clone()
        };
        let size_label = if is_parent {
            String::new()
        } else if is_dir {
            "dir".to_owned()
        } else {
            format_size(item.size)
        };
        let row_group = format!("drawer-file-row-{ix}");
        let mono = mono_font.to_owned();

        let click_name = item.name.clone();
        let click_is_remote = is_remote;
        let row = div()
            .group(row_group.clone())
            .flex_shrink_0()
            .h(px(28.))
            .px(px(8.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .bg(if is_selected {
                colors.accent_soft()
            } else {
                transparent_black().into()
            })
            .hover(move |s| {
                if is_selected {
                    s.bg(colors.accent_soft())
                } else {
                    s.bg(colors.surface_hover_glass())
                }
            })
            .child(
                div()
                    .id(("file-row", ix))
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap(px(8.))
                    .cursor_pointer()
                    .child(icon.render(px(15.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(if is_parent {
                                colors.secondary
                            } else {
                                colors.foreground
                            }))
                            .child(display_name),
                    )
                    .children((!size_label.is_empty()).then(|| {
                        div()
                            .flex_shrink_0()
                            .font_family(mono)
                            .text_size(px(10.5))
                            .text_color(rgb(colors.muted))
                            .child(size_label)
                    }))
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        this.selected_path = Some(path.clone());
                        if is_dir && event.click_count() >= 2 {
                            if is_parent {
                                this.go_up(cx);
                            } else {
                                this.enter_dir(path.clone(), cx);
                            }
                        } else if !is_dir && click_is_remote && event.click_count() >= 2 {
                            this.edit_remote_file(path.clone(), click_name.clone(), cx);
                        } else {
                            if !is_dir {
                                cx.emit(FileDrawerEvent::InsertPath(path.clone()));
                            }
                            cx.notify();
                        }
                    })),
            )
            .children((!is_dir && is_remote).then(|| {
                let edit_path = item.path.clone();
                let edit_name = item.name.clone();
                div()
                    .id(("file-edit", ix))
                    .size(px(20.))
                    .rounded(px(4.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .opacity(if is_selected { 0.9 } else { 0.0 })
                    .group_hover(row_group.clone(), |s| s.opacity(1.0))
                    .hover(|s| s.bg(colors.accent_soft()))
                    .child(Icon::Edit.render(px(11.5), colors.accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_remote_file(edit_path.clone(), edit_name.clone(), cx);
                    }))
            }))
            .children((is_remote && !is_parent).then(|| {
                let dl_path = item.path.clone();
                let dl_name = item.name.clone();
                div()
                    .id(("file-dl", ix))
                    .size(px(20.))
                    .rounded(px(4.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .opacity(if is_selected { 0.9 } else { 0.0 })
                    .group_hover(row_group.clone(), |s| s.opacity(1.0))
                    .hover(|s| s.bg(colors.accent_soft()))
                    .child(Icon::Import.render(px(12.), colors.accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.download_remote_file(dl_path.clone(), dl_name.clone(), cx)
                    }))
            }))
            .children((is_remote && !is_parent).then(|| {
                let ren_path = item.path.clone();
                let ren_name = item.name.clone();
                div()
                    .id(("file-rename", ix))
                    .size(px(20.))
                    .rounded(px(4.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .opacity(if is_selected { 0.8 } else { 0.0 })
                    .group_hover(row_group.clone(), |s| s.opacity(1.0))
                    .hover(|s| s.bg(colors.surface_active_glass()))
                    .child(Icon::Duplicate.render(px(11.), colors.secondary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.chmod_target = None;
                        this.rename_target = Some(ren_path.clone());
                        this.rename_input.update(cx, |i, cx| {
                            i.set_value(&ren_name, window, cx);
                            i.focus(window, cx);
                        });
                        cx.notify();
                    }))
            }))
            .children((is_remote && !is_parent).then(|| {
                let ch_path = item.path.clone();
                div()
                    .id(("file-chmod", ix))
                    .size(px(20.))
                    .rounded(px(4.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .opacity(if is_selected { 0.8 } else { 0.0 })
                    .group_hover(row_group.clone(), |s| s.opacity(1.0))
                    .hover(|s| s.bg(colors.surface_active_glass()))
                    .child(Icon::Lock.render(px(11.), colors.warning()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.rename_target = None;
                        this.chmod_target = Some(ch_path.clone());
                        this.chmod_input.update(cx, |i, cx| {
                            i.set_value("644", window, cx);
                            i.focus(window, cx);
                        });
                        cx.notify();
                    }))
            }))
            .children((is_remote && !is_parent).then(|| {
                let remove_path = item.path.clone();
                div()
                    .id(("file-remove", ix))
                    .size(px(20.))
                    .rounded(px(4.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .opacity(if is_selected { 0.75 } else { 0.0 })
                    .group_hover(row_group, |s| s.opacity(1.0))
                    .hover(|s| s.bg(colors.danger_soft()))
                    .child(Icon::Trash.render(px(12.), colors.danger))
                    .on_click(cx.listener(move |this, _, _, _| {
                        if let Some(client) = &this.client {
                            client.send(SftpRequest::Remove {
                                path: remove_path.clone(),
                                is_dir,
                            });
                        }
                    }))
            }));
        row
    }

    fn git_change_row(
        &self,
        ix: usize,
        colors: Colors,
        language: crate::settings::Language,
        mono_font: &str,
        cx: &Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let item = &self.git_changes[ix];
        let is_selected = self.selected_diff_file.as_deref() == Some(item.path.as_str());
        let status_color = match item.status.trim() {
            "??" | "A" => colors.success,
            "D" => colors.danger,
            _ => colors.warning(),
        };
        let click_path = item.path.clone();
        let untracked = item.status == "??";
        let insert_path = item.path.clone();
        let mono = mono_font.to_owned();
        div()
            .id(("git-change-row", ix))
            .flex_shrink_0()
            .h(px(26.))
            .px(px(7.))
            .rounded(px(5.))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(6.))
            .bg(if is_selected {
                colors.accent_soft()
            } else {
                transparent_black().into()
            })
            .hover(|s| s.bg(colors.surface_hover_glass()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.load_file_diff(click_path.clone(), untracked, cx);
            }))
            .child(
                div()
                    .w(px(18.))
                    .flex_shrink_0()
                    .font_family(mono)
                    .text_size(px(10.5))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(status_color))
                    .child(item.status.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(rgb(colors.foreground))
                    .child(item.path.clone()),
            )
            .child(
                Button::new(("git-insert-path", ix))
                    .ghost()
                    .xsmall()
                    .icon(Icon::Terminal)
                    .tooltip(language.text("Insert path", "插入路径到终端"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(FileDrawerEvent::InsertPath(insert_path.clone()));
                    })),
            )
    }

    fn render_changes_body(
        &self,
        colors: Colors,
        language: crate::settings::Language,
        mono_font: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let branch_label = self
            .git_branch
            .as_deref()
            .unwrap_or(language.text("Git Changes", "Git 变更"))
            .to_owned();
        let selected_file = self.selected_diff_file.clone();
        let change_count = self.git_changes.len();
        let diff_lines: Vec<String> = self
            .diff_content
            .lines()
            .take(MAX_DIFF_LINES)
            .map(str::to_owned)
            .collect();

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .bg(colors.surface_glass())
                    .border_1()
                    .border_color(colors.hairline())
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_family(mono_font.clone())
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(colors.foreground))
                            .truncate()
                            .child(format!("⎇ {branch_label}")),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(rgb(colors.muted))
                            .child(format!(
                                "{} {}",
                                change_count,
                                language.text("changed", "项变更")
                            )),
                    ),
            )
            .children(self.git_error.as_ref().map(|err| {
                div()
                    .py(px(16.))
                    .px(px(8.))
                    .text_center()
                    .text_size(px(11.5))
                    .text_color(rgb(colors.muted))
                    .child(err.clone())
            }))
            .children((self.git_error.is_none() && !self.git_loading && change_count == 0).then(
                || {
                    div()
                        .py(px(20.))
                        .text_center()
                        .text_size(px(11.5))
                        .text_color(rgb(colors.muted))
                        .child(language.text("Working tree clean", "工作区干净，暂无变更"))
                },
            ))
            .children((change_count > 0).then(|| {
                let mono = mono_font.clone();
                uniform_list(
                    "git-changes-list",
                    change_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|ix| {
                                div().h(px(28.)).child(
                                    this.git_change_row(ix, colors, language, &mono, cx)
                                )
                            })
                            .collect()
                    }),
                )
                .h(px((change_count as f32 * 28. - 2.).min(190.)))
                .flex_shrink_0()
            }))
            .children(selected_file.map(|file| {
                let mono = mono_font.clone();
                div()
                    .flex_1()
                    .min_h_0()
                    .rounded(px(7.))
                    .bg(colors.term_bg(100))
                    .border_1()
                    .border_color(colors.hairline())
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(8.))
                            .py(px(4.))
                            .border_b_1()
                            .border_color(colors.hairline())
                            .font_family(mono.clone())
                            .text_size(px(10.5))
                            .text_color(rgb(colors.secondary))
                            .truncate()
                            .child(file),
                    )
                    .child(
                        div()
                            .id(("git-diff-scroll", self.diff_seq))
                            .flex_1()
                            .min_h_0()
                            .overflow_scroll()
                            .p(px(6.))
                            .font_family(mono)
                            .text_size(px(10.5))
                            .line_height(px(16.))
                            .child(
                                div()
                                    .min_w_full()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .children(if self.diff_loading {
                                        vec![
                                            div()
                                                .flex_shrink_0()
                                                .text_color(rgb(colors.muted))
                                                .child(language.text(
                                                    "Loading diff…",
                                                    "正在加载 Diff…",
                                                ))
                                                .into_any_element(),
                                        ]
                                    } else if diff_lines.is_empty() {
                                        vec![
                                            div()
                                                .flex_shrink_0()
                                                .text_color(rgb(colors.muted))
                                                .child(language.text(
                                                    "No diff preview",
                                                    "无可展示的差异",
                                                ))
                                                .into_any_element(),
                                        ]
                                    } else {
                                        diff_lines
                                            .into_iter()
                                            .map(|line| {
                                                let (fg, bg) = if line.starts_with('+')
                                                    && !line.starts_with("+++")
                                                {
                                                    (
                                                        colors.success,
                                                        Some(rgb(colors.success).alpha(0.11)),
                                                    )
                                                } else if line.starts_with('-')
                                                    && !line.starts_with("---")
                                                {
                                                    (
                                                        colors.danger,
                                                        Some(rgb(colors.danger).alpha(0.11)),
                                                    )
                                                } else if line.starts_with("@@") {
                                                    (
                                                        colors.accent,
                                                        Some(rgb(colors.accent).alpha(0.10)),
                                                    )
                                                } else {
                                                    (colors.secondary, None)
                                                };
                                                let mut row = div()
                                                    .flex_shrink_0()
                                                    .min_h(px(18.))
                                                    .px(px(4.))
                                                    .py(px(1.))
                                                    .rounded(px(2.))
                                                    .text_color(rgb(fg))
                                                    .whitespace_nowrap()
                                                    .child(if line.is_empty() {
                                                        " ".to_owned()
                                                    } else {
                                                        line
                                                    });
                                                if let Some(bg) = bg {
                                                    row = row.bg(bg);
                                                }
                                                row.into_any_element()
                                            })
                                            .collect()
                                    }),
                            ),
                    )
            }))
    }
}

impl Render for FileDrawer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let saved = &self.store.read(cx).current;
        let colors = saved.theme.colors_for(saved.opacity);
        let language = saved.language;
        let mono_font = saved.font_family.clone();

        let is_remote = matches!(self.mode, Mode::Remote { .. });
        let current_path = match &self.mode {
            Mode::Local { root } => root.display().to_string(),
            Mode::Remote { root, .. } => root.clone(),
        };
        let drawer_subtitle = match &self.mode {
            Mode::Remote { host, .. } => host.name.clone(),
            Mode::Local { .. } => language.text("Local", "本地").to_owned(),
        };

        let header = div()
            .h(px(30.))
            .px(px(10.))
            .border_b_1()
            .border_color(colors.hairline())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(colors.muted))
                    .truncate()
                    .child(drawer_subtitle),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .children((self.tab == DrawerTab::Files).then(|| {
                        Button::new("drawer-files-up")
                            .ghost()
                            .xsmall()
                            .tooltip(language.text("Parent folder", "上级目录"))
                            .icon(Icon::ArrowUp)
                            .on_click(cx.listener(|this, _, _, cx| this.go_up(cx)))
                    }))
                    .children((self.tab == DrawerTab::Files).then(|| {
                        Button::new("drawer-files-mkdir")
                            .ghost()
                            .xsmall()
                            .tooltip(language.text("New folder", "新建文件夹"))
                            .icon(Icon::Plus)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mkdir_open = !this.mkdir_open;
                                cx.notify();
                            }))
                    }))
                    .child(
                        Button::new("drawer-files-refresh")
                            .ghost()
                            .xsmall()
                            .tooltip(language.text("Refresh", "刷新"))
                            .icon(Icon::Refresh)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            );

        let tab_switch = {
            let tab_btn = |id: &'static str, kind: DrawerTab, label: &'static str| {
                let active = self.tab == kind;
                div()
                    .id(id)
                    .flex_1()
                    .py(px(4.))
                    .rounded_full()
                    .cursor_pointer()
                    .text_center()
                    .text_size(px(11.))
                    .font_weight(if active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .border_1()
                    .border_color(if active {
                        colors.glass_rim()
                    } else {
                        transparent_black().into()
                    })
                    .bg(if active {
                        colors.glass_active_pill()
                    } else {
                        transparent_black().into()
                    })
                    .text_color(rgb(if active {
                        colors.foreground
                    } else {
                        colors.secondary
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = kind;
                        if kind == DrawerTab::Changes {
                            this.refresh_git_changes(cx);
                        }
                        cx.notify();
                    }))
                    .child(label)
            };
            div()
                .p(px(2.5))
                .rounded_full()
                .bg(colors.glass_capsule_bg())
                .border_1()
                .border_color(colors.glass_rim())
                .flex()
                .gap(px(2.))
                .child(tab_btn(
                    "fd-tab-files",
                    DrawerTab::Files,
                    language.text("Files", "文件浏览"),
                ))
                .child(tab_btn(
                    "fd-tab-changes",
                    DrawerTab::Changes,
                    language.text("Git Changes", "Git 变更"),
                ))
        };

        let body = if self.tab == DrawerTab::Changes {
            self.render_changes_body(colors, language, mono_font.clone(), cx)
                .into_any_element()
        } else {
            let parent = match &self.mode {
                Mode::Local { root } => root.parent().map(|p| p.to_string_lossy().into_owned()),
                Mode::Remote { root, .. } => (root != "/").then(|| parent_remote_path(root)),
            }
            .map(|path| FileEntry {
                name: "..".into(),
                path,
                is_dir: true,
                size: 0,
            });
            let parent_count = usize::from(parent.is_some());
            let filtered_indices: Vec<usize> = if self.filter_query.is_empty() {
                (0..self.entries.len()).collect()
            } else {
                let q = self.filter_query.clone();
                self.entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.name.to_lowercase().contains(&q))
                    .map(|(i, _)| i)
                    .collect()
            };
            let list_font = mono_font.clone();
            let filtered_for_list = filtered_indices.clone();
            let file_list = uniform_list(
                "file-drawer-list",
                filtered_indices.len() + parent_count,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|ix| {
                            let resolved = match (&parent, ix) {
                                (Some(parent), 0) => Some((parent, true)),
                                _ => filtered_for_list
                                    .get(ix.saturating_sub(parent_count))
                                    .and_then(|&real_ix| this.entries.get(real_ix))
                                    .map(|entry| (entry, false)),
                            };
                            let Some((item, is_parent)) = resolved else {
                                return div().h(px(30.));
                            };
                            let row = this.file_row(ix, item, is_parent, colors, &list_font, cx);
                            div().h(px(30.)).child(row)
                        })
                        .collect()
                }),
            )
            .flex_1()
            .min_h_0();

            let active_transfers: Vec<TransferProgress> = {
                let mut list: Vec<_> = self.transfers.values().cloned().collect();
                list.sort_by_key(|t| t.id);
                list
            };
            let transfer_panel = (!active_transfers.is_empty()).then(|| {
                div()
                    .p(px(8.))
                    .rounded(px(8.))
                    .bg(colors.surface_glass())
                    .border_1()
                    .border_color(colors.accent_border())
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(active_transfers.into_iter().map(|t| {
                        let pct = if t.total > 0 {
                            ((t.transferred as f64 / t.total as f64) * 100.0).clamp(0.0, 100.0)
                                as f32
                        } else {
                            50.0
                        };
                        let dir_icon = match t.direction {
                            TransferDirection::Upload => Icon::Upload,
                            TransferDirection::Download => Icon::Import,
                        };
                        let tid = t.id;
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .child(dir_icon.render(px(11.), colors.accent))
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(rgb(colors.foreground))
                                                    .truncate()
                                                    .child(t.name.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .text_size(px(10.))
                                                    .text_color(rgb(colors.muted))
                                                    .child(format!(
                                                        "{} / {}",
                                                        format_size(t.transferred),
                                                        format_size(t.total)
                                                    )),
                                            )
                                            .child(
                                                Button::new(("cancel-xfer", tid as usize))
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(Icon::Close)
                                                    .on_click(cx.listener(move |this, _, _, _| {
                                                        if let Some(client) = &this.client {
                                                            client.send(SftpRequest::CancelTransfer(
                                                                tid,
                                                            ));
                                                        }
                                                    })),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .h(px(3.5))
                                    .w_full()
                                    .rounded_full()
                                    .bg(colors.surface_active_glass())
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded_full()
                                            .bg(rgb(colors.accent))
                                            .w(gpui_kit::relative(pct / 100.0)),
                                    ),
                            )
                    }))
            });

            let drop_zone = (is_remote && self.connected).then(|| {
                div()
                    .id("drawer-upload-zone")
                    .mt(px(4.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(colors.hairline_strong())
                    .bg(colors.surface_glass())
                    .hover(|s| {
                        s.bg(colors.surface_hover_glass())
                            .border_color(colors.accent_border())
                    })
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(3.))
                    .text_size(px(11.))
                    .text_color(rgb(colors.muted))
                    .on_click(cx.listener(|this, _, _, cx| this.upload_to_remote(cx)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .text_color(rgb(colors.secondary))
                            .child(Icon::Upload.render(px(12.), colors.accent))
                            .child(language.text(
                                "Drop files/folders here or click to upload",
                                "拖拽文件/文件夹到此处，或点击上传",
                            )),
                    )
                    .child(language.text(
                        "Double-click remote file to edit locally & auto-sync",
                        "双击远程文件本地编辑，保存自动回传",
                    ))
            });

            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .bg(colors.surface_glass())
                        .border_1()
                        .border_color(colors.hairline())
                        .font_family(mono_font)
                        .text_size(px(11.))
                        .text_color(rgb(colors.secondary))
                        .truncate()
                        .child(current_path),
                )
                .child(Input::new(&self.filter_input).xsmall())
                .children(self.mkdir_open.then(|| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.mkdir_input).small().text_xs()),
                        )
                        .child(
                            Button::new("fd-mkdir-btn")
                                .outline()
                                .xsmall()
                                .icon(Icon::Check)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.create_folder(window, cx)
                                })),
                        )
                }))
                .children(self.rename_target.is_some().then(|| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.rename_input).small().text_xs()),
                        )
                        .child(
                            Button::new("fd-rename-ok")
                                .primary()
                                .xsmall()
                                .icon(Icon::Check)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_rename(window, cx)
                                })),
                        )
                        .child(
                            Button::new("fd-rename-cancel")
                                .ghost()
                                .xsmall()
                                .icon(Icon::Close)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.rename_target = None;
                                    cx.notify();
                                })),
                        )
                }))
                .children(self.chmod_target.is_some().then(|| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.chmod_input).small().text_xs()),
                        )
                        .child(
                            Button::new("fd-chmod-ok")
                                .primary()
                                .xsmall()
                                .icon(Icon::Check)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_chmod(window, cx)
                                })),
                        )
                        .child(
                            Button::new("fd-chmod-cancel")
                                .ghost()
                                .xsmall()
                                .icon(Icon::Close)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.chmod_target = None;
                                    cx.notify();
                                })),
                        )
                }))
                .child(file_list)
                .children(transfer_panel)
                .children(drop_zone)
                .into_any_element()
        };

        div()
            .id("file-drawer-root")
            .size_full()
            .flex()
            .flex_col()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.upload_external_paths(paths.paths().to_vec(), cx);
            }))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(tab_switch)
                    .child(body),
            )
    }
}

fn read_preview(source: impl Read) -> io::Result<(Vec<u8>, bool)> {
    let mut reader = BufReader::new(source.take(MAX_DIFF_BYTES));
    let mut preview = Vec::new();
    for _ in 0..MAX_DIFF_LINES {
        if reader.read_until(b'\n', &mut preview)? == 0 {
            return Ok((preview, reader.get_ref().limit() == 0));
        }
    }
    Ok((preview, true))
}

fn read_untracked_preview(path: &Path) -> String {
    let result = fs::File::open(path).and_then(read_preview);
    if let Ok((bytes, clipped)) = result {
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => Some(text),
            // The byte limit can land inside a multibyte character.
            Err(error) if clipped && error.error_len().is_none() => {
                std::str::from_utf8(&bytes[..error.valid_up_to()]).ok()
            }
            Err(_) => None,
        };
        if let Some(text) = text {
            return text
                .lines()
                .map(|line| format!("+{line}"))
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    "+(binary or unreadable file)".into()
}

fn read_git_diff_preview(mut command: Command) -> io::Result<String> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let preview = read_preview(child.stdout.take().expect("Git stdout is piped"));
    if !matches!(&preview, Ok((_, false))) {
        let _ = child.kill();
    }
    child.wait()?;
    let (bytes, _) = preview?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn parse_git_status(output: &str) -> Result<GitStatus, String> {
    if output.contains("fatal: not a git repository") {
        Err("Not a Git repository.".into())
    } else {
        Ok(parse_git_porcelain(output))
    }
}

fn parse_git_porcelain(output: &str) -> GitStatus {
    let mut branch = None;
    let mut items = Vec::new();
    for line in output.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            let name = rest.split("...").next().unwrap_or(rest).trim();
            if !name.is_empty() {
                branch = Some(name.to_owned());
            }
            continue;
        }
        if line.len() < 4 || !line.is_char_boundary(2) || !line.is_char_boundary(3) {
            continue;
        }
        let status = line[..2].trim().to_owned();
        let raw_path = line[3..].trim();
        let path = raw_path
            .rsplit(" -> ")
            .next()
            .unwrap_or(raw_path)
            .trim_matches('"')
            .to_owned();
        if !path.is_empty() {
            items.push(GitChangeItem {
                status: if status.is_empty() { "M".into() } else { status },
                path,
            });
        }
    }
    (branch, items)
}

fn collect_local_dir(dir: &Path) -> Vec<FileEntry> {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = read_dir
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let meta = entry.metadata().ok()?;
            Some(FileEntry {
                name,
                path: entry.path().to_string_lossy().into_owned(),
                is_dir: meta.is_dir(),
                size: meta.len(),
            })
        })
        .collect();
    FileEntry::sort(&mut entries);
    entries
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn diff_preview_stops_at_the_line_or_byte_limit() {
        let many_lines = b"x\n".repeat(MAX_DIFF_LINES + 20);
        let (bytes, clipped) = read_preview(Cursor::new(many_lines)).unwrap();
        assert!(clipped);
        assert_eq!(bytes, b"x\n".repeat(MAX_DIFF_LINES));

        let long_line = vec![b'a'; MAX_DIFF_BYTES as usize + 20];
        let (bytes, clipped) = read_preview(Cursor::new(long_line)).unwrap();
        assert!(clipped);
        assert_eq!(bytes.len(), MAX_DIFF_BYTES as usize);

        let (bytes, clipped) = read_preview(Cursor::new("two\nlines")).unwrap();
        assert!(!clipped);
        assert_eq!(bytes, b"two\nlines");
    }

    #[test]
    fn untracked_preview_keeps_text_when_a_character_crosses_the_byte_limit() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("unicode.txt");
        let prefix = "a".repeat(MAX_DIFF_BYTES as usize - 1);
        fs::write(&file, format!("{prefix}你\n")).unwrap();
        assert_eq!(read_untracked_preview(&file), format!("+{prefix}"));
        fs::write(&file, [0xff]).unwrap();
        assert_eq!(read_untracked_preview(&file), "+(binary or unreadable file)");
    }

    #[test]
    fn parses_git_porcelain_branch_and_changes() {
        for tracking in ["[ahead 1]", "[different]"] {
            let sample = format!(
                "## main...origin/main {tracking}\n M src/terminal.rs\n?? src/agent_bus.rs\nR  old.rs -> new.rs\n"
            );
            let (branch, items) = parse_git_porcelain(&sample);
            assert_eq!(branch.as_deref(), Some("main"));
            assert_eq!(items.len(), 3);
            assert_eq!(items[0].status, "M");
            assert_eq!(items[0].path, "src/terminal.rs");
            assert_eq!(items[1].status, "??");
            assert_eq!(items[1].path, "src/agent_bus.rs");
            assert_eq!(items[2].status, "R");
            assert_eq!(items[2].path, "new.rs");
        }
    }
}
