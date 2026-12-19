use gpui_kit::{
    App, ClickEvent, ElementId, Entity, FontWeight, InteractiveElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    component::{
        IndexPath, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputState},
        select::SelectItem,
        switch::Switch,
    },
    div, prelude::FluentBuilder as _, px, rgb, transparent_black,
};

use crate::icons::Icon;
use crate::settings::{Language, ScrollbackLimit};
use crate::theme::Colors;

#[derive(Clone, Debug)]
pub(crate) struct SelectChoice<V: Clone + PartialEq + 'static> {
    pub title: SharedString,
    pub value: V,
}

impl<V: Clone + PartialEq + 'static> SelectChoice<V> {
    pub(crate) fn new(title: impl Into<SharedString>, value: V) -> Self {
        Self {
            title: title.into(),
            value,
        }
    }
}

impl<V: Clone + PartialEq + 'static> SelectItem for SelectChoice<V> {
    type Value = V;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

pub(super) fn font_select_items(language: Language) -> Vec<SelectChoice<String>> {
    [
        ("", language.text("System Default (System Mono)", "系统默认 (System Mono)")),
        ("SF Mono", "SF Mono"),
        ("Menlo", "Menlo"),
        ("JetBrains Mono", "JetBrains Mono"),
        ("Fira Code", "Fira Code"),
        ("Cascadia Code", "Cascadia Code"),
    ]
    .into_iter()
    .map(|(value, label)| SelectChoice::new(label, value.to_owned()))
    .collect()
}

pub(super) fn scrollback_select_items(language: Language) -> Vec<SelectChoice<ScrollbackLimit>> {
    [
        (ScrollbackLimit::Lines5000, language.text("5,000 lines", "5,000 行")),
        (ScrollbackLimit::Lines10000, language.text("10,000 lines", "10,000 行")),
        (ScrollbackLimit::Lines50000, language.text("50,000 lines", "50,000 行")),
        (ScrollbackLimit::Unlimited, language.text("Unlimited", "无限制")),
    ]
    .into_iter()
    .map(|(v, l)| SelectChoice::new(l, v))
    .collect()
}

pub(super) fn keep_alive_select_items(language: Language) -> Vec<SelectChoice<u16>> {
    [
        (0, language.text("Off", "关闭")),
        (15, language.text("Every 15s", "每 15 秒")),
        (30, language.text("Every 30s", "每 30 秒")),
        (60, language.text("Every 60s", "每 60 秒")),
    ]
    .into_iter()
    .map(|(v, l)| SelectChoice::new(l, v))
    .collect()
}

pub(super) fn connect_timeout_select_items(language: Language) -> Vec<SelectChoice<u16>> {
    [
        (10, language.text("10 sec", "10 秒")),
        (15, language.text("15 sec", "15 秒")),
        (30, language.text("30 sec", "30 秒")),
        (60, language.text("60 sec", "60 秒")),
    ]
    .into_iter()
    .map(|(v, l)| SelectChoice::new(l, v))
    .collect()
}

pub(super) fn auto_lock_select_items(language: Language) -> Vec<SelectChoice<u16>> {
    [
        (0, language.text("Never", "从不")),
        (5, language.text("5 min", "5 分钟")),
        (15, language.text("15 min", "15 分钟")),
        (30, language.text("30 min", "30 分钟")),
        (60, language.text("1 hour", "1 小时")),
    ]
    .into_iter()
    .map(|(v, l)| SelectChoice::new(l, v))
    .collect()
}

pub(super) fn selected_index<V: Clone + PartialEq + 'static>(
    items: &[SelectChoice<V>],
    target: &V,
) -> Option<IndexPath> {
    items
        .iter()
        .position(|item| item.value == *target)
        .or(if items.is_empty() { None } else { Some(0) })
        .map(|row| IndexPath::default().row(row))
}

pub(crate) fn group_title(text: &'static str, colors: Colors) -> gpui_kit::Div {
    div()
        .pl(px(2.))
        .mb(px(-8.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(colors.muted))
        .child(text.to_uppercase())
}

pub(crate) fn inset_card(colors: Colors) -> gpui_kit::Div {
    div()
        .w_full()
        .rounded(px(14.))
        .bg(colors.glass_capsule_bg())
        .border_1()
        .border_color(colors.glass_rim())
        .overflow_hidden()
        .flex()
        .flex_col()
}

pub(crate) fn inset_row(with_top_border: bool, colors: Colors) -> gpui_kit::Div {
    let mut row = div()
        .px(px(14.))
        .py(px(12.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.));
    if with_top_border {
        row = row.border_t_1().border_color(colors.hairline());
    }
    row
}

pub(crate) fn inset_col_row(with_top_border: bool, colors: Colors) -> gpui_kit::Div {
    let mut row = div()
        .px(px(14.))
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(10.));
    if with_top_border {
        row = row.border_t_1().border_color(colors.hairline());
    }
    row
}

