use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, KeyDownEvent, Keystroke, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    component::{
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
        kbd::Kbd,
    },
    div, px, rgb, transparent_black,
};

use crate::icons::Icon;
use crate::settings::{
    HostIcon, HostProfile, HostProtocol, Language, MAX_RECENT_CONNECTIONS, Settings,
    SettingsStore, Snippet,
};
use crate::theme::Colors;

#[derive(Clone, Debug)]
pub struct PaletteTabItem {
    pub index: usize,
    pub title: String,
    pub subtitle: String,
    pub is_ssh: bool,
}

#[derive(Clone, Debug)]
pub struct PaletteHerdrAgent {
    pub target: String,
    pub label: String,
    pub status: String,
    pub cwd: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PaletteContext {
    pub open_tabs: Vec<PaletteTabItem>,
    pub herdr_agents: Vec<PaletteHerdrAgent>,
}

pub enum QuickConnectEvent {
    ConnectHost(HostProfile),
    RunSnippet(Snippet),
    SwitchTab(usize),
    AttachHerdrAgent {
        target: String,
        label: String,
        cwd: Option<String>,
    },
    ToggleTunnel(u64),
    NewLocalTab,
    NewWindow,
    NewGitWorktree,
    SplitHorizontal,
    SplitVertical,
    ToggleZoomPane,
    EqualizePanes,
    ToggleBroadcastInput,
    ClearBuffer,
    ExportSessionLog,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    ToggleFilesDrawer,
    ToggleSnippetsDrawer,
    ToggleHerdrDrawer,
    ToggleDockerDrawer,
    ToggleTunnelsDrawer,
    FindInTerminal,
    JumpNextAttention,
    OpenHosts,
    OpenKeychain,
    OpenTunnels,
    OpenSnippets,
    OpenSettings,
    ToggleThemeMode,
    Close,
}

#[derive(Clone)]
enum PaletteItem {
    DirectSsh(HostProfile),
    SavedHost(HostProfile),
    /// A target typed into Quick Connect earlier, named by its spelling.
    RecentTarget(HostProfile),
    ActiveTab(PaletteTabItem),
    HerdrAgent(PaletteHerdrAgent),
    TunnelRule {
        id: u64,
        name: String,
        summary: String,
    },
    Snippet(Snippet),
    NewLocalTab,
    NewWindow,
    NewGitWorktree,
    SplitHorizontal,
    SplitVertical,
    ToggleZoomPane,
    EqualizePanes,
    ToggleBroadcastInput,
    ClearBuffer,
    ExportSessionLog,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    ToggleFilesDrawer,
    ToggleSnippetsDrawer,
    ToggleHerdrDrawer,
    ToggleDockerDrawer,
    ToggleTunnelsDrawer,
    FindInTerminal,
    JumpNextAttention,
    OpenHosts,
    OpenKeychain,
    OpenTunnels,
    OpenSnippets,
    OpenSettings,
    ToggleThemeMode,
}

struct HostSearchEntry {
    index: usize,
    name: String,
    endpoint: String,
    group: String,
    tags: Vec<String>,
}

struct PaletteSearch {
    revision: u64,
    hosts: Vec<HostSearchEntry>,
    /// Lower-cased target text and the profile it parses to, most recent first.
    recents: Vec<(String, HostProfile)>,
    snippets: Vec<[String; 3]>,
    last_query: Option<String>,
    results: Vec<PaletteItem>,
}

impl PaletteSearch {
    fn new(revision: u64, saved: &Settings) -> Self {
        let mut hosts: Vec<_> = saved
            .hosts
            .iter()
            .enumerate()
            .map(|(index, host)| HostSearchEntry {
                index,
                name: host.name.to_lowercase(),
                endpoint: host.endpoint().to_lowercase(),
                group: host.group.to_lowercase(),
                tags: host.tags.iter().map(|tag| tag.to_lowercase()).collect(),
            })
            .collect();
        hosts.sort_by(|a, b| {
            saved.hosts[b.index]
                .last_connected
                .cmp(&saved.hosts[a.index].last_connected)
                .then_with(|| a.name.cmp(&b.name))
        });
        let recents = saved
            .recent_connections
            .iter()
            .filter_map(|target| {
                let mut host = parse_quick_ssh(target)?;
                host.name = target.clone();
                Some((target.to_lowercase(), host))
            })
            .collect();
        let snippets = saved
            .snippets
            .iter()
            .map(|snippet| {
                [
                    snippet.name.to_lowercase(),
                    snippet.command.to_lowercase(),
                    snippet.group.to_lowercase(),
                ]
            })
            .collect();
        Self {
            revision,
            hosts,
            recents,
            snippets,
            last_query: None,
            results: Vec::new(),
        }
    }

