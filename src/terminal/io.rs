use std::path::PathBuf;

use gpui_kit::{Context, Window};

use super::{TerminalSession, TerminalSessionEvent, now_epoch_ms};
use crate::settings::Language;

impl TerminalSession {
    pub fn export_scrollback(&self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = &self.terminal else {
            return;
        };
        let lang = self.config.language;
        let text = view.read(cx).terminal().export_text();
        let sanitized: String = self
            .title
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let base = sanitized.trim_matches('-');
        let suggested = format!("{}-log.txt", if base.is_empty() { "terminal" } else { base });
        let default_dir = self
            .cwd
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(dirs::desktop_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));

        let rx = cx.prompt_for_new_path(&default_dir, Some(&suggested));
        cx.spawn(async move |session, cx| {
            let Ok(Ok(Some(dest))) = rx.await else {
                return;
            };
            let dest_for_write = dest.clone();
            let write_res = cx
                .background_executor()
                .spawn(async move { std::fs::write(&dest_for_write, text.as_bytes()) })
                .await;
            let _ = session.update(cx, |_, cx| match write_res {
                Ok(()) => cx.emit(TerminalSessionEvent::ToastInfo(format!(
                    "{} {}",
                    lang.text("Saved session log to", "已导出会话日志至"),
                    dest.display()
                ))),
                Err(err) => cx.emit(TerminalSessionEvent::ToastError(format!(
                    "{}: {err}",
                    lang.text("Could not export session log", "无法导出会话日志")
                ))),
            });
        })
        .detach();
    }

    pub(super) fn handle_image_paste(&mut self, cx: &mut Context<Self>) {
        let is_ssh = self.is_ssh();
        let lang = self.config.language;
        let filename = format!("portus-paste-{}.png", now_epoch_ms());
        let bg = cx.background_executor().spawn(async move {
            let png = crate::platform::read_clipboard_image_png()?;
            if is_ssh {
                Some(Ok((png, None)))
            } else {
                let local_path = std::env::temp_dir().join(&filename);
                match std::fs::write(&local_path, &png) {
                    Ok(()) => Some(Ok((Vec::new(), Some(local_path)))),
                    Err(err) => Some(Err(err.to_string())),
                }
            }
        });
        cx.spawn(async move |session, cx| {
            let Some(result) = bg.await else {
                return;
            };
            match result {
                Ok((png, None)) => {
                    let remote_path = format!("/tmp/portus-paste-{}.png", now_epoch_ms());
                    let rx_opt = session
                        .update(cx, |this, cx| {
                            let rx = this.upload_remote_bytes(remote_path, png);
                            if rx.is_some() {
                                cx.emit(TerminalSessionEvent::ToastInfo(
                                    lang.text(
                                        "Uploading clipboard screenshot over SSH…",
                                        "正在通过 SSH 上传剪贴板截图…",
                                    )
                                    .into(),
                                ));
                            } else {
                                cx.emit(TerminalSessionEvent::ToastError(
                                    lang.text(
                                        "Cannot upload clipboard image: SSH session not ready.",
                                        "无法上传剪贴板截图：SSH 会话尚未就绪。",
                                    )
                                    .into(),
                                ));
                            }
                            rx
                        })
                        .ok()
                        .flatten();
                    if let Some(rx) = rx_opt {
                        let res = rx
                            .await
                            .unwrap_or_else(|_| Err("SSH session closed during upload.".to_owned()));
                        let _ = session.update(cx, |this, cx| match res {
                            Ok(path) => {
                                let quoted = shell_words::quote(&path);
                                let bytes = format!("{quoted} ").into_bytes();
                                this.send_bytes(&bytes, cx);
                                cx.emit(TerminalSessionEvent::ToastInfo(format!(
                                    "{} {path}",
                                    this.config
                                        .language
                                        .text("Uploaded screenshot to", "截图已上传至")
                                )));
                            }
                            Err(err) => {
                                cx.emit(TerminalSessionEvent::ToastError(err));
                            }
                        });
                    }
                }
                Ok((_, Some(local_path))) => {
                    let _ = session.update(cx, |this, cx| {
                        let path_str = local_path.to_string_lossy().into_owned();
                        let quoted = shell_words::quote(&path_str);
                        let bytes = format!("{quoted} ").into_bytes();
                        this.send_bytes(&bytes, cx);
                        cx.emit(TerminalSessionEvent::ToastInfo(format!(
                            "{} {path_str}",
                            this.config
                                .language
                                .text("Pasted screenshot path:", "已插入截图路径：")
                        )));
                    });
                }
                Err(err) => {
                    let _ = session.update(cx, |_, cx| {
                        cx.emit(TerminalSessionEvent::ToastError(err));
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn handle_dropped_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let lang = self.config.language;
        if !self.is_ssh() {
            let joined = paths
                .iter()
                .map(|p| shell_words::quote(&p.to_string_lossy()).into_owned())
                .collect::<Vec<_>>()
                .join(" ");
            if !joined.is_empty() {
                let bytes = format!("{joined} ").into_bytes();
                self.send_bytes(&bytes, cx);
            }
            return;
        }

        // SSH mode: upload dropped local files directly to `/tmp/portus-uploads/<name>`
        // over the active SSH channel and paste their remote paths into the terminal.
        let Some(ctrl) = self.ssh_control.clone() else {
            cx.emit(TerminalSessionEvent::ToastError(
                lang.text(
                    "Cannot upload dropped files: SSH session not ready.",
                    "无法上传拖入的文件：SSH 会话尚未就绪。",
                )
                .into(),
            ));
            return;
        };
        cx.emit(TerminalSessionEvent::ToastInfo(
            lang.text(
                "Uploading dropped files over SSH…",
                "正在通过 SSH 上传拖入的文件…",
            )
            .into(),
        ));
        let remote_dir = self
            .cwd()
            .filter(|c| c.starts_with('/') && !c.contains('\0'))
            .map(|c| c.trim_end_matches('/').to_owned())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "/tmp/portus-uploads".to_owned());
        const MAX_DROP_UPLOAD_BYTES: u64 = 64 * 1024 * 1024;
        cx.spawn(async move |session, cx| {
            let mut uploaded_paths = Vec::new();
            for path in paths {
                let read_res = cx
                    .background_executor()
                    .spawn(async move {
                        let meta = match std::fs::metadata(&path) {
                            Ok(m) if m.is_file() => m,
                            _ => return Ok(None),
                        };
                        if meta.len() > MAX_DROP_UPLOAD_BYTES {
                            return Err(match lang {
                                Language::ChineseSimplified => format!(
                                    "{} 超过 64 MB，请使用右侧文件管理器（SFTP）流式上传。",
                                    path.display()
                                ),
                                Language::English => format!(
                                    "{} exceeds 64 MB; use the SFTP Files drawer for large transfers.",
                                    path.display()
                                ),
                            });
                        }
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("upload.bin")
                            .to_owned();
                        let bytes = std::fs::read(&path)
                            .map_err(|err| format!("{}: {err}", path.display()))?;
                        Ok(Some((name, bytes)))
                    })
                    .await;
                let (name, bytes) = match read_res {
                    Ok(Some(item)) => item,
                    Ok(None) => continue,
                    Err(err) => {
                        let _ = session.update(cx, |_, cx| {
                            cx.emit(TerminalSessionEvent::ToastError(err));
                        });
                        return;
                    }
                };
                let remote = format!("{remote_dir}/{name}");
                let rx = ctrl.upload_bytes(remote, bytes);
                match rx.await {
                    Ok(Ok(path)) => uploaded_paths.push(path),
                    Ok(Err(err)) => {
                        let _ = session.update(cx, |_, cx| {
                            cx.emit(TerminalSessionEvent::ToastError(err));
                        });
                        return;
                    }
                    Err(_) => return,
                }
            }
            if !uploaded_paths.is_empty() {
                let _ = session.update(cx, |this, cx| {
                    let joined = uploaded_paths
                        .iter()
                        .map(|p| shell_words::quote(p).into_owned())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let bytes = format!("{joined} ").into_bytes();
                    this.send_bytes(&bytes, cx);
                    cx.emit(TerminalSessionEvent::ToastInfo(format!(
                        "{} {}",
                        this.config
                            .language
                            .text("Uploaded to remote:", "已上传至远端："),
                        uploaded_paths.join(", ")
                    )));
                });
            }
        })
        .detach();
    }
}