pub(crate) fn row_text(title: &'static str, desc: &'static str, colors: Colors) -> gpui_kit::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(colors.foreground))
                .child(title),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(colors.secondary))
                .child(desc),
        )
}

pub(crate) fn value_pill(text: impl Into<SharedString>, colors: Colors) -> gpui_kit::Div {
    div()
        .px(px(8.))
        .py(px(2.))
        .rounded(px(999.))
        .bg(colors.accent_soft())
        .text_color(rgb(colors.accent))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

pub(super) fn dot(color: u32) -> gpui_kit::Div {
    div().size(px(5.5)).rounded_full().bg(rgb(color))
}

pub(crate) type SegHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub(crate) fn seg_item(
    id: &'static str,
    active: bool,
    label: &'static str,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> (&'static str, bool, &'static str, SegHandler) {
    (id, active, label, Box::new(handler))
}

pub(crate) fn segmented_control<I>(colors: Colors, items: I) -> gpui_kit::Div
where
    I: IntoIterator<Item = (&'static str, bool, &'static str, SegHandler)>,
{
    div()
        .flex()
        .flex_shrink_0()
        .p(px(2.5))
        .rounded_full()
        .bg(colors.glass_capsule_bg())
        .border_1()
        .border_color(colors.glass_rim())
        .gap(px(2.))
        .children(
            items
                .into_iter()
                .map(|(id, active, label, handler)| {
                    div()
                        .id(id)
                        .px(px(11.))
                        .h(px(24.))
                        .rounded_full()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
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
                        .text_size(px(12.))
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
                        .on_click(handler)
                        .child(label)
                }),
        )
}

pub(super) fn language_option_row(
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    selected: bool,
    colors: Colors,
    handler: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .px(px(13.))
        .py(px(10.))
        .rounded(px(12.))
        .cursor_pointer()
        .border_1()
        .border_color(if selected {
            colors.accent_border()
        } else {
            colors.hairline()
        })
        .bg(if selected {
            colors.accent_soft()
        } else {
            colors.content_bg(100)
        })
        .hover(|s| {
            if selected {
                s
            } else {
                s.bg(colors.surface_hover_glass())
            }
        })
        .on_click(handler)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(colors.foreground))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(colors.secondary))
                        .child(subtitle),
                ),
        )
        .child(
            div()
                .size(px(17.))
                .rounded_full()
                .border_1()
                .border_color(if selected {
                    rgb(colors.accent).into()
                } else {
                    colors.hairline_strong()
                })
                .bg(if selected {
                    rgb(colors.accent)
                } else {
                    rgb(0x000000).alpha(0.0)
                })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .text_color(rgb(colors.accent_fg))
                .when(selected, |this| this.child("✓")),
        )
}

pub(crate) fn toggle_switch(id: impl Into<ElementId>, checked: bool, _colors: Colors) -> Switch {
    Switch::new(id).checked(checked)
}


pub(crate) fn input_field(
    field: &Entity<InputState>,
    icon: Option<Icon>,
    colors: Colors,
) -> Input {
    let mut input = Input::new(field)
        .h(px(34.))
        .py(px(2.))
        .text_xs()
        .line_height(px(24.));
    if let Some(icon) = icon {
        input = input.prefix(icon.render(px(14.), colors.muted));
    }
    input
}

pub(crate) fn primary_button(
    id: impl Into<ElementId>,
    icon: Option<Icon>,
    label: impl Into<SharedString>,
    _colors: Colors,
) -> Button {
    let label = label.into();
    let mut btn = Button::new(id)
        .primary()
        .xsmall()
        .h(px(28.))
        .px(px(10.))
        .label(label);
    if let Some(icon) = icon {
        btn = btn.icon(icon);
    }
    btn
}

pub(crate) fn secondary_button(
    id: impl Into<ElementId>,
    icon: Option<Icon>,
    label: impl Into<SharedString>,
    _colors: Colors,
) -> Button {
    let label = label.into();
    let mut btn = Button::new(id)
        .outline()
        .xsmall()
        .h(px(28.))
        .px(px(10.))
        .label(label);
    if let Some(icon) = icon {
        btn = btn.icon(icon);
    }
    btn
}

pub(crate) fn danger_button(
    id: impl Into<ElementId>,
    icon: Option<Icon>,
    label: impl Into<SharedString>,
    solid: bool,
    _colors: Colors,
) -> Button {
    let label = label.into();
    let mut btn = Button::new(id)
        .xsmall()
        .h(px(28.))
        .px(px(10.))
        .label(label);
    if solid {
        btn = btn.danger();
    } else {
        btn = btn.ghost();
    }
    if let Some(icon) = icon {
        btn = btn.icon(icon);
    }
    btn
}
