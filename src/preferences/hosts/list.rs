use std::ops::Range;
use std::rc::Rc;

use gpui_kit::{
    App, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement as _, ScrollStrategy, StatefulInteractiveElement as _,
    Styled as _,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    div, px, rgb, transparent_black, uniform_list,
};

use crate::settings::{HostProfile, HostProtocol, Language, Settings};
use crate::ssh::supports_sftp;

use super::{Colors, HostsEvent, HostsPage, Icon};

const HOST_ROW_HEIGHT: f32 = 39.;

pub(super) struct FilteredHosts {
    revision: u64,
    group: Option<String>,
    protocol: Option<HostProtocol>,
    query: String,
    indices: Rc<[usize]>,
}

impl HostsPage {
    pub(super) fn filtered_host_indices(&mut self, cx: &App) -> Rc<[usize]> {
        let store = self.store.read(cx);
        let revision = store.revision();
        if let Some(cached) = &self.filtered_host_cache {
            if cached.group == self.group_filter
                && cached.protocol == self.proto_filter
                && cached.query == self.search_query
            {
                if cached.revision == revision {
                    return Rc::clone(&cached.indices);
                }
            } else {
                self.host_list_scroll
                    .scroll_to_item_strict(0, ScrollStrategy::Top);
            }
        }
        let query = self.search_query.trim().to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        let indices: Rc<[_]> = store
            .current
            .hosts
            .iter()
            .enumerate()
            .filter_map(|(index, host)| {
                if self
                    .group_filter
                    .as_deref()
                    .is_some_and(|group| host.group.trim() != group)
                    || self
                        .proto_filter
                        .is_some_and(|proto| host.protocol != proto)
                {
                    return None;
                }
                if !terms.is_empty() {
                    let text = format!(
                        "{} {} {} {}",
                        host.name,
                        host.endpoint(),
                        host.group,
                        host.tags.join(" ")
                    )
                    .to_lowercase();
                    if !terms.iter().all(|&term| text.contains(term)) {
                        return None;
                    }
                }
                Some(index)
            })
            .collect();
        self.filtered_host_cache = Some(FilteredHosts {
            revision,
            group: self.group_filter.clone(),
            protocol: self.proto_filter,
            query: self.search_query.clone(),
            indices: Rc::clone(&indices),
        });
        indices
    }

    pub(super) fn render_host_list(
        &self,
        hosts: Rc<[usize]>,
        revision: u64,
        colors: Colors,
        language: Language,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(10.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(colors.hairline())
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(colors.muted))
                    .child(
                        div()
                            .w(px(180.))
                            .flex_shrink_0()
                            .pr(px(8.))
                            .child(language.text("Name", "名称")),
                    )
                    .child(
                        div()
                            .w(px(74.))
                            .flex_shrink_0()
                            .child(language.text("Protocol", "协议")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pr(px(8.))
                            .child(language.text("Endpoint", "连接地址")),
                    )
                    .child(
                        div()
                            .w(px(140.))
                            .flex_shrink_0()
                            .pr(px(8.))
                            .child(language.text("Auth", "密钥 / 凭证")),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .flex_shrink_0()
                            .pr(px(8.))
                            .child(language.text("Group", "分组")),
                    )
                    .child(div().w(px(68.)).flex_shrink_0()),
            )
            .child(
                uniform_list(
                    "host-list-rows",
                    hosts.len(),
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        let store = this.store.read(cx);
                        range
                            .map(|position| {
                                if store.revision() == revision {
                                    this.render_host_list_row(
                                        &store.current.hosts[hosts[position]],
                                        &store.current,
                                        colors,
                                        cx,
                                    )
                                    .into_any_element()
                                } else {
                                    div().w_full().h(px(HOST_ROW_HEIGHT)).into_any_element()
                                }
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.host_list_scroll)
                .w_full()
                .flex_1()
                .min_h_0(),
            )
    }

    fn render_host_list_row(
        &self,
        host: &HostProfile,
        saved: &Settings,
        colors: Colors,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = host.id;
        let is_sel = self.selected_host_id == Some(id);
        let can_sftp = supports_sftp(host, &saved.hosts);
        let auth_label = host
            .keychain_id
            .and_then(|kid| saved.keychain.iter().find(|k| k.id == kid))
            .map(|k| k.name.clone())
            .unwrap_or_else(|| {
                if !host.identity_file.is_empty() {
                    host.identity_file.clone()
                } else {
                    "Auto".into()
                }
            });

        div()
            .id(("host-list-row", id))
            .w_full()
            .h(px(HOST_ROW_HEIGHT))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(7.))
            .cursor_pointer()
            .border_b_1()
            .border_color(colors.hairline())
            .bg(if is_sel {
                colors.accent_soft()
            } else {
                transparent_black().into()
            })
            .hover(|s| s.bg(colors.surface_hover_glass()))
            .flex()
            .items_center()
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.handle_host_click(id, event.click_count(), window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_context_menu(id, ev.position, cx);
                }),
            )
            .child(
                div()
                    .w(px(180.))
                    .flex_shrink_0()
                    .pr(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(host.icon.icon().badge_with_color(
                        px(22.),
                        match host.protocol {
                            HostProtocol::Ssh => host.icon.icon().macos_color(),
                            HostProtocol::Mosh => 0xaf52de,
                            HostProtocol::Telnet => 0x636366,
                            HostProtocol::Serial => 0xff9500,
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(colors.foreground))
                            .child(host.name.clone()),
                    ),
            )
            .child(
                div()
                    .w(px(74.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .px(px(5.))
                            .py(px(1.5))
                            .rounded(px(4.))
                            .bg(colors.surface_active_glass())
                            .text_size(px(9.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(Self::protocol_color(host.protocol, colors)))
                            .child(Self::protocol_label(host.protocol)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pr(px(8.))
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(rgb(colors.secondary))
                    .child(host.endpoint()),
            )
            .child(
                div()
                    .w(px(140.))
                    .flex_shrink_0()
                    .pr(px(8.))
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(rgb(colors.muted))
                    .child(auth_label),
            )
            .child(
                div()
                    .w(px(110.))
                    .flex_shrink_0()
                    .pr(px(8.))
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(rgb(colors.secondary))
                    .child(if host.group.is_empty() {
                        "—".to_owned()
                    } else {
                        host.group.clone()
                    }),
            )
            .child(
                div()
                    .w(px(68.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(2.))
                    .children(can_sftp.then(|| {
                        Button::new(("hl-sftp", id))
                            .ghost()
                            .xsmall()
                            .icon(Icon::Folder)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.emit_host_event(id, HostsEvent::OpenSftp, cx);
                            }))
                    }))
                    .child(
                        Button::new(("hl-conn", id))
                            .ghost()
                            .xsmall()
                            .icon(Icon::Play)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.emit_host_event(id, HostsEvent::Connect, cx);
                            })),
                    ),
            )
    }
}