    fn items(&mut self, raw: &str, saved: &Settings, ctx: &PaletteContext) -> &[PaletteItem] {
        if self.last_query.as_deref() == Some(raw) {
            return &self.results;
        }
        self.last_query = Some(raw.to_owned());
        let needle = raw.to_lowercase();
        let terms: Vec<_> = needle.split_whitespace().collect();
        let mut items = Vec::new();
        if !ctx.herdr_agents.is_empty() {
            items.extend(
                ctx.herdr_agents
                    .iter()
                    .filter(|a| {
                        terms.iter().all(|&t| {
                            a.label.to_lowercase().contains(t)
                                || a.target.to_lowercase().contains(t)
                                || a.status.to_lowercase().contains(t)
                                || a.cwd
                                    .as_deref()
                                    .is_some_and(|c| c.to_lowercase().contains(t))
                        })
                    })
                    .take(6)
                    .cloned()
                    .map(PaletteItem::HerdrAgent),
            );
        }
        if !ctx.open_tabs.is_empty() && !needle.is_empty() {
            items.extend(
                ctx.open_tabs
                    .iter()
                    .filter(|tab| {
                        terms.iter().all(|&t| {
                            tab.title.to_lowercase().contains(t)
                                || tab.subtitle.to_lowercase().contains(t)
                        })
                    })
                    .take(6)
                    .cloned()
                    .map(PaletteItem::ActiveTab),
            );
        }
        items.extend(
            self.hosts
                .iter()
                .filter(|host| {
                    terms.iter().all(|&term| {
                        host.name.contains(term)
                            || host.endpoint.contains(term)
                            || host.group.contains(term)
                            || host.tags.iter().any(|tag| tag.contains(term))
                    })
                })
                .take(8)
                .map(|host| PaletteItem::SavedHost(saved.hosts[host.index].clone())),
        );
        let direct = parse_quick_ssh(raw);
        items.extend(
            self.recents
                .iter()
                .filter(|(text, host)| {
                    terms.iter().all(|term| text.contains(*term))
                        && direct.as_ref().is_none_or(|d| d.endpoint() != host.endpoint())
                })
                .take(MAX_RECENT_CONNECTIONS)
                .map(|(_, host)| PaletteItem::RecentTarget(host.clone())),
        );
        if !saved.tunnels.is_empty() && !needle.is_empty() {
            items.extend(
                saved
                    .tunnels
                    .iter()
                    .filter(|r| {
                        let summary = format!(
                            "{} {}:{} {}:{}",
                            r.name, r.bind_address, r.bind_port, r.target_host, r.target_port
                        )
                        .to_lowercase();
                        terms.iter().all(|&t| summary.contains(t))
                    })
                    .take(5)
                    .map(|r| PaletteItem::TunnelRule {
                        id: r.id,
                        name: r.name.clone(),
                        summary: format!(
                            "{}:{} → {}:{}",
                            r.bind_address, r.bind_port, r.target_host, r.target_port
                        ),
                    }),
            );
        }
        items.extend(
            self.snippets
                .iter()
                .zip(&saved.snippets)
                .filter(|(text, _)| {
                    needle.is_empty() || text.iter().any(|field| field.contains(&needle))
                })
                .take(5)
                .map(|(_, snippet)| PaletteItem::Snippet(snippet.clone())),
        );

        if let Some(direct) = direct {
            items.insert(0, PaletteItem::DirectSsh(direct));
        }

        let matches_action = |keywords: &str| {
            needle.is_empty() || terms.iter().all(|&t| keywords.contains(t))
        };

        let actions = [
            ("new local terminal shell tab 新建 本地 终端 标签", PaletteItem::NewLocalTab),
            ("new window workspace 新建 窗口", PaletteItem::NewWindow),
            ("new git worktree branch 新建 分支", PaletteItem::NewGitWorktree),
            ("split pane right horizontal divide 左右 分屏 水平", PaletteItem::SplitHorizontal),
            ("split pane down vertical divide 上下 分屏 垂直", PaletteItem::SplitVertical),
            ("zoom maximize restore pane 放大 最大化 还原 窗格", PaletteItem::ToggleZoomPane),
            ("equalize reset split panes sizes 均分 窗格", PaletteItem::EqualizePanes),
            ("broadcast sync input multiple panes 同步 广播 输入", PaletteItem::ToggleBroadcastInput),
            ("clear buffer scrollback 清空 缓冲区 历史", PaletteItem::ClearBuffer),
            ("export save terminal scrollback log 导出 会话 日志", PaletteItem::ExportSessionLog),
            ("zoom in larger font size 放大 字体 字号", PaletteItem::ZoomIn),
            ("zoom out smaller font size 缩小 字体 字号", PaletteItem::ZoomOut),
            ("reset zoom default font size 重置 字体 字号", PaletteItem::ResetZoom),
            ("files sftp explorer git changes drawer 文件 浏览 抽屉", PaletteItem::ToggleFilesDrawer),
            ("snippets commands drawer 命令 片段 抽屉", PaletteItem::ToggleSnippetsDrawer),
            ("herdr ai agents hub drawer 智能体 代理 抽屉", PaletteItem::ToggleHerdrDrawer),
            ("docker containers logs drawer 容器 日志 抽屉", PaletteItem::ToggleDockerDrawer),
            ("tunnels port forwarding drawer 端口 转发 隧道 抽屉", PaletteItem::ToggleTunnelsDrawer),
            ("find search terminal 查找 搜索 终端", PaletteItem::FindInTerminal),
            ("jump next agent attention waiting 跳转 待处理", PaletteItem::JumpNextAttention),
            ("ssh hosts manage 主机 管理", PaletteItem::OpenHosts),
            ("keychain keys credentials 密钥 库", PaletteItem::OpenKeychain),
            ("port forwarding tunnels manage 端口 转发 隧道 管理", PaletteItem::OpenTunnels),
            ("snippets manage 命令 片段 管理", PaletteItem::OpenSnippets),
            ("settings preferences appearance theme 设置 偏好 外观", PaletteItem::OpenSettings),
            ("toggle dark light theme mode 切换 深色 浅色 主题 暗黑", PaletteItem::ToggleThemeMode),
        ];

        for (keywords, item) in actions {
            if matches_action(keywords) {
                items.push(item);
            }
        }

        self.results = items;
        &self.results
    }
}

pub struct QuickConnectPalette {
    store: Entity<SettingsStore>,
    query: Entity<InputState>,
    selected: usize,
    context: PaletteContext,
    search: Option<PaletteSearch>,
    _input_events: Subscription,
    _settings_updates: Subscription,
}

impl EventEmitter<QuickConnectEvent> for QuickConnectPalette {}

impl QuickConnectPalette {
    pub fn new(store: Entity<SettingsStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let language = store.read(cx).current.language;
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder(language.text(
                "Search hosts, user@host:port, or commands…",
                "搜索主机、输入 user@host:port 直连，或执行命令…",
            ))
        });
        let input_events = cx.subscribe(&query, |this, _, event, cx| match event {
            InputEvent::Change => {
                this.selected = 0;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                this.activate_selected(cx);
            }
            _ => {}
        });
        let settings_updates = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            query,
            selected: 0,
            context: PaletteContext::default(),
            search: None,
            _input_events: input_events,
            _settings_updates: settings_updates,
        }
    }

    pub fn set_context(&mut self, context: PaletteContext, cx: &mut Context<Self>) {
        self.context = context;
        if let Some(search) = &mut self.search {
            search.last_query = None;
        }
        cx.notify();
    }

    pub fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0;
        self.query.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn items(&mut self, cx: &App) -> &[PaletteItem] {
        let store = self.store.read(cx);
        let revision = store.revision();
        if self
            .search
            .as_ref()
            .is_some_and(|search| search.revision != revision)
        {
            self.search = None;
        }
        let search = self
            .search
            .get_or_insert_with(|| PaletteSearch::new(revision, &store.current));
        let value = self.query.read(cx).value();
        search.items(value.trim(), &store.current, &self.context)
    }

    fn activate_selected(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected;
        let items = self.items(cx);
        if let Some(item) = items
            .get(selected.min(items.len().saturating_sub(1)))
            .cloned()
        {
            self.activate_item(item, cx);
        }
    }

    fn activate_item(&mut self, item: PaletteItem, cx: &mut Context<Self>) {
        match item {
            PaletteItem::DirectSsh(host)
            | PaletteItem::SavedHost(host)
            | PaletteItem::RecentTarget(host) => {
                cx.emit(QuickConnectEvent::ConnectHost(host));
            }
            PaletteItem::ActiveTab(tab) => cx.emit(QuickConnectEvent::SwitchTab(tab.index)),
            PaletteItem::HerdrAgent(agent) => cx.emit(QuickConnectEvent::AttachHerdrAgent {
                target: agent.target,
                label: agent.label,
                cwd: agent.cwd,
            }),
            PaletteItem::TunnelRule { id, .. } => cx.emit(QuickConnectEvent::ToggleTunnel(id)),
            PaletteItem::Snippet(snippet) => cx.emit(QuickConnectEvent::RunSnippet(snippet)),
            PaletteItem::NewLocalTab => cx.emit(QuickConnectEvent::NewLocalTab),
            PaletteItem::NewWindow => cx.emit(QuickConnectEvent::NewWindow),
            PaletteItem::NewGitWorktree => cx.emit(QuickConnectEvent::NewGitWorktree),
            PaletteItem::SplitHorizontal => cx.emit(QuickConnectEvent::SplitHorizontal),
            PaletteItem::SplitVertical => cx.emit(QuickConnectEvent::SplitVertical),
            PaletteItem::ToggleZoomPane => cx.emit(QuickConnectEvent::ToggleZoomPane),
            PaletteItem::EqualizePanes => cx.emit(QuickConnectEvent::EqualizePanes),
            PaletteItem::ToggleBroadcastInput => {
                cx.emit(QuickConnectEvent::ToggleBroadcastInput)
            }
            PaletteItem::ClearBuffer => cx.emit(QuickConnectEvent::ClearBuffer),
            PaletteItem::ExportSessionLog => cx.emit(QuickConnectEvent::ExportSessionLog),
            PaletteItem::ZoomIn => cx.emit(QuickConnectEvent::ZoomIn),
            PaletteItem::ZoomOut => cx.emit(QuickConnectEvent::ZoomOut),
            PaletteItem::ResetZoom => cx.emit(QuickConnectEvent::ResetZoom),
            PaletteItem::ToggleFilesDrawer => cx.emit(QuickConnectEvent::ToggleFilesDrawer),
            PaletteItem::ToggleSnippetsDrawer => cx.emit(QuickConnectEvent::ToggleSnippetsDrawer),
            PaletteItem::ToggleHerdrDrawer => cx.emit(QuickConnectEvent::ToggleHerdrDrawer),
            PaletteItem::ToggleDockerDrawer => cx.emit(QuickConnectEvent::ToggleDockerDrawer),
            PaletteItem::ToggleTunnelsDrawer => cx.emit(QuickConnectEvent::ToggleTunnelsDrawer),
            PaletteItem::FindInTerminal => cx.emit(QuickConnectEvent::FindInTerminal),
            PaletteItem::JumpNextAttention => cx.emit(QuickConnectEvent::JumpNextAttention),
            PaletteItem::OpenHosts => cx.emit(QuickConnectEvent::OpenHosts),
            PaletteItem::OpenKeychain => cx.emit(QuickConnectEvent::OpenKeychain),
            PaletteItem::OpenTunnels => cx.emit(QuickConnectEvent::OpenTunnels),
            PaletteItem::OpenSnippets => cx.emit(QuickConnectEvent::OpenSnippets),
            PaletteItem::OpenSettings => cx.emit(QuickConnectEvent::OpenSettings),
            PaletteItem::ToggleThemeMode => cx.emit(QuickConnectEvent::ToggleThemeMode),
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => {
                cx.emit(QuickConnectEvent::Close);
                cx.stop_propagation();
            }
            "up" => {
                let count = self.items(cx).len();
                if count > 0 {
                    let selected = self.selected.min(count - 1);
                    self.selected = if selected == 0 {
                        count - 1
                    } else {
                        selected - 1
                    };
                    cx.notify();
                }
                cx.stop_propagation();
            }
            "down" => {
                let count = self.items(cx).len();
                if count > 0 {
                    self.selected = (self.selected.min(count - 1) + 1) % count;
                    cx.notify();
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }
}

impl Render for QuickConnectPalette {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let saved = &self.store.read(cx).current;
        let colors: Colors = saved.theme.colors_for(saved.opacity);
        let language: Language = saved.language;
        let items = self.items(cx).to_vec();
        let selected = self.selected.min(items.len().saturating_sub(1));

        let mut list = div()
            .id("quick-connect-list")
            .max_h(px(340.))
            .overflow_y_scroll()
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(2.));

        let mut last_section: Option<&'static str> = None;
        for (ix, item) in items.into_iter().enumerate() {
            let section = match &item {
                PaletteItem::DirectSsh(_) | PaletteItem::SavedHost(_) => {
                    language.text("HOSTS", "主机")
                }
                PaletteItem::RecentTarget(_) => language.text("RECENT", "最近连接"),
                PaletteItem::ActiveTab(_) => language.text("OPEN TABS", "活跃标签"),
                PaletteItem::HerdrAgent(_) => language.text("HERDR AGENTS", "HERDR 智能体"),
                PaletteItem::TunnelRule { .. } => language.text("TUNNELS", "端口隧道"),
                PaletteItem::Snippet(_) => language.text("SNIPPETS", "命令片段"),
                PaletteItem::NewLocalTab
                | PaletteItem::NewWindow
                | PaletteItem::NewGitWorktree
                | PaletteItem::SplitHorizontal
                | PaletteItem::SplitVertical
                | PaletteItem::ToggleZoomPane
                | PaletteItem::EqualizePanes
                | PaletteItem::ToggleBroadcastInput
                | PaletteItem::ClearBuffer
                | PaletteItem::ExportSessionLog
                | PaletteItem::ZoomIn
                | PaletteItem::ZoomOut
                | PaletteItem::ResetZoom
                | PaletteItem::ToggleFilesDrawer
                | PaletteItem::ToggleSnippetsDrawer
                | PaletteItem::ToggleHerdrDrawer
                | PaletteItem::ToggleDockerDrawer
                | PaletteItem::ToggleTunnelsDrawer
                | PaletteItem::FindInTerminal
                | PaletteItem::JumpNextAttention => language.text("TERMINAL", "终端与抽屉"),
                PaletteItem::OpenHosts
                | PaletteItem::OpenKeychain
                | PaletteItem::OpenTunnels
                | PaletteItem::OpenSnippets
                | PaletteItem::OpenSettings
                | PaletteItem::ToggleThemeMode => language.text("MANAGE", "管理与偏好"),
            };
            if last_section != Some(section) {
                if last_section.is_some() {
                    list = list.child(div().h(px(6.)));
                }
                list = list.child(
                    div()
                        .px(px(10.))
                        .py(px(4.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(colors.muted))
                        .child(section),
                );
                last_section = Some(section);
            }

            let is_selected = ix == selected;
            let (icon, title, subtitle, badge) = match &item {
                PaletteItem::DirectSsh(host) => (
                    Icon::Play,
                    format!(
                        "{} {}",
                        language.text("Connect:", "直连："),
                        host.endpoint()
                    ),
                    language
                        .text("Open a temporary SSH session", "建立临时 SSH 会话")
                        .to_owned(),
                    Some("SSH".to_owned()),
                ),
                PaletteItem::SavedHost(host) => (
                    host.icon.icon(),
                    host.name.clone(),
                    host.endpoint(),
                    (!host.group.is_empty()).then(|| host.group.clone()),
                ),
                PaletteItem::RecentTarget(host) => (
                    host.icon.icon(),
                    host.name.clone(),
                    language
                        .text("Reconnect without saving the host", "重新连接，不保存为主机")
                        .to_owned(),
                    Some("SSH".to_owned()),
                ),
                PaletteItem::ActiveTab(tab) => (
                    if tab.is_ssh { Icon::Server } else { Icon::Terminal },
                    tab.title.clone(),
                    tab.subtitle.clone(),
                    Some(language.text("Switch", "切换").to_owned()),
                ),
                PaletteItem::HerdrAgent(agent) => (
                    Icon::Terminal,
                    agent.label.clone(),
                    agent.cwd.clone().unwrap_or_else(|| agent.target.clone()),
                    Some(agent.status.clone()),
                ),
                PaletteItem::TunnelRule { name, summary, .. } => (
                    Icon::Network,
                    name.clone(),
                    summary.clone(),
                    Some(language.text("Toggle", "启停").to_owned()),
                ),
                PaletteItem::Snippet(snippet) => (
                    Icon::Code,
                    snippet.name.clone(),
                    snippet.command.lines().next().unwrap_or("").trim().to_owned(),
                    Some(language.text("Run", "执行").to_owned()),
                ),
                PaletteItem::NewLocalTab => (
                    Icon::Terminal,
                    language.text("New Local Terminal", "新建本地终端").to_owned(),
                    language
                        .text("Open a local shell tab", "打开本地 Shell 标签页")
                        .to_owned(),
                    Some("⌘T".to_owned()),
                ),
                PaletteItem::NewWindow => (
                    Icon::Monitor,
                    language.text("New Window", "新建窗口").to_owned(),
                    language
                        .text("Open a new independent Portus window", "打开一个独立的新工作区窗口")
                        .to_owned(),
                    Some("⌘N".to_owned()),
                ),
                PaletteItem::NewGitWorktree => (
                    Icon::Split,
                    language.text("New Git Worktree Tab…", "新建 Git Worktree 标签…").to_owned(),
                    language
                        .text("Create an isolated git worktree session", "创建隔离的 Git Worktree 会话")
                        .to_owned(),
                    Some("⇧⌘G".to_owned()),
                ),
                PaletteItem::SplitHorizontal => (
                    Icon::Split,
                    language.text("Split Pane Right", "向右分屏").to_owned(),
                    language
                        .text("Split the active pane horizontally", "将当前终端窗格水平一分为二")
                        .to_owned(),
                    Some("⌘D".to_owned()),
                ),
                PaletteItem::SplitVertical => (
                    Icon::Split,
                    language.text("Split Pane Down", "向下分屏").to_owned(),
                    language
                        .text("Split the active pane vertically", "将当前终端窗格垂直一分为二")
                        .to_owned(),
                    Some("⇧⌘D".to_owned()),
                ),
                PaletteItem::ToggleZoomPane => (
                    Icon::Monitor,
                    language.text("Toggle Split Zoom", "切换分屏最大化").to_owned(),
                    language
                        .text("Maximize active pane or restore layout", "最大化当前窗格或恢复分屏布局")
                        .to_owned(),
                    Some("⇧⌘↩".to_owned()),
                ),
                PaletteItem::EqualizePanes => (
                    Icon::LayoutGrid,
                    language.text("Equalize Splits", "均分所有窗格").to_owned(),
                    language
                        .text("Reset all split pane dividers in this tab to 50%", "将当前标签页所有分屏比例重置为均等")
                        .to_owned(),
                    Some("⌃⌘=".to_owned()),
                ),
                PaletteItem::ToggleBroadcastInput => (
                    Icon::Keyboard,
                    language.text("Toggle Broadcast Input", "开关同步广播输入").to_owned(),
                    language
                        .text("Mirror keyboard input to all panes in active tab", "将键入内容同步广播到当前标签的所有窗格")
                        .to_owned(),
                    Some("⌥⇧⌘I".to_owned()),
                ),
                PaletteItem::ClearBuffer => (
                    Icon::Trash,
                    language.text("Clear Buffer", "清空缓冲区").to_owned(),
                    language
                        .text("Clear terminal scrollback and reset screen above cursor", "清除回滚历史与光标准备区内容")
                        .to_owned(),
                    Some("⇧⌘K".to_owned()),
                ),
                PaletteItem::ExportSessionLog => (
                    Icon::Upload,
                    language.text("Export Session Log…", "导出会话日志…").to_owned(),
                    language
                        .text("Save terminal scrollback and output to a text file", "将当前终端历史与输出保存为纯文本日志")
                        .to_owned(),
                    None,
                ),
                PaletteItem::ZoomIn => (
                    Icon::Plus,
                    language.text("Zoom In Font", "增大终端字号").to_owned(),
                    language
                        .text("Temporarily increase terminal font size", "临时放大当前窗口终端字号")
                        .to_owned(),
                    Some("⌘=".to_owned()),
                ),
                PaletteItem::ZoomOut => (
                    Icon::Terminal,
                    language.text("Zoom Out Font", "减小终端字号").to_owned(),
                    language
                        .text("Temporarily decrease terminal font size", "临时缩小当前窗口终端字号")
                        .to_owned(),
                    Some("⌘-".to_owned()),
                ),
                PaletteItem::ResetZoom => (
                    Icon::Refresh,
                    language.text("Reset Font Zoom", "重置终端字号").to_owned(),
                    language
                        .text("Restore terminal font size to configured preference", "将当前窗口字号恢复为偏好设置值")
                        .to_owned(),
                    Some("⌥⌘0".to_owned()),
                ),
                PaletteItem::ToggleFilesDrawer => (
                    Icon::Folder,
                    language.text("Toggle Files Inspector", "切换文件抽屉").to_owned(),
                    language
                        .text("Browse local or remote SFTP files and git changes", "浏览本地或远端 SFTP 文件与 Git 变更")
                        .to_owned(),
                    Some("⇧⌘E".to_owned()),
                ),
                PaletteItem::ToggleSnippetsDrawer => (
                    Icon::Code,
                    language.text("Toggle Snippets Inspector", "切换命令片段抽屉").to_owned(),
                    language
                        .text("Quickly insert saved shell commands", "快速插入已保存的常用命令")
                        .to_owned(),
                    Some("⇧⌘S".to_owned()),
                ),
                PaletteItem::ToggleHerdrDrawer => (
                    Icon::Terminal,
                    language.text("Toggle Herdr Agents Inspector", "切换 Herdr 智能体抽屉").to_owned(),
                    language
                        .text("Inspect, prompt, and attach Herdr-managed AI agents", "管理、发指令并接管 Herdr 托管的 AI 智能体")
                        .to_owned(),
                    Some("⇧⌘A".to_owned()),
                ),
                PaletteItem::ToggleDockerDrawer => (
                    Icon::HardDrive,
                    language.text("Toggle Docker Inspector", "切换 Docker 抽屉").to_owned(),
                    language
                        .text("Inspect containers and stream logs on SSH host", "查看远端 SSH 主机的容器与实时日志")
                        .to_owned(),
                    None,
                ),
                PaletteItem::ToggleTunnelsDrawer => (
                    Icon::Network,
                    language.text("Toggle Port Forwarding Inspector", "切换端口转发抽屉").to_owned(),
                    language
                        .text("Manage active SSH tunnels for current host", "管理当前主机的 SSH 端口转发")
                        .to_owned(),
                    None,
                ),
                PaletteItem::FindInTerminal => (
                    Icon::Search,
                    language.text("Find in Terminal", "终端内搜索").to_owned(),
                    language
                        .text("Search scrollback output in active terminal", "在当前终端输出中搜索文本")
                        .to_owned(),
                    Some("⌘F".to_owned()),
                ),
                PaletteItem::JumpNextAttention => (
                    Icon::Terminal,
                    language.text("Next Agent Attention", "跳转待处理 Agent").to_owned(),
                    language
                        .text("Focus next terminal waiting for input", "聚焦下一个等待处理的终端会话")
                        .to_owned(),
                    Some("⇧⌘U".to_owned()),
                ),
                PaletteItem::OpenHosts => (
                    Icon::Server,
                    language.text("Hosts Manager", "主机管理").to_owned(),
                    language
                        .text("Open hosts manager tab", "打开主机管理标签页")
                        .to_owned(),
                    Some("⌘0".to_owned()),
                ),
                PaletteItem::OpenKeychain => (
                    Icon::Key,
                    language.text("Keychain", "密钥库").to_owned(),
                    language
                        .text("Manage SSH keys and saved credentials", "管理 SSH 密钥与登录凭据")
                        .to_owned(),
                    None,
                ),
                PaletteItem::OpenTunnels => (
                    Icon::Network,
                    language.text("Port Forwarding", "端口转发").to_owned(),
                    language
                        .text("Configure local and remote SSH tunnels", "配置本地与远端端口转发规则")
                        .to_owned(),
                    None,
                ),
                PaletteItem::OpenSnippets => (
                    Icon::Code,
                    language.text("Snippets", "命令片段").to_owned(),
                    language
                        .text("Edit reusable command snippets", "编辑可复用的命令片段")
                        .to_owned(),
                    None,
                ),
                PaletteItem::OpenSettings => (
                    Icon::Settings,
                    language.text("Settings…", "设置…").to_owned(),
                    language
                        .text("Open standalone preferences window", "打开独立设置窗口")
                        .to_owned(),
                    Some("⌘,".to_owned()),
                ),
                PaletteItem::ToggleThemeMode => (
                    Icon::Palette,
                    language.text("Switch Dark / Light Theme", "切换深色 / 浅色主题").to_owned(),
                    language
                        .text("Instantly toggle between dark and light appearance", "一键切换深色与浅色外观")
                        .to_owned(),
                    None,
                ),
            };

            list = list.child(
                Button::new(("palette-item", ix))
                    .ghost()
                    .relative()
                    .w_full()
                    .h(px(42.))
                    .px(px(10.))
                    .rounded(px(11.))
                    .border_1()
                    .border_color(if is_selected {
                        colors.glass_rim()
                    } else {
                        transparent_black().into()
                    })
                    .bg(if is_selected {
                        colors.glass_active_pill()
                    } else {
                        transparent_black().into()
                    })
                    .justify_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .size(px(26.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(colors.glass_capsule_bg())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon.render(
                                px(13.),
                                if is_selected {
                                    colors.foreground
                                } else {
                                    colors.secondary
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(px(1.))
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .font_weight(if is_selected {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(rgb(colors.foreground))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.muted))
                                    .child(subtitle),
                            ),
                    )
                    .children(badge.map(|badge| {
                        div()
                            .px(px(7.))
                            .py(px(1.5))
                            .rounded_full()
                            .bg(colors.glass_capsule_bg())
                            .border_1()
                            .border_color(colors.glass_rim())
                            .text_size(px(10.))
                            .text_color(rgb(colors.secondary))
                            .child(badge)
                    }))
                    .children(is_selected.then(|| {
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(colors.secondary))
                            .child("↵")
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.activate_item(item.clone(), cx);
                    })),
            );
        }

        let footer_hint = |key: &'static str, label: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(
                    div()
                        .px(px(6.5))
                        .py(px(1.5))
                        .rounded_full()
                        .bg(colors.glass_capsule_bg())
                        .border_1()
                        .border_color(colors.glass_rim())
                        .text_size(px(10.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(colors.secondary))
                        .child(key),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(colors.muted))
                        .child(label),
                )
        };

        div()
            .id("quick-connect-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(colors.overlay_backdrop())
            .flex()
            .items_start()
            .justify_center()
            .pt(px(64.))
            .pb(px(32.))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(QuickConnectEvent::Close)))
            .child(
                div()
                    .id("quick-connect-card")
                    .w(px(560.))
                    .max_w(px(560.))
                    .max_h(px(470.))
                    .rounded(px(20.))
                    .bg(colors.popover_bg())
                    .border_1()
                    .border_color(colors.glass_rim_strong())
                    .shadow_2xl()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px(px(16.))
                            .py(px(12.))
                            .border_b_1()
                            .border_color(colors.hairline())
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.query)
                                        .appearance(false)
                                        .text_xs()
                                        .prefix(Icon::Search.render(px(15.), colors.secondary))
                                        .cleanable(true),
                                ),
                            )
                            .children(Keystroke::parse("escape").ok().map(Kbd::new)),
                    )
                    .child(list)
                    .child(
                        div()
                            .px(px(16.))
                            .py(px(9.))
                            .bg(colors.glass_capsule_bg())
                            .border_t_1()
                            .border_color(colors.hairline())
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.))
                                    .child(footer_hint("↑↓", language.text("Navigate", "选择")))
                                    .child(footer_hint("↵", language.text("Open", "打开")))
                                    .child(footer_hint("Esc", language.text("Close", "关闭"))),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(colors.muted))
                                    .child(language.text(
                                        "Type user@host:port to connect",
                                        "支持输入 user@host:port 直连",
                                    )),
                            ),
                    ),
            )
    }
}

