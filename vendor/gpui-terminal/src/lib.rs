//! A terminal emulator for GPUI over any byte transport.

mod consts;
mod error;
mod event;
mod graphics;
mod grid;
mod keys;
mod mouse;
mod osc;
mod paste;
#[cfg(feature = "pty")]
mod pty;
mod sink;
mod terminal;
mod transport;
mod triggers;
mod view;

pub use consts::DEFAULT_GRID_SIZE;
pub use error::{Error, Result};
pub use event::TerminalEvent;
pub use grid::{Grid, GridSize, LinkKind, LinkMatch, LinkSpan, SearchMatch, SearchOptions,
               SelectionSide};
pub use keys::{KeyEventKind, KeyInput, KeyModes, key_event_to_bytes_with_modes, key_to_bytes, key_to_bytes_with_modes};
pub use mouse::{MouseButton, MouseInput, MouseModifiers, mouse_to_bytes};
pub use osc::{OscEvent, OscScanner, ShellMark, TerminalProgress};
pub use paste::paste_payload;
#[cfg(feature = "pty")]
pub use pty::{PtyCommand, PtyTransport};
pub use sink::{ExitHook, OutputHook, TerminalSink};
pub use terminal::{Terminal, TerminalBuilder};
pub use transport::{ExitReport, Transport};
pub use triggers::{CompiledTrigger, TriggerSet};
pub use view::{TerminalCursorStyle, TerminalPalette, TerminalStyle, TerminalView};
