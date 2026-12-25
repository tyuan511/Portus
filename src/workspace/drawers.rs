use std::collections::BTreeMap;

use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
    }, div, prelude::FluentBuilder as _, px, rgb, transparent_black,
};

use super::types::{DockerFilter, RightDrawer, VaultSection, compact_uptime, tele_bar, vault_nav_item};
use super::Workspace;
use crate::icons::Icon;
use crate::settings::{HostProfile, HostProtocol, Language};
use crate::ssh::ServerTelemetry;
use crate::theme::Colors;

impl Workspace {
    /// The one-time pointer a fresh profile gets: how to reach a server,
    /// open another tab, and change settings. It leaves with the first
    /// keystroke.
    pub(super) fn first_run_hint(&self, colors: Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        let keys = |id: &str, fallback: &str| {
            self.settings
                .read(cx)
                .current
                .shortcuts
                .iter()
                .find(|binding| binding.id == id)
                .map_or_else(|| fallback.to_owned(), |binding| binding.keys.clone())
        };
        let items = [
            (
                keys("cmdk", "⌘K"),
                language.text("Connect to a server", "连接服务器"),
            ),
            (
                keys("new_tab", "⌘T"),
                language.text("New tab", "新建标签"),
            ),
            (keys("settings", "⌘,"), language.text("Settings", "设置")),
        ];
        div()
            .id("first-run-hint")
            .absolute()
            .top(px(72.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                // The strip covers the terminal's top: hand a click back to it.
                if let Some(terminal) = this.active_terminal() {
                    terminal.read(cx).focus_handle().focus(window, cx);
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(18.))
                    .px(px(16.))
                    .py(px(10.))
                    .rounded(px(14.))
                    .bg(colors.popover_bg())
                    .border_1()
                    .border_color(colors.glass_rim())
                    .shadow_lg()
                    .children(items.into_iter().map(|(keys, label)| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(
                                div()
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(6.))
                                    .bg(colors.accent_soft())
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(colors.foreground))
                                    .child(keys),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(colors.secondary))
                                    .child(label),
                            )
                    })),
            )
    }

    pub(super) fn vault_sidebar(&self, colors: Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let saved = &self.settings.read(cx).current;
        let language = saved.language;
        let hosts_count = saved.hosts.len();
        let kc_count = saved.keychain.len();
        let tunnels_count = saved.tunnels.len();
        let snippets_count = saved.snippets.len();

        let mut group_counts: BTreeMap<String, usize> = BTreeMap::new();
        for h in &saved.hosts {
            let g = h.group.trim();
            if !g.is_empty() {
                *group_counts.entry(g.to_owned()).or_insert(0) += 1;
            }
        }

        let dot_palette = [colors.success, colors.accent, colors.warning(), 0xbf5af2];

        div()
            .w(px(204.))
            .flex_shrink_0()
            .h_full()
            .bg(colors.content_bg(self.opacity))
            .p(px(8.))
            .pr_0()
            .flex()
            .child(
                div()
                    .size_full()
                    .rounded(px(16.))
                    .bg(colors.glass_island_bg(self.opacity))
                    .border_1()
                    .border_color(colors.glass_rim())
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
            .child(
                div()
                    .px(px(6.))
                    .pt(px(2.))
                    .pb(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(crate::icons::app_logo(px(26.)))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.foreground))
                            .child("Portus"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .px(px(8.))
                            .pb(px(4.))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.muted))
                            .child(language.text("RESOURCES", "资源")),
                    )
                    .child(
                        vault_nav_item(
                            "vnav-hosts",
                            Icon::Server,
                            language.text("Hosts", "主机"),
                            Some(hosts_count.to_string()),
                            self.vault_section == VaultSection::Hosts && self.selected_group.is_none(),
                            colors,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.vault_section = VaultSection::Hosts;
                            this.selected_group = None;
                            this.ensure_hosts(window, cx)
                                .update(cx, |h, cx| h.set_group_filter(None, cx));
                            cx.notify();
                        })),
                    )
                    .child(
                        vault_nav_item(
                            "vnav-keychain",
                            Icon::Key,
                            language.text("Keychain", "密钥库"),
                            Some(kc_count.to_string()),
                            self.vault_section == VaultSection::Keychain,
                            colors,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vault_section = VaultSection::Keychain;
                            cx.notify();
                        })),
                    )
                    .child(
                        vault_nav_item(
                            "vnav-tunnels",
                            Icon::Network,
                            language.text("Port Forwarding", "端口转发"),
                            Some(tunnels_count.to_string()),
                            self.vault_section == VaultSection::Tunnels,
                            colors,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vault_section = VaultSection::Tunnels;
                            cx.notify();
                        })),
                    )
                    .child(
                        vault_nav_item(
                            "vnav-snippets",
                            Icon::Code,
                            language.text("Snippets", "命令片段"),
                            Some(snippets_count.to_string()),
                            self.vault_section == VaultSection::Snippets,
                            colors,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vault_section = VaultSection::Snippets;
                            cx.notify();
                        })),
                    ),
            )
            .children((!group_counts.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .px(px(8.))
                            .pb(px(4.))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.muted))
                            .child(language.text("GROUPS", "分组")),
                    )
                    .children(group_counts.into_iter().enumerate().map(|(i, (name, count))| {
                        let dot = dot_palette[i % dot_palette.len()];
                        let active = self.vault_section == VaultSection::Hosts
                            && self.selected_group.as_deref() == Some(name.as_str());
                        let group_click = name.clone();
                        div()
                            .id(("vgroup", i))
                            .h(px(28.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .bg(if active {
                                colors.accent_soft()
                            } else {
                                transparent_black().into()
                            })
                            .hover(|s| s.bg(colors.surface_hover_glass()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.vault_section = VaultSection::Hosts;
                                let next = if this.selected_group.as_deref() == Some(&group_click) {
                                    None
                                } else {
                                    Some(group_click.clone())
                                };
                                this.selected_group = next.clone();
                                this.ensure_hosts(window, cx)
                                    .update(cx, |h, cx| h.set_group_filter(next, cx));
                                cx.notify();
                            }))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(dot)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .text_color(rgb(if active {
                                        colors.accent
                                    } else {
                                        colors.secondary
                                    }))
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.muted))
                                    .child(count.to_string()),
                            )
                    }))
            }))
            .child(
                div()
                    .mt_auto()
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(colors.hairline())
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        vault_nav_item(
                            "vnav-settings",
                            Icon::Settings,
                            language.text("Settings…", "设置…"),
                            {
                                let mcp_pending = self.mcp_monitor.pending_count();
                                if mcp_pending > 0 {
                                    Some(mcp_pending.to_string())
                                } else {
                                    self.updater
                                        .status()
                                        .has_pending_update()
                                        .then(|| "↑".to_owned())
                                }
                            },
                            false,
                            colors,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_settings(window, cx);
                        })),
                    ),
            ),
            )
    }

    pub(super) fn inspector_switcher(
        &self,
        colors: Colors,
        can_sftp: bool,
        is_ssh: bool,
        has_host: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let language = self.language;
        let current = self.right_drawer;

        let tab_btn = |id: &'static str,
                       kind: RightDrawer,
                       icon: Icon,
                       label: &'static str,
                       active: bool| {
            div()
                .id(id)
                .h(px(24.))
                .px(px(8.))
                .rounded_full()
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(4.))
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
                .text_size(px(11.))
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
                .child(icon.render(
                    px(11.5),
                    if active {
                        colors.foreground
                    } else {
                        colors.secondary
                    },
                ))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.right_drawer == Some(kind) {
                        return;
                    }
                    if kind == RightDrawer::Tunnels {
                        this.toggle_tunnels_drawer(window, cx);
                    } else {
                        this.toggle_right_drawer(kind, window, cx);
                    }
                }))
        };

        div()
            .h(px(38.))
            .px(px(8.))
            .border_b_1()
            .border_color(colors.hairline())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .p(px(2.))
                    .rounded_full()
                    .bg(colors.glass_capsule_bg())
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .overflow_hidden()
                    .children(can_sftp.then(|| {
                        tab_btn(
                            "insp-tab-files",
                            RightDrawer::Files,
                            Icon::Folder,
                            language.text("Files", "文件"),
                            current == Some(RightDrawer::Files),
                        )
                    }))
                    .child(tab_btn(
                        "insp-tab-snippets",
                        RightDrawer::Snippets,
                        Icon::Code,
                        language.text("Snippets", "片段"),
                        current == Some(RightDrawer::Snippets),
                    ))
                    .child(tab_btn(
                        "insp-tab-herdr",
                        RightDrawer::Herdr,
                        Icon::Terminal,
                        "Herdr",
                        current == Some(RightDrawer::Herdr),
                    ))
                    .children(is_ssh.then(|| {
                        tab_btn(
                            "insp-tab-docker",
                            RightDrawer::Docker,
                            Icon::HardDrive,
                            "Docker",
                            current == Some(RightDrawer::Docker),
                        )
                    }))
                    .children(has_host.then(|| {
                        tab_btn(
                            "insp-tab-tunnels",
                            RightDrawer::Tunnels,
                            Icon::Network,
                            language.text("Tunnels", "隧道"),
                            current == Some(RightDrawer::Tunnels),
                        )
                    })),
            )
            .child(
                div()
                    .id("insp-close-btn")
                    .size(px(24.))
                    .flex_shrink_0()
                    .rounded_full()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(colors.glass_hover_pill()))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_file_drawer(window, cx);
                        this.right_drawer = None;
                        cx.notify();
                    }))
                    .child(Icon::Close.render(px(11.), colors.secondary)),
            )
    }

    pub(super) fn snippets_drawer(&self, colors: Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.language;
        let snippets = self.settings.read(cx).current.snippets.clone();

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("snip-drawer-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .when(snippets.is_empty(), |el| {
                        el.child(
                            div()
                                .py(px(24.))
                                .text_center()
                                .text_size(px(11.5))
                                .text_color(rgb(colors.muted))
                                .child(language.text("No saved snippets", "暂无命令片段")),
                        )
                    })
                    .children(snippets.into_iter().map(|s| {
                        let id = s.id;
                        let snippet_run = s.clone();
                        div()
                            .id(("sd-item", id))
                            .p(px(10.))
                            .rounded(px(12.))
                            .cursor_pointer()
                            .bg(colors.glass_capsule_bg())
                            .border_1()
                            .border_color(colors.glass_rim())
                            .hover(|st| {
                                st.bg(colors.glass_hover_pill())
                                    .border_color(colors.glass_rim_strong())
                            })
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.run_snippet(&snippet_run, window, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(colors.foreground))
                                            .truncate()
                                            .child(s.name),
                                    )
                                    .children((!s.group.is_empty()).then(|| {
                                        div()
                                            .px(px(5.))
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(colors.surface_active_glass())
                                            .text_size(px(9.5))
                                            .text_color(rgb(colors.secondary))
                                            .child(s.group)
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.secondary))
                                    .truncate()
                                    .child(s.command),
                            )
                    })),
            )
    }

    pub(super) fn tunnels_drawer(
        &mut self,
        host: &HostProfile,
        colors: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let language = self.language;
        let host_id = host.id;
        let host_name = host.name.clone();
        let body = self.ensure_tunnels(window, cx).update(cx, |tunnels, cx| {
            tunnels.render_host_drawer_body(host, colors, language, cx)
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.))
                    .px(px(10.))
                    .border_b_1()
                    .border_color(colors.hairline())
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(colors.muted))
                            .truncate()
                            .child(host_name),
                    )
                    .children((host.protocol == HostProtocol::Ssh).then(|| {
                        Button::new("add-tunnel-drawer-btn")
                            .ghost()
                            .xsmall()
                            .icon(Icon::Plus)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.ensure_tunnels(window, cx).update(cx, |t, cx| {
                                    t.edit_rule_for_host(None, host_id, window, cx);
                                });
                                cx.notify();
                            }))
                    })),
            )
            .child(body)
    }

    pub(super) fn docker_drawer(
        &self,
        host_name: &str,
        telemetry: Option<&ServerTelemetry>,
        colors: Colors,
        language: Language,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let containers = telemetry.map(|t| t.containers.as_slice()).unwrap_or(&[]);
        let running_count = containers.iter().filter(|c| c.running).count();
        let stopped_count = containers.len().saturating_sub(running_count);
        let filtered: Vec<_> = containers
            .iter()
            .filter(|c| match self.docker_filter {
                DockerFilter::All => true,
                DockerFilter::Running => c.running,
                DockerFilter::Stopped => !c.running,
            })
            .collect();

        let filter_btn = |id: &'static str, kind: DockerFilter, label: String| {
            let active = self.docker_filter == kind;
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
                    this.docker_filter = kind;
                    cx.notify();
                }))
                .child(label)
        };

        let _ = host_name;
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("docker-drawer-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(7.))
                            .rounded(px(11.))
                            .bg(colors.glass_capsule_bg())
                            .border_1()
                            .border_color(colors.glass_rim())
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(11.))
                            .text_color(rgb(colors.secondary))
                            .child(format!(
                                "{} {} · {} {} · {} {}",
                                language.text("Total", "共"),
                                containers.len(),
                                running_count,
                                language.text("running", "运行中"),
                                stopped_count,
                                language.text("stopped", "已停止")
                            ))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(colors.muted))
                                    .child(language.text("Interactive", "容器控制")),
                            ),
                    )
                    .child(
                        div()
                            .p(px(2.))
                            .rounded(px(7.))
                            .bg(colors.surface_glass())
                            .border_1()
                            .border_color(colors.hairline())
                            .flex()
                            .gap(px(2.))
                            .child(filter_btn(
                                "dk-all",
                                DockerFilter::All,
                                format!("{} ({})", language.text("All", "全部"), containers.len()),
                            ))
                            .child(filter_btn(
                                "dk-run",
                                DockerFilter::Running,
                                format!("{} ({running_count})", language.text("Running", "运行中")),
                            ))
                            .child(filter_btn(
                                "dk-stop",
                                DockerFilter::Stopped,
                                format!("{} ({stopped_count})", language.text("Stopped", "已停止")),
                            )),
                    )
                    .children(filtered.is_empty().then(|| {
                        div()
                            .py(px(28.))
                            .text_center()
                            .text_size(px(12.))
                            .text_color(rgb(colors.muted))
                            .child(if telemetry.is_none() {
                                language.text("Collecting container telemetry…", "正在采集容器状态…")
                            } else {
                                language.text("No Docker containers found", "未检测到 Docker 容器")
                            })
                    }))
                    .children(filtered.into_iter().enumerate().map(|(idx, c)| {
                        let dot_color = if c.running { colors.success } else { colors.muted };
                        let meta_line = if c.ports.is_empty() {
                            c.image.clone()
                        } else {
                            format!("{} · {}", c.image, c.ports)
                        };
                        let cpu_text = if c.running {
                            format!("{:.1}%", c.cpu_pct)
                        } else {
                            "—".into()
                        };
                        let mem_text = if c.running {
                            c.mem_used.clone()
                        } else {
                            "—".into()
                        };
                        let cpu_bar_w = if c.running {
                            (c.cpu_pct * 2.0).clamp(2.0, 100.0)
                        } else {
                            0.0
                        };
                        let mem_bar_w = if c.running {
                            c.mem_pct.clamp(2.0, 100.0)
                        } else {
                            0.0
                        };
                        let log_host = host_name.to_owned();
                        let log_name = c.name.clone();
                        let log_running = c.running;
                        let exec_name = c.name.clone();
                        let action_name = c.name.clone();
                        let restart_name = c.name.clone();
                        let exposed_ports = parse_docker_host_ports(&c.ports);
                        let host_id_for_ports = self
                            .active_terminal()
                            .and_then(|t| t.read(cx).host_profile().map(|h| h.id))
                            .filter(|&id| id > 0);
                        let port_buttons: Vec<_> = if let Some(hid) = host_id_for_ports {
                            let cname = c.name.clone();
                            exposed_ports
                                .into_iter()
                                .take(3)
                                .map(|port| {
                                    let lbl = format!("docker:{cname}:{port}");
                                    Button::new(("dk-fwd", idx * 100 + usize::from(port)))
                                        .outline()
                                        .xsmall()
                                        .icon(Icon::Network)
                                        .label(format!(":{port}"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.ensure_tunnels(window, cx).update(cx, |t, cx| {
                                                t.quick_forward_local_port(
                                                    hid,
                                                    port,
                                                    lbl.clone(),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }))
                                })
                                .collect()
                        } else {
                            Vec::new()
                        };

                        div()
                            .p(px(9.))
                            .rounded(px(8.))
                            .bg(colors.surface_glass())
                            .border_1()
                            .border_color(colors.hairline())
                            .flex()
                            .flex_col()
                            .gap(px(5.))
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
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .size(px(6.5))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(rgb(dot_color)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(colors.foreground))
                                                    .truncate()
                                                    .child(c.name.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(3.))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(rgb(colors.muted))
                                                    .child(c.status.clone()),
                                            )
                                            .child(
                                                Button::new(("dk-logs", idx))
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(Icon::List)
                                                    .label(language.text("Logs", "日志"))
                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                        this.open_docker_logs(
                                                            log_host.clone(),
                                                            log_name.clone(),
                                                            log_running,
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(colors.secondary))
                                    .truncate()
                                    .child(meta_line),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(4.))
                                    .children(c.running.then(|| {
                                        Button::new(("dk-exec", idx))
                                            .outline()
                                            .xsmall()
                                            .icon(Icon::Terminal)
                                            .label("Shell")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                let quoted = shell_words::quote(&exec_name);
                                                let cmd = format!(
                                                    "DK=''; if docker ps >/dev/null 2>&1; then DK='docker'; elif sudo -n docker ps >/dev/null 2>&1; then DK='sudo -n docker'; fi; \
                                                     [ -n \"$DK\" ] && $DK exec -it {quoted} sh -c 'command -v bash >/dev/null && exec bash || exec sh'\n"
                                                );
                                                if let Some(term) = this.active_terminal() {
                                                    term.update(cx, |t, cx| {
                                                        t.send_bytes(cmd.as_bytes(), cx);
                                                        t.focus_handle().focus(window, cx);
                                                    });
                                                }
                                            }))
                                    }))
                                    .children(c.running.then(|| {
                                        Button::new(("dk-restart", idx))
                                            .ghost()
                                            .xsmall()
                                            .icon(Icon::Refresh)
                                            .label(language.text("Restart", "重启"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                let name = restart_name.clone();
                                                this.run_docker_container_action(
                                                    name, "restart", window, cx,
                                                );
                                            }))
                                    }))
                                    .child({
                                        let verb = if c.running { "stop" } else { "start" };
                                        let label = if c.running {
                                            language.text("Stop", "停止")
                                        } else {
                                            language.text("Start", "启动")
                                        };
                                        Button::new(("dk-power", idx))
                                            .ghost()
                                            .xsmall()
                                            .icon(if c.running { Icon::Close } else { Icon::Play })
                                            .label(label)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.run_docker_container_action(
                                                    action_name.clone(),
                                                    verb,
                                                    window,
                                                    cx,
                                                );
                                            }))
                                    })
                                    .children(port_buttons),
                            )
                            .child(
                                div()
                                    .pt(px(5.))
                                    .border_t_1()
                                    .border_color(colors.hairline())
                                    .flex()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .text_size(px(10.5))
                                                    .child(div().text_color(rgb(colors.secondary)).child("CPU"))
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(rgb(colors.foreground))
                                                            .child(cpu_text),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .h(px(4.))
                                                    .w_full()
                                                    .rounded_full()
                                                    .bg(colors.surface_active_glass())
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .h_full()
                                                            .rounded_full()
                                                            .bg(rgb(colors.accent))
                                                            .w(gpui_kit::relative(cpu_bar_w / 100.0)),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .text_size(px(10.5))
                                                    .child(div().text_color(rgb(colors.secondary)).child("MEM"))
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(rgb(colors.foreground))
                                                            .child(mem_text),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .h(px(4.))
                                                    .w_full()
                                                    .rounded_full()
                                                    .bg(colors.surface_active_glass())
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .h_full()
                                                            .rounded_full()
                                                            .bg(rgb(colors.success))
                                                            .w(gpui_kit::relative(mem_bar_w / 100.0)),
                                                    ),
                                            ),
                                    ),
                            )
                    })),
            )
    }

    pub(super) fn telemetry_popover(
        &self,
        host_name: &str,
        tele: &ServerTelemetry,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mem_pct = if tele.mem_total_mb > 0 {
            ((tele.mem_used_mb * 100) / tele.mem_total_mb).min(100) as f32
        } else {
            0.0
        };
        let mem_label = format!(
            "{:.1} / {:.1} GB",
            tele.mem_used_mb as f64 / 1024.0,
            tele.mem_total_mb as f64 / 1024.0
        );
        let sub_text = {
            let uptime = compact_uptime(&tele.uptime);
            if uptime.is_empty() {
                format!("{}ms", tele.latency_ms)
            } else {
                format!("up {uptime} · {}ms", tele.latency_ms)
            }
        };

        let card = div()
            .id("telemetry-popover")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .top(px(46.))
            .right(px(10.))
            .w(px(304.))
            .p(px(15.))
            .rounded(px(18.))
            .bg(colors.popover_bg())
            .border_1()
            .border_color(colors.glass_rim_strong())
            .shadow_2xl()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.foreground))
                            .child(format!("{host_name} {}", self.language.text("Telemetry", "实时监控"))),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w(px(165.))
                            .truncate()
                            .text_size(px(10.5))
                            .text_color(rgb(colors.muted))
                            .child(sub_text),
                    ),
            )
            .child(tele_bar("CPU", &format!("{}%", tele.cpu_pct), f32::from(tele.cpu_pct), colors.accent, colors))
            .child(tele_bar("Memory", &mem_label, mem_pct, colors.success, colors))
            .child(tele_bar(
                "Disk /",
                &format!("{}% ({})", tele.disk_pct, tele.disk_used),
                f32::from(tele.disk_pct),
                colors.warning(),
                colors,
            ))
            .child(
                div()
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(colors.hairline())
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.))
                    .child(div().text_color(rgb(colors.muted)).child("Load Average"))
                    .child(
                        div()
                            .text_color(rgb(colors.foreground))
                            .child(if tele.load_avg.is_empty() {
                                "—".to_owned()
                            } else {
                                tele.load_avg.clone()
                            }),
                    ),
            );

        div()
            .id("telemetry-popover-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.telemetry_open = false;
                    cx.notify();
                }),
            )
            .child(card)
    }

    pub(super) fn run_docker_container_action(
        &mut self,
        container: String,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(term) = self.active_terminal() else {
            return;
        };
        let lang = self.language;
        let run_now = move |term: gpui_kit::Entity<crate::terminal::TerminalSession>,
                            container: String,
                            window: &mut Window,
                            cx: &mut Context<Workspace>| {
            let quoted = shell_words::quote(&container);
            let cmd = format!(
                "DK=''; if docker ps >/dev/null 2>&1; then DK='docker'; elif sudo -n docker ps >/dev/null 2>&1; then DK='sudo -n docker'; fi; \
                 if [ -z \"$DK\" ]; then echo 'Docker unavailable' >&2; exit 1; else $DK {action} -- {quoted} 2>&1; fi"
            );
            let Some(rx) = term.read(cx).exec_ssh_command(cmd) else {
                crate::notify::error(
                    lang.text("SSH session is not connected.", "SSH 会话未连接。"),
                    window,
                    cx,
                );
                return;
            };
            cx.spawn_in(window, async move |_, cx| {
                let res = rx
                    .await
                    .unwrap_or_else(|_| Err("SSH channel closed".into()));
                let _ = cx.update(|window, cx| match res {
                    Ok(_) => crate::notify::success(
                        format!("docker {action} {container}"),
                        window,
                        cx,
                    ),
                    Err(err) => crate::notify::error(err, window, cx),
                });
            })
            .detach();
        };

        if matches!(action, "stop" | "restart") {
            let title = if action == "stop" {
                lang.text("Stop Container", "停止容器")
            } else {
                lang.text("Restart Container", "重启容器")
            };
            let detail = format!("docker {action} {container}?");
            let confirm_lbl = if action == "stop" {
                lang.text("Stop", "停止")
            } else {
                lang.text("Restart", "重启")
            };
            let entity = cx.entity().downgrade();
            crate::notify::confirm(
                title,
                detail,
                confirm_lbl,
                move |window, cx| {
                    let _ = entity.update(cx, |_, cx| {
                        run_now(term.clone(), container.clone(), window, cx);
                    });
                },
                window,
                cx,
            );
        } else {
            run_now(term, container, window, cx);
        }
    }
}

fn parse_docker_host_ports(raw: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    for segment in raw.split(',') {
        let Some((lhs, _)) = segment.split_once("->") else {
            continue;
        };
        if let Some((_, port_str)) = lhs.trim().rsplit_once(':')
            && let Ok(port) = port_str.trim().parse::<u16>()
            && port > 0
            && !ports.contains(&port)
        {
            ports.push(port);
        }
    }
    ports
}