pub fn parse_quick_ssh(raw: &str) -> Option<HostProfile> {
    let trimmed = raw.trim();
    let trimmed = trimmed.strip_prefix("ssh ").map(str::trim).unwrap_or(trimmed);
    let trimmed = trimmed.strip_prefix("ssh://").unwrap_or(trimmed);
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return None;
    }

    let (username, endpoint) = match trimmed.split_once('@') {
        Some((user, rest)) if !user.is_empty() && !rest.is_empty() => (user.to_owned(), rest),
        Some(_) => return None,
        None => {
            // Require explicit '@' or a host with a dot/colon so casual words don't trigger Quick Connect.
            if !trimmed.contains('.') && !trimmed.contains(':') {
                return None;
            }
            let default_user = std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .unwrap_or_else(|_| "root".into());
            (default_user, trimmed)
        }
    };

    let (address, port) = if let Some(rest) = endpoint.strip_prefix('[') {
        let (addr, after) = rest.split_once(']')?;
        let port = if let Some(port_str) = after.strip_prefix(':') {
            port_str.parse::<u16>().ok().filter(|p| *p != 0)?
        } else if after.is_empty() {
            22
        } else {
            return None;
        };
        (addr.to_owned(), port)
    } else if endpoint.matches(':').count() == 1 {
        let (addr, port_str) = endpoint.rsplit_once(':')?;
        let port = port_str.parse::<u16>().ok().filter(|p| *p != 0)?;
        (addr.to_owned(), port)
    } else {
        (endpoint.to_owned(), 22)
    };

    if address.is_empty() || address.chars().any(char::is_control) {
        return None;
    }

    Some(HostProfile {
        id: 0,
        name: format!("{username}@{address}"),
        protocol: HostProtocol::Ssh,
        icon: HostIcon::Server,
        address,
        username,
        port,
        baud_rate: 115200,
        keychain_id: None,
        identity_file: String::new(),
        password: String::new(),
        jump_host: String::new(),
        jump_host_id: None,
        jump_relay_command: String::new(),
        jump_relay_keychain_id: None,
        jump_relay_password: String::new(),
        group: String::new(),
        tags: Vec::new(),
        last_connected: None,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::parse_quick_ssh;

    #[test]
    fn indexed_search_keeps_stable_ranking_and_matches_across_fields() {
        use super::{PaletteItem, PaletteSearch, Settings};

        let template = parse_quick_ssh("ops@host.example").unwrap();
        let settings = Settings {
            hosts: (1..=12)
                .map(|id| {
                    let mut host = template.clone();
                    host.id = id;
                    host.name = "Édge".into();
                    host.group = "Production".into();
                    host.tags = vec!["Bastion".into()];
                    host.last_connected = (id >= 10).then_some(25);
                    host
                })
                .collect(),
            ..Settings::default()
        };
        let mut search = PaletteSearch::new(0, &settings);
        let hosts = |items: &[PaletteItem]| {
            items
                .iter()
                .filter_map(|item| match item {
                    PaletteItem::SavedHost(host) => Some(host.id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let ctx = super::PaletteContext::default();
        let query = "ÉDGE HOST.EXAMPLE PROD BASTION";
        let expected = [10, 11, 12, 1, 2, 3, 4, 5];
        assert_eq!(hosts(search.items(query, &settings, &ctx)), expected);
        assert_eq!(hosts(search.items(query, &settings, &ctx)), expected);
        assert!(hosts(search.items("production unknown", &settings, &ctx)).is_empty());
        assert_eq!(hosts(search.items("", &settings, &ctx)), expected);
    }

    #[test]
    fn recent_targets_are_offered_unless_the_query_already_is_that_target() {
        use super::{PaletteItem, PaletteSearch, Settings};

        let settings = Settings {
            recent_connections: vec![
                "deploy@prod.example.com:2222".into(),
                "ops@[2001:db8::1]:2200".into(),
                "not a target".into(),
            ],
            ..Settings::default()
        };
        let mut search = PaletteSearch::new(0, &settings);
        fn recents<'a>(items: &'a [PaletteItem]) -> Vec<&'a str> {
            items
                .iter()
                .filter_map(|item| match item {
                    PaletteItem::RecentTarget(host) => Some(host.name.as_str()),
                    _ => None,
                })
                .collect()
        }
        fn has_direct(items: &[PaletteItem]) -> bool {
            items
                .iter()
                .any(|item| matches!(item, PaletteItem::DirectSsh(_)))
        }

        let ctx = super::PaletteContext::default();
        // An empty query offers every parseable recent target, most recent first.
        let items = search.items("", &settings, &ctx);
        assert_eq!(
            recents(items),
            ["deploy@prod.example.com:2222", "ops@[2001:db8::1]:2200"]
        );
        assert!(!has_direct(items));
        // Part of a target narrows the list...
        assert_eq!(
            recents(search.items("prod 2222", &settings, &ctx)),
            ["deploy@prod.example.com:2222"]
        );
        assert!(recents(search.items("nothing-matches", &settings, &ctx)).is_empty());
        // ...and the exact target is offered once, as a direct connection.
        let items = search.items("deploy@prod.example.com:2222", &settings, &ctx);
        assert!(has_direct(items));
        assert!(recents(items).is_empty());
    }

    #[test]
    fn parses_quick_ssh_targets() {
        let a = parse_quick_ssh("deploy@prod.example.com:2222").unwrap();
        assert_eq!(a.username, "deploy");
        assert_eq!(a.address, "prod.example.com");
        assert_eq!(a.port, 2222);

        let b = parse_quick_ssh("ssh ops@[2001:db8::1]:2200").unwrap();
        assert_eq!(b.username, "ops");
        assert_eq!(b.address, "2001:db8::1");
        assert_eq!(b.port, 2200);

        assert!(parse_quick_ssh("settings").is_none());
        assert!(parse_quick_ssh("root@host:0").is_none());
    }
}
