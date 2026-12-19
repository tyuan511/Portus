# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

- Portus's vendored build uses a cache-local reset for short scrollback rows
  and supports the host application's default background opacity.
- Scrollback search reuses the line buffer and draws highlights using matches
  from the visible rows.
- Terminal redraws resolve text selection boundaries once per frame.
- The OSC scanner skips plain-text prefixes in terminal output.
- Growing scrollback shifts search highlights without rewriting every match.
- Moving between search matches reuses the existing results and their scrollback offset.
- Terminal redraws scan each row's search matches once per pass, speeding up dense highlights.
- Cursor blinks and idle redraws reuse unchanged rows without hashing the screen again.

### Fixed

- Cmd+Click on a URL or file path the terminal had soft-wrapped across rows
  opened a truncated link from its first row and nothing from the rows after
  it, since links were only detected within a single row. Detection now
  follows the wrapped rows of the whole logical line, so the complete link
  opens from any row it covers, and hovering underlines it on every row.
  Combining marks are kept in the detected text, and wide characters that
  straddle a row boundary stay whole.
- `PtyTransport::terminate`, dropping it, and `process_id` could block until
  the child exited, so a child that didn't exit on its own hung them forever:
  the reader thread held the child's lock across its blocking `wait`, and
  teardown took that lock to find the child before signalling it. The reader
  now owns the child outright; teardown kills through a `clone_killer` taken
  at spawn, `process_id` answers from the PID read at spawn, and `wait` is
  retried when a signal interrupts it.

## [0.2.2] - 2026-10-08

### Fixed

- Ending a `PtyTransport` (`Transport::terminate`, or dropping it) left
  behind any descendant that ignored SIGHUP: `portable-pty`'s kill hangs up
  the child's PID only, and the kernel, when that session leader exits, only
  the terminal's foreground group. On unix it now sends SIGHUP (then
  SIGCONT) to the child's whole process group and the terminal's foreground
  one, and SIGKILL to whatever is still there after 500 ms, from a
  background thread so the caller doesn't wait. Never signals a group at or
  below 1, or this process's own. Other platforms kill the child as before.

## [0.2.1] - 2026-10-06

### Fixed

- Rows were shorter than their text, so lines overlapped. A cell's height
  added the font's descent as the platform reported it, and macOS reports
  it negative, giving ascent minus descent (about 58% of the line at 13px).
  It is now ascent plus the descent's size, rounded up to a whole pixel.

## [0.2.0] - 2026-10-06

### Added

- `TerminalPalette` on `TerminalStyle` (`TerminalStyle::palette`): a host's
  foreground, background and sixteen ANSI colours, and optional cursor and
  selection colours (default: swap the cell's colours, as before).
  `TerminalPalette::rgb` turns a GPUI colour into an entry. The default
  palette is the previous fixed one.
- Scrollback: without a mouse-aware program listening, the wheel scrolls the
  view back through the scrollback (`Grid::scroll_display`,
  `scroll_to_bottom`, `display_offset`). Typing or pasting returns to the
  live screen. Selections made scrolled back cover the rows they were made
  over, and the cursor shows only while its row is in view.
- Ctrl-Shift-C and Ctrl-Shift-V copy and paste off macOS, where Ctrl-C
  belongs to the program. The platform modifier's `c` and `v` still do
  everywhere.

### Fixed

- A focused terminal now takes its keystrokes ahead of the app's key
  bindings, through a keystroke interceptor, so a binding on the focus path
  can't take a key meant for the program: gpui-component's Root binds Tab and
  Shift-Tab (focus cycling) and, off macOS, Ctrl-C (copy). Platform chords
  other than copy and paste still go to the app.
- Shift-Tab sends back-tab (`ESC [ Z`). `KeyInput` gains `shift`.

### Changed

- Once the program has exited, the view sends no more input - keys, pastes
  or mouse reports - to the transport. The screen stays to read, select
  and copy, and with mouse reporting left on, the wheel scrolls the
  scrollback again.

## [0.1.0] - 2026-10-05

### Added

- Initial extraction from `pilgrimagesoftware/Knot`'s `crates/gpui-terminal`
  into a standalone crate: `Grid`, `Terminal`/`TerminalBuilder`, the
  `Transport` trait, `TerminalView`, and the `pty` feature's `PtyTransport`.
