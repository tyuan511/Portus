use std::path::{Path, PathBuf};

use gpui_kit::{
    Context, ElementId, Entity, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollStrategy, SharedString, Styled as _, Subscription, Task, UniformListScrollHandle,
    Window, component::input::InputState, div, px, rgb,
    transparent_black,
};

use super::Workspace;
use crate::icons::Icon;
use crate::pane_tree::{PaneNode, SplitAxis};
use crate::settings::{SavedHostRef, SavedPane, SavedPaneNode, SavedTab};
use crate::terminal::TerminalSession;
use crate::theme::Colors;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum VaultSection {
    Hosts,
    Keychain,
    Tunnels,
    Snippets,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SettingsWindowTarget {
    Default,
    About,
    McpApprovals,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RightDrawer {
    Files,
    Snippets,
    Tunnels,
    Docker,
    Herdr,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum DockerFilter {
    #[default]
    All,
    Running,
    Stopped,
}

pub(super) struct DockerLogsState {
    pub(super) session: Entity<TerminalSession>,
    pub(super) host_name: String,
    pub(super) container_name: String,
    pub(super) container_running: bool,
    pub(super) tail: usize,
    pub(super) timestamps: bool,
    /// Live-follow the container: stream via `docker logs --follow`.
    pub(super) live: bool,
    /// Stick to the bottom of the log view as new lines arrive.
    pub(super) follow: bool,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) stream_task: Option<Task<()>>,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
    pub(super) logs: String,
    /// Cached filtered lines `(1-based line_no, text, severity: 0=normal, 1=warn, 2=error)`
    /// rebuilt only when `logs` or the search query changes, rendered via `uniform_list`.
    pub(super) total_lines: usize,
    pub(super) cached_lines: Vec<(usize, SharedString, u8)>,
    pub(super) cached_query: String,
    pub(super) search: Entity<InputState>,
    pub(super) _search_sub: Subscription,
    pub(super) request_seq: u64,
    pub(super) focus: FocusHandle,
}

impl DockerLogsState {
    pub(super) fn rebuild_line_cache(&mut self, query: &str) {
        self.cached_query.clear();
        self.cached_query.push_str(query);
        self.cached_lines.clear();
        if self.logs.is_empty() {
            self.total_lines = 0;
            return;
        }
        let mut total = 0usize;
        for (idx, line) in self.logs.lines().enumerate() {
            total = idx + 1;
            if !query.is_empty() && !contains_ascii_case_insensitive(line, query) {
                continue;
            }
            let severity = if contains_ascii_case_insensitive(line, "error")
                || contains_ascii_case_insensitive(line, "fatal")
                || contains_ascii_case_insensitive(line, "panic")
            {
                2
            } else if contains_ascii_case_insensitive(line, "warn") {
                1
            } else {
                0
            };
            self.cached_lines.push((total, line.to_owned().into(), severity));
        }
        self.total_lines = total;
    }

    pub(super) fn scroll_to_bottom(&self) {
        if !self.cached_lines.is_empty() {
            self.scroll
                .scroll_to_item(self.cached_lines.len() - 1, ScrollStrategy::Bottom);
        }
    }
}

pub(super) fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    let n = needle_lower.as_bytes();
    if n.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    // Fast path for ASCII needles (covers log severities and typical search terms).
    if needle_lower.is_ascii() {
        let first = n[0];
        let limit = h.len() - n.len();
        let mut i = 0;
        while i <= limit {
            if h[i].to_ascii_lowercase() == first
                && h[i + 1..i + n.len()]
                    .iter()
                    .zip(&n[1..])
                    .all(|(a, b)| a.to_ascii_lowercase() == *b)
            {
                return true;
            }
            i += 1;
        }
        false
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

pub(super) struct TerminalPane {
    pub(super) terminal: Entity<TerminalSession>,
    pub(super) _events: Subscription,
}

pub(super) struct Tab {
    pub(super) id: u64,
    pub(super) is_vault: bool,
    pub(super) root: Option<PaneNode<TerminalPane>>,
    pub(super) active_pane_id: u64,
    pub(super) zoomed_pane_id: Option<u64>,
    pub(super) broadcast_input: bool,
    pub(super) custom_title: Option<String>,
    pub(super) pinned: bool,
}

impl Tab {
    pub(super) fn single(id: u64, pane_id: u64, pane: TerminalPane) -> Self {
        Self {
            id,
            is_vault: false,
            root: Some(PaneNode::leaf(pane_id, pane)),
            active_pane_id: pane_id,
            zoomed_pane_id: None,
            broadcast_input: false,
            custom_title: None,
            pinned: false,
        }
    }

    pub(super) fn vault(id: u64) -> Self {
        Self {
            id,
            is_vault: true,
            root: None,
            active_pane_id: 0,
            zoomed_pane_id: None,
            broadcast_input: false,
            custom_title: None,
            pinned: false,
        }
    }

    pub(super) fn leaf_count(&self) -> usize {
        self.root.as_ref().map_or(0, PaneNode::leaf_count)
    }

    pub(super) fn leaves(&self) -> Vec<(u64, &TerminalPane)> {
        self.root.as_ref().map_or_else(Vec::new, PaneNode::leaves)
    }

    pub(super) fn active_pane(&self) -> Option<&TerminalPane> {
        let root = self.root.as_ref()?;
        root.find(self.active_pane_id)
            .or_else(|| root.find(root.first_leaf_id()))
    }

    pub(super) fn for_each_pane(&self, mut f: impl FnMut(&TerminalPane)) {
        if let Some(root) = &self.root {
            root.for_each_leaf(&mut |_, pane| f(pane));
        }
    }

    pub(super) fn split_suffix(&self) -> String {
        let count = self.leaf_count();
        if count > 1 {
            format!(" · {count}")
        } else {
            String::new()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SplitDragState {
    pub(super) tab_id: u64,
    pub(super) split_id: u64,
    pub(super) axis: SplitAxis,
    pub(super) origin: f32,
    pub(super) extent: f32,
}

#[derive(Clone)]
pub(super) struct DraggedTab {
    pub(super) tab_id: u64,
    pub(super) label: SharedString,
    pub(super) dot_color: u32,
    pub(super) colors: Colors,
}

impl Render for DraggedTab {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(28.))
            .min_w(px(120.))
            .max_w(px(220.))
            .px(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(7.))
            .bg(self.colors.glass_active_pill())
            .border_1()
            .border_color(self.colors.glass_rim_strong())
            .shadow_lg()
            .opacity(0.95)
            .child(
                div()
                    .size(px(6.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(rgb(self.dot_color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(self.colors.foreground))
                    .child(self.label.clone()),
            )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct TabDropTarget {
    pub(super) target_id: u64,
    pub(super) insert_after: bool,
}


pub(super) fn snapshot_pane(pane: &TerminalPane, cx: &Context<Workspace>) -> SavedPane {
    let session = pane.terminal.read(cx);
    match session.host_profile() {
        Some(host) => SavedPane::Host {
            host: SavedHostRef::from_host(host),
        },
        None => SavedPane::Local {
            cwd: session.cwd().map(str::to_owned),
        },
    }
}

pub(super) fn snapshot_pane_node(node: &PaneNode<TerminalPane>, cx: &Context<Workspace>) -> SavedPaneNode {
    match node {
        PaneNode::Leaf { value, .. } => SavedPaneNode::Leaf {
            pane: snapshot_pane(value, cx),
        },
        PaneNode::Split {
            axis,
            ratio,
            first,
            second,
            ..
        } => SavedPaneNode::Split {
            axis: *axis,
            ratio_milli: (ratio * 1000.0).round().clamp(150.0, 850.0) as u16,
            first: Box::new(snapshot_pane_node(first, cx)),
            second: Box::new(snapshot_pane_node(second, cx)),
        },
    }
}

pub(super) fn snapshot_tab(tab: &Tab, cx: &Context<Workspace>) -> Option<SavedTab> {
    if tab.is_vault {
        return None;
    }
    let root = tab.root.as_ref()?;
    let leaves = root.leaves();
    let panes = leaves
        .iter()
        .map(|(_, pane)| snapshot_pane(pane, cx))
        .collect();
    let active_pane = root.leaf_index(tab.active_pane_id).unwrap_or(0);
    let layout = Some(snapshot_pane_node(root, cx));
    Some(SavedTab::Terminal {
        panes,
        active_pane,
        layout,
        custom_title: tab.custom_title.clone(),
        pinned: tab.pinned,
    })
}

pub(super) fn vault_nav_item(
    id: impl Into<ElementId>,
    icon: Icon,
    label: impl Into<SharedString>,
    badge: Option<String>,
    active: bool,
    colors: Colors,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let label = label.into();
    let mut row = div()
        .id(id)
        .h(px(32.))
        .px(px(9.))
        .rounded(px(10.))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(9.))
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
        .hover(|s| {
            if active {
                s
            } else {
                s.bg(colors.glass_hover_pill())
            }
        })
        .child(icon.badge(px(20.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if active {
                    colors.foreground
                } else {
                    colors.secondary
                }))
                .child(label),
        );

    if let Some(count) = badge {
        row = row.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(if active {
                    colors.foreground
                } else {
                    colors.muted
                }))
                .child(count),
        );
    }
    row
}

pub(super) fn compact_uptime(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = trimmed
        .split(',')
        .filter_map(|seg| {
            let mut it = seg.split_whitespace();
            let num = it.next()?;
            let unit = it.next()?;
            let short = match unit.trim_end_matches('s') {
                "year" => "y",
                "week" => "w",
                "day" => "d",
                "hour" => "h",
                "minute" => "m",
                "second" => "s",
                _ => return None,
            };
            Some(format!("{num}{short}"))
        })
        .take(3)
        .collect();
    if parts.is_empty() {
        trimmed.to_owned()
    } else {
        parts.join(" ")
    }
}

pub(super) fn tele_bar(
    label: &str,
    value: &str,
    pct: f32,
    bar_color: u32,
    colors: Colors,
) -> impl IntoElement {
    let fill_w = (pct.clamp(0.0, 100.0) / 100.0) * 270.0;
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(11.))
                .child(div().text_color(rgb(colors.secondary)).child(label.to_owned()))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(colors.foreground))
                        .child(value.to_owned()),
                ),
        )
        .child(
            div()
                .w(px(270.))
                .h(px(5.))
                .rounded_full()
                .bg(colors.surface_active_glass())
                .overflow_hidden()
                .child(div().h_full().w(px(fill_w)).rounded_full().bg(rgb(bar_color))),
        )
}

pub(super) fn active_after_close(active: usize, removed: usize, remaining: usize) -> usize {
    if removed < active {
        active - 1
    } else {
        active.min(remaining.saturating_sub(1))
    }
}

pub(super) fn active_after_close_right(active: usize, keep_idx: usize) -> usize {
    active.min(keep_idx)
}

pub(super) fn reorder_destination(from: usize, target: usize, insert_after: bool) -> usize {
    let slot = if insert_after { target + 1 } else { target };
    if slot > from { slot - 1 } else { slot }
}

/// Keeps at most [`MAX_DOCKER_LOGS_UI_BYTES`] of log text, dropping the
/// oldest complete lines when the cap is exceeded.
pub(super) fn append_docker_logs_chunk(logs: &mut String, chunk: &str) {
    const MAX_DOCKER_LOGS_UI_BYTES: usize = 512 * 1024;
    logs.push_str(chunk);
    if logs.len() > MAX_DOCKER_LOGS_UI_BYTES {
        let excess = logs.len() - MAX_DOCKER_LOGS_UI_BYTES;
        let cut = logs[excess..]
            .find('\n')
            .map(|i| excess + i + 1)
            .unwrap_or(logs.len());
        logs.drain(..cut);
    }
}

pub(super) fn resolve_new_local_tab_cwd(
    active_local_cwd: Option<&str>,
    last_local_cwd: Option<&Path>,
) -> Option<PathBuf> {
    active_local_cwd
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .or_else(|| {
            last_local_cwd
                .filter(|path| path.is_dir())
                .map(Path::to_path_buf)
        })
}

pub(super) fn active_after_move(active: usize, from: usize, to: usize) -> usize {
    if active == from {
        to
    } else if from < active && active <= to {
        active - 1
    } else if to <= active && active < from {
        active + 1
    } else {
        active
    }
}

