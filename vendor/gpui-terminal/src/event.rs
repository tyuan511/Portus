//! What a terminal asks of the app hosting it.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Pixels, Point};

use crate::{Error, ExitReport, ShellMark, TerminalProgress};

/// Emitted by [`crate::TerminalView`]. Subscribe with `cx.subscribe`.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum TerminalEvent {
    /// The program set the window title (OSC 0/2).
    Title(String),
    /// The program asked for the title to go back to the host's default.
    ResetTitle,
    /// The program rang the bell (BEL).
    Bell,
    /// The program asked to put text on the system clipboard (OSC 52). Not
    /// written by the view: whether a program may set the clipboard is the
    /// host's policy. Requests for the X11 primary selection are dropped.
    ClipboardStore(String),
    /// The program reported a new working directory (OSC 7).
    CwdChanged(String),
    /// The program reported task progress (OSC 9;4).
    Progress(TerminalProgress),
    /// The program emitted a desktop notification (OSC 9 / 99 / 777).
    Notification {
        title: Option<String>,
        body:  String,
    },
    /// Shell integration marker (OSC 133 A/B/C/D).
    ShellMark(ShellMark),
    /// The user Cmd+clicked a hyperlink (OSC 8) or detected URL.
    OpenUrl(String),
    /// The user Cmd+clicked a detected file path reference.
    OpenFilePath {
        path:   String,
        line:   Option<u32>,
        column: Option<u32>,
    },
    /// The user triggered Paste while the clipboard contained no plain text
    /// (typically a screenshot or image).
    ImagePasteRequested,
    /// Multi-line paste intercepted when `TerminalStyle::paste_protection` is enabled.
    PasteConfirmationRequested(String),
    /// User-originated input bytes (typing or pasting) emitted while
    /// [`crate::TerminalView::set_mirror_input`] is enabled for broadcast panes.
    UserInput(Vec<u8>),
    /// One or more files were dragged and dropped onto the terminal.
    FilesDropped(Vec<PathBuf>),
    /// Non-empty selected text was copied to the system clipboard (character count).
    SelectionCopied(usize),
    /// The user right-clicked the terminal while mouse reporting was inactive (or bypassed).
    ContextMenuRequested(Point<Pixels>),
    /// The transport reported that the far end ended. Emitted once.
    Exited(ExitReport),
    /// A write, resize or terminate the view issued failed. The view has no
    /// caller to return it to, so it hands it to the host.
    TransportFailed(Arc<Error>),
}
