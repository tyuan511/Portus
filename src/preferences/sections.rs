use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _,
    component::{
        select::Select,
        slider::Slider,
    },
    div, prelude::FluentBuilder as _, px, relative, rgb,
};

use super::widgets::{
    dot, group_title, input_field, inset_card, inset_col_row, inset_row,
    language_option_row, primary_button, row_text, secondary_button, seg_item, segmented_control,
    toggle_switch, value_pill,
};
use super::{Preferences, PreferencesEvent};
use crate::icons::Icon;
use crate::settings::{
    BellMode, CursorStyle, HostKeyPolicy, Language, LineHeightPreset, Settings,
    SftpConflictPolicy, ShellSettings, default_shortcuts,
};
use crate::theme::{Colors, Theme, ThemeMode};
use crate::updater::{
    UpdateStatus, format_bytes, open_external_path, open_external_url,
};

impl Preferences {
    pub(super) fn render_appearance(
        &self,
        saved: &Settings,
        colors: Colors,
        language: Language,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let themes = Theme::for_mode(self.theme_mode);

        let mode_seg = segmented_control(colors, [
            seg_item(
                "pref-mode-dark",
                self.theme_mode == ThemeMode::Dark,
                language.text("Dark (10)", "深色 (10)"),
                cx.listener(|this, _, window, cx| {
                    this.select_theme_mode(ThemeMode::Dark, window, cx);
                }),
            ),
            seg_item(
                "pref-mode-light",
                self.theme_mode == ThemeMode::Light,
                language.text("Light (10)", "浅色 (10)"),
                cx.listener(|this, _, window, cx| {
                    this.select_theme_mode(ThemeMode::Light, window, cx);
                }),
            ),
        ]);

        let theme_grid = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(themes.chunks(5).enumerate().map(|(row_ix, chunk)| {
                div()
                    .flex()
                    .gap(px(8.))
                    .children(chunk.iter().enumerate().map(|(col_ix, &choice)| {
                        let idx = row_ix * 5 + col_ix;
                        let c = choice.colors();
                        let pal = choice.palette();
                        let selected = saved.theme == choice;
                        div()
                            .id(("pref-theme-card", idx))
                            .flex_1()
                            .min_w_0()
                            .rounded(px(9.))
                            .overflow_hidden()
                            .cursor_pointer()
                            .bg(rgb(c.panel))
                            .border_1()
                            .border_color(if selected {
                                rgb(colors.accent).into()
                            } else {
                                colors.hairline()
                            })
                            .hover(|s| {
                                if selected {
                                    s
                                } else {
                                    s.border_color(colors.hairline_strong())
                                }
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_theme(choice, window, cx);
                            }))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(54.))
                                    .px(px(8.))
                                    .py(px(7.))
                                    .bg(rgb(pal.background))
                                    .text_color(rgb(pal.foreground))
                                    .flex()
                                    .flex_col()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .gap(px(3.))
                                                    .child(dot(pal.ansi[1]))
                                                    .child(dot(pal.ansi[3]))
                                                    .child(dot(pal.ansi[2])),
                                            )
                                            .child(
                                                div()
                                                    .w(px(13.))
                                                    .h(px(3.5))
                                                    .rounded(px(99.))
                                                    .bg(rgb(c.accent)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .text_size(px(9.))
                                            .line_height(px(11.5))
                                            .child(
                                                div()
                                                    .flex()
                                                    .gap(px(3.))
                                                    .child(
                                                        div()
                                                            .text_color(rgb(pal.ansi[4]))
                                                            .child("$"),
                                                    )
                                                    .child("ssh prod"),
                                            )
                                            .child(
                                                div()
                                                    .text_color(rgb(pal.ansi[2]))
                                                    .child("ok"),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(5.))
                                    .bg(rgb(c.panel))
                                    .border_t_1()
                                    .border_color(rgb(0x808080).alpha(0.18))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(10.5))
                                            .font_weight(if selected {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::MEDIUM
                                            })
                                            .text_color(rgb(c.foreground))
                                            .child(choice.label(language)),
                                    )
                                    .when(selected, |this| {
                                        this.child(
                                            div()
                                                .size(px(13.))
                                                .rounded_full()
                                                .bg(rgb(c.accent))
                                                .text_color(rgb(c.accent_fg))
                                                .text_size(px(8.5))
                                                .font_weight(FontWeight::BOLD)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child("✓"),
                                        )
                                    }),
                            )
                    }))
            }));

        let theme_card = inset_card(colors)
            .child(
                inset_row(false, colors)
                    .child(row_text(
                        language.text("Appearance & Theme Mode", "外观模式与终端配色"),
                        language.text(
                            "Switch between Dark and Light modes; selecting a palette syncs UI and terminal immediately",
                            "切换深色或浅色模式，选择配色后立即同步至全局界面与终端",
                        ),
                        colors,
                    ))
                    .child(mode_seg),
            )
            .child(inset_col_row(true, colors).child(theme_grid));

        let material_card = inset_card(colors).child(
            inset_col_row(false, colors)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(row_text(
                            language.text("Window Opacity", "窗口不透明度"),
                            language.text(
                                "Adjust main window and terminal opacity; values below 100% enable Gaussian blur (50%–100%)",
                                "调整主窗口与终端背景不透明度，低于 100% 时自动启用高斯模糊（50%–100%）",
                            ),
                            colors,
                        ))
                        .child(value_pill(format!("{}%", saved.opacity), colors)),
                )
                .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .w(px(34.))
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.muted))
                                    .child("50%"),
                            )
                            .child(div().flex_1().child(Slider::new(&self.opacity_slider)))
                            .child(
                                div()
                                    .w(px(34.))
                                    .text_right()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.muted))
                                    .child("100%"),
                            ),
                    ),
            );

        let lang_card = inset_card(colors).child(
            inset_col_row(false, colors)
                .child(row_text(
                    language.text("Display Language", "显示语言"),
                    language.text(
                        "Applies immediately across menus, tabs, and all management pages",
                        "立即应用到菜单、标签栏与所有管理页面",
                    ),
                    colors,
                ))
                .child(language_option_row(
                    "pref-lang-zh",
                    "简体中文",
                    "Simplified Chinese",
                    language == Language::ChineseSimplified,
                    colors,
                    cx.listener(|this, _, window, cx| {
                        this.set_language(Language::ChineseSimplified, window, cx);
                    }),
                ))
                .child(language_option_row(
                    "pref-lang-en",
                    "English",
                    "English (United States)",
                    language == Language::English,
                    colors,
                    cx.listener(|this, _, window, cx| {
                        this.set_language(Language::English, window, cx);
                    }),
                )),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(group_title(
                language.text("Theme & Palette", "主题与配色"),
                colors,
            ))
            .child(theme_card)
            .child(group_title(
                language.text("Window Material & Opacity", "窗口材质与透明度"),
                colors,
            ))
            .child(material_card)
            .child(group_title(
                language.text("Interface Language", "界面语言"),
                colors,
            ))
            .child(lang_card)
    }

    pub(super) fn render_terminal(
        &self,
        saved: &Settings,
        colors: Colors,
        language: Language,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let pal = saved.theme.palette();
        let preview_size = px(f32::from(saved.font_size));
        let preview_lh = px(f32::from(saved.font_size) * saved.line_height.factor());

        let cursor_el = match saved.cursor_style {
            CursorStyle::Block => div()
                .w(px(7.))
                .h(px(f32::from(saved.font_size) * 1.1))
                .bg(rgb(colors.accent).alpha(0.85)),
            CursorStyle::Bar => div()
                .w(px(2.))
                .h(px(f32::from(saved.font_size) * 1.1))
                .bg(rgb(colors.accent)),
            CursorStyle::Underline => div()
                .w(px(8.))
                .h(px(2.))
                .mt(px(f32::from(saved.font_size) * 0.9))
                .bg(rgb(colors.accent)),
        };

        let mini_preview = div()
            .px(px(12.))
            .py(px(10.))
            .rounded(px(8.))
            .bg(rgb(pal.background))
            .border_1()
            .border_color(colors.hairline())
            .text_color(rgb(pal.foreground))
            .text_size(preview_size)
            .line_height(preview_lh)
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().text_color(rgb(pal.ansi[2])).child("deploy@prod-api-01"))
                    .child(":")
                    .child(div().text_color(rgb(pal.ansi[4])).child("/var/www/api"))
                    .child("$ uptime"),
            )
            .child(
                div()
                    .text_color(rgb(pal.ansi[8]))
                    .child("10:15  up 14 days, 6:42, 1 user, load averages: 0.42 0.38 0.31"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().text_color(rgb(pal.ansi[2])).child("deploy@prod-api-01"))
                    .child(":")
                    .child(div().text_color(rgb(pal.ansi[4])).child("/var/www/api"))
                    .child("$ ")
                    .child(cursor_el),
            );

        let line_height_seg = segmented_control(colors, [
            seg_item(
                "pref-lh-compact",
                saved.line_height == LineHeightPreset::Compact,
                language.text("Compact", "紧凑"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.line_height = LineHeightPreset::Compact, window, cx);
                }),
            ),
            seg_item(
                "pref-lh-standard",
                saved.line_height == LineHeightPreset::Standard,
                language.text("Standard", "标准"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.line_height = LineHeightPreset::Standard, window, cx);
                }),
            ),
            seg_item(
                "pref-lh-relaxed",
                saved.line_height == LineHeightPreset::Relaxed,
                language.text("Relaxed", "宽松"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.line_height = LineHeightPreset::Relaxed, window, cx);
                }),
            ),
        ]);

        let typography_card = inset_card(colors)
            .child(
                inset_row(false, colors)
                    .child(row_text(
                        language.text("Terminal Font", "终端字体"),
                        language.text(
                            "Applies immediately to all open terminal tabs and split panes",
                            "立即应用到所有已打开的终端标签页与分屏",
                        ),
                        colors,
                    ))
                    .child(div().w(px(210.)).child(Select::new(&self.font_select).text_xs())),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Font Ligatures", "字体连字 (Ligatures)"),
                        language.text(
                            "Enable OpenType contextual ligatures such as ->, !=, ===",
                            "启用 ->、!=、=== 等编程字体连字特性",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-font-ligatures", saved.font_ligatures, colors)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.font_ligatures = v, window, cx);
                            })),
                    ),
            )
            .child(
                inset_col_row(true, colors)
                    .child(row_text(
                        language.text("Fallback Fonts", "备选字体栈 (Fallback)"),
                        language.text(
                            "Comma-separated font families for CJK, Powerline, or icon glyphs",
                            "逗号分隔的备选字体名称，用于中文、Powerline 图标或 Emoji 回退显示",
                        ),
                        colors,
                    ))
                    .child(input_field(&self.font_fallback, None, colors)),
            )
            .child(
                inset_col_row(true, colors)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(row_text(
                                language.text("Font Size", "终端字号"),
                                language.text(
                                    "Adjust from 10px to 22px, or zoom temporarily with ⌘=/⌘- (reset ⌥⌘0)",
                                    "支持 10px–22px 自由调节，也可以在终端内用 ⌘=/⌘- 临时缩放（⌥⌘0 重置）",
                                ),
                                colors,
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(value_pill(format!("{} px", saved.font_size), colors))
                                    .child(
                                        secondary_button(
                                            "pref-reset-font-size",
                                            None,
                                            language.text("Default", "默认"),
                                            colors,
                                        )
                                        .h(px(23.))
                                        .px(px(8.))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.reset_font_size(window, cx);
                                        })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .w(px(34.))
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.muted))
                                    .child("10 px"),
                            )
                            .child(div().flex_1().child(Slider::new(&self.font_size_slider)))
                            .child(
                                div()
                                    .w(px(34.))
                                    .text_right()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.muted))
                                    .child("22 px"),
                            ),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Line Height", "行高"),
                        language.text("Control vertical spacing between terminal lines", "控制终端字符行间距"),
                        colors,
                    ))
                    .child(line_height_seg),
            )
            .child(inset_col_row(true, colors).child(mini_preview));

        let cursor_seg = segmented_control(colors, [
            seg_item(
                "pref-cur-block",
                saved.cursor_style == CursorStyle::Block,
                language.text("Block", "方块"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.cursor_style = CursorStyle::Block, window, cx);
                }),
            ),
            seg_item(
                "pref-cur-bar",
                saved.cursor_style == CursorStyle::Bar,
                language.text("Bar", "竖线"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.cursor_style = CursorStyle::Bar, window, cx);
                }),
            ),
            seg_item(
                "pref-cur-underline",
                saved.cursor_style == CursorStyle::Underline,
                language.text("Underline", "下划线"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.cursor_style = CursorStyle::Underline, window, cx);
                }),
            ),
        ]);

        let bell_seg = segmented_control(colors, [
            seg_item(
                "pref-bell-off",
                saved.bell == BellMode::Off,
                language.text("Off", "静音"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.bell = BellMode::Off, window, cx);
                }),
            ),
            seg_item(
                "pref-bell-visual",
                saved.bell == BellMode::Visual,
                language.text("Visual", "视觉闪烁"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.bell = BellMode::Visual, window, cx);
                }),
            ),
            seg_item(
                "pref-bell-sound",
                saved.bell == BellMode::Sound,
                language.text("Sound", "系统提示音"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.bell = BellMode::Sound, window, cx);
                }),
            ),
        ]);

        let behavior_card = inset_card(colors)
            .child(
                inset_row(false, colors)
                    .child(row_text(
                        language.text("Cursor Style", "光标样式"),
                        language.text("Preview cursor shape in the box above", "在上方预览区实时查看光标形态"),
                        colors,
                    ))
                    .child(cursor_seg),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Cursor Blink", "光标闪烁"),
                        language.text("Enable blinking cursor when terminal is focused", "终端聚焦时启用光标呼吸闪烁"),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-cursor-blink", saved.cursor_blink, colors).on_click(
                            cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.cursor_blink = v, window, cx);
                            }),
                        ),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Copy on Select", "选中文本自动复制"),
                        language.text(
                            "Automatically copy selected terminal text to clipboard",
                            "鼠标拖选终端内容后立即写入系统剪贴板",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-copy-select", saved.copy_on_select, colors).on_click(
                            cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.copy_on_select = v, window, cx);
                            }),
                        ),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Option as Meta (Esc+)", "Option 键作为 Meta (Esc+)"),
                        language.text(
                            "Treat ⌥ as Meta modifier in Emacs, Vim, and zsh",
                            "在 Emacs / Vim / zsh 中将 ⌥ 识别为 Meta 修饰键",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-option-meta", saved.option_as_meta, colors).on_click(
                            cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.option_as_meta = v, window, cx);
                            }),
                        ),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Automatic Shell Integration", "自动 Shell 集成 (OSC 7 / 133)"),
                        language.text(
                            "Inject prompt jump & directory tracking hooks into zsh, bash, and fish",
                            "自动为本地 zsh / bash / fish 注入提示符跳转与目录追踪集成",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-shell-integration", saved.shell_integration, colors)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.shell_integration = v, window, cx);
                            })),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Multi-line Paste Protection", "多行粘贴安全确认"),
                        language.text(
                            "Prompt before pasting multi-line text to prevent accidental execution",
                            "粘贴多行文本前弹出预览确认，防止误触换行执行",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-paste-protection", saved.paste_protection, colors)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.paste_protection = v, window, cx);
                            })),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Terminal Bell", "终端响铃 (Bell)"),
                        language.text("Action when receiving BEL character", "收到 BEL 字符时的提示方式"),
                        colors,
                    ))
                    .child(bell_seg),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Scrollback Buffer", "历史回滚缓冲区 (Scrollback)"),
                        language.text(
                            "Maximum lines retained per terminal pane",
                            "单个终端窗格可向上回溯的最大行数",
                        ),
                        colors,
                    ))
                    .child(div().w(px(140.)).child(Select::new(&self.scrollback_select).text_xs())),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("OSC 52 Remote Clipboard", "OSC 52 远程剪贴板"),
                        language.text(
                            "Allow SSH/TUI programs to write text to the local clipboard",
                            "允许远端 SSH / TUI 程序将复制内容写入本地剪贴板",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-osc52-enabled", saved.osc52_clipboard, colors)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.osc52_clipboard = v, window, cx);
                            })),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("OSC 52 Size Limit (bytes)", "OSC 52 字节上限"),
                        language.text(
                            "Maximum clipboard payload accepted from OSC 52 (1 KB – 16 MB)",
                            "单次 OSC 52 允许写入的最大字节数（1 KB – 16 MB）",
                        ),
                        colors,
                    ))
                    .child(
                        div()
                            .w(px(140.))
                            .child(input_field(&self.osc52_max_bytes_input, None, colors)),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Long Command Alert (sec)", "长命令完成通知（秒）"),
                        language.text(
                            "Notify when a background command finishes after this duration (0 = off)",
                            "后台命令耗时达到阈值后弹出通知（0 表示关闭）",
                        ),
                        colors,
                    ))
                    .child(
                        div()
                            .w(px(140.))
                            .child(input_field(&self.command_notify_input, None, colors)),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Quake Global Hotkey", "下拉终端全局热键"),
                        language.text(
                            "System-wide shortcut on macOS (e.g. ⌥Space, ⌃`, ctrl-shift-space; blank = off)",
                            "macOS 系统级全局呼出快捷键（如 ⌥Space、⌃`、ctrl-shift-space；留空关闭）",
                        ),
                        colors,
                    ))
                    .child(
                        div()
                            .w(px(180.))
                            .child(input_field(&self.quake_hotkey_input, Some(Icon::Keyboard), colors)),
                    ),
            );

        let color_swatches: [(Option<u32>, &str); 5] = [
            (None, "none"),
            (Some(0xff5f56), "red"),
            (Some(0xffbd2e), "amber"),
            (Some(0x27c93f), "green"),
            (Some(0x3b82f6), "blue"),
        ];
        let mut triggers_card = inset_card(colors).child(
            inset_col_row(false, colors)
                .child(row_text(
                    language.text("Add Trigger Rule", "添加触发器规则"),
                    language.text(
                        "Match regex in terminal output for inline highlighting, notifications, or bell",
                        "用正则匹配终端输出，支持行内着色高亮、系统通知或响铃",
                    ),
                    colors,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(input_field(&self.trigger_pattern_input, Some(Icon::Search), colors)),
                        )
                        .child(
                            div().flex().items_center().gap(px(5.)).children(
                                color_swatches.into_iter().enumerate().map(|(i, (hex, _))| {
                                    let active = self.trigger_new_color == hex;
                                    let fill = hex.unwrap_or(colors.muted);
                                    div()
                                        .id(("pref-trig-color", i))
                                        .size(px(18.))
                                        .rounded_full()
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .border_2()
                                        .border_color(if active {
                                            rgb(colors.foreground)
                                        } else {
                                            colors.hairline_strong().alpha(0.0)
                                        })
                                        .bg(rgb(fill).alpha(if hex.is_some() { 1.0 } else { 0.25 }))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.trigger_new_color = hex;
                                            cx.notify();
                                        }))
                                }),
                            ),
                        )
                        .child(
                            div()
                                .id("pref-trig-new-notify")
                                .h(px(26.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .text_size(px(11.))
                                .border_1()
                                .border_color(if self.trigger_new_notify {
                                    colors.accent_border()
                                } else {
                                    colors.hairline()
                                })
                                .bg(if self.trigger_new_notify {
                                    colors.accent_soft()
                                } else {
                                    rgb(colors.surface)
                                })
                                .text_color(rgb(if self.trigger_new_notify {
                                    colors.accent
                                } else {
                                    colors.muted
                                }))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.trigger_new_notify = !this.trigger_new_notify;
                                    cx.notify();
                                }))
                                .child(language.text("Notify", "通知")),
                        )
                        .child(
                            div()
                                .id("pref-trig-new-bell")
                                .h(px(26.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .text_size(px(11.))
                                .border_1()
                                .border_color(if self.trigger_new_bell {
                                    colors.accent_border()
                                } else {
                                    colors.hairline()
                                })
                                .bg(if self.trigger_new_bell {
                                    colors.accent_soft()
                                } else {
                                    rgb(colors.surface)
                                })
                                .text_color(rgb(if self.trigger_new_bell {
                                    colors.accent
                                } else {
                                    colors.muted
                                }))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.trigger_new_bell = !this.trigger_new_bell;
                                    cx.notify();
                                }))
                                .child(language.text("Bell", "响铃")),
                        )
                        .child(
                            primary_button(
                                "pref-trig-add",
                                Some(Icon::Plus),
                                language.text("Add", "添加"),
                                colors,
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_trigger_rule(window, cx);
                            })),
                        ),
                ),
        );

        for rule in &saved.triggers {
            let rule_id = rule.id;
            let rule_pattern = rule.pattern.clone();
            let rule_enabled = rule.enabled;
            let rule_notify = rule.notify;
            let rule_bell = rule.bell;
            let dot_hex = rule.color.unwrap_or(colors.muted);
            triggers_card = triggers_card.child(
                inset_row(true, colors)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(rgb(dot_hex).alpha(if rule.color.is_some() { 1.0 } else { 0.35 })),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .font_family(self.store.read(cx).current.font_family.clone())
                                    .text_color(rgb(colors.foreground))
                                    .child(rule_pattern),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .id(("pref-trig-notify", rule_id))
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .text_size(px(11.))
                                    .border_1()
                                    .border_color(if rule_notify {
                                        colors.accent_border()
                                    } else {
                                        colors.hairline()
                                    })
                                    .text_color(rgb(if rule_notify {
                                        colors.accent
                                    } else {
                                        colors.muted
                                    }))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.save(
                                            move |s| {
                                                if let Some(r) =
                                                    s.triggers.iter_mut().find(|r| r.id == rule_id)
                                                {
                                                    r.notify = !r.notify;
                                                }
                                            },
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(language.text("Notify", "通知")),
                            )
                            .child(
                                div()
                                    .id(("pref-trig-bell", rule_id))
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .text_size(px(11.))
                                    .border_1()
                                    .border_color(if rule_bell {
                                        colors.accent_border()
                                    } else {
                                        colors.hairline()
                                    })
                                    .text_color(rgb(if rule_bell {
                                        colors.accent
                                    } else {
                                        colors.muted
                                    }))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.save(
                                            move |s| {
                                                if let Some(r) =
                                                    s.triggers.iter_mut().find(|r| r.id == rule_id)
                                                {
                                                    r.bell = !r.bell;
                                                }
                                            },
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(language.text("Bell", "响铃")),
                            )
                            .child(
                                toggle_switch(("pref-trig-enabled", rule_id), rule_enabled, colors)
                                    .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                                        let v = *checked;
                                        this.save(
                                            move |s| {
                                                if let Some(r) =
                                                    s.triggers.iter_mut().find(|r| r.id == rule_id)
                                                {
                                                    r.enabled = v;
                                                }
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                div()
                                    .id(("pref-trig-del", rule_id))
                                    .p(px(4.))
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(colors.danger_soft()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.save(
                                            move |s| s.triggers.retain(|r| r.id != rule_id),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(Icon::Trash.render(px(12.), colors.muted)),
                            ),
                    ),
            );
        }

        let shell_card = inset_card(colors)
            .child(
                inset_col_row(false, colors)
                    .child(row_text(
                        language.text("Shell Executable", "Shell 可执行文件"),
                        language.text(
                            "Leave blank for system default shell; applies to new terminal tabs",
                            "留空时使用系统默认 Shell，修改对新建的终端标签生效",
                        ),
                        colors,
                    ))
                    .child(input_field(&self.shell_path, Some(Icon::Terminal), colors)),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Login Shell (-l)", "登录 Shell (-l)"),
                        language.text(
                            "Launch local shell as login shell to load ~/.zprofile and PATH",
                            "以登录模式启动本地 Shell 以加载 ~/.zprofile 与 PATH 环境变量",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-login-shell", self.login_shell, colors).on_change(
                            cx.listener(|this, checked, window, cx| {
                                this.login_shell = *checked;
                                this.save_shell(window, cx);
                            }),
                        ),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .justify_end()
                    .child(
                        primary_button(
                            "pref-save-shell",
                            Some(Icon::Check),
                            language.text("Save Shell Settings", "保存 Shell 设置"),
                            colors,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_shell(window, cx);
                        })),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(group_title(
                language.text("Typography", "字体与排版"),
                colors,
            ))
            .child(typography_card)
            .child(group_title(
                language.text("Cursor & Behavior", "光标与交互行为"),
                colors,
            ))
            .child(behavior_card)
            .child(group_title(
                language.text("Local Shell", "本地 Shell"),
                colors,
            ))
            .child(shell_card)
            .child(group_title(
                language.text("Triggers & Highlights", "触发器与关键词高亮"),
                colors,
            ))
            .child(triggers_card)
    }

    pub(super) fn render_connection(
        &self,
        saved: &Settings,
        colors: Colors,
        language: Language,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let host_key_seg = segmented_control(colors, [
            seg_item(
                "pref-hk-ask",
                saved.host_key_policy == HostKeyPolicy::Ask,
                language.text("Ask", "首次询问"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.host_key_policy = HostKeyPolicy::Ask, window, cx);
                }),
            ),
            seg_item(
                "pref-hk-strict",
                saved.host_key_policy == HostKeyPolicy::Strict,
                language.text("Strict", "严格校验"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.host_key_policy = HostKeyPolicy::Strict, window, cx);
                }),
            ),
            seg_item(
                "pref-hk-accept",
                saved.host_key_policy == HostKeyPolicy::Accept,
                language.text("Accept", "自动接受"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.host_key_policy = HostKeyPolicy::Accept, window, cx);
                }),
            ),
        ]);

        let ssh_card = inset_card(colors)
            .child(
                inset_row(false, colors)
                    .child(row_text(
                        language.text("KeepAlive Interval", "KeepAlive 心跳间隔"),
                        language.text(
                            "Send periodic keepalive packets to prevent idle NAT/firewall drops",
                            "定期发送空包以防止防火墙或 NAT 断开空闲 SSH 会话",
                        ),
                        colors,
                    ))
                    .child(div().w(px(130.)).child(Select::new(&self.keep_alive_select).text_xs())),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Connection Timeout", "连接超时时间"),
                        language.text(
                            "Maximum wait for TCP handshake and SSH negotiation",
                            "TCP 握手与 SSH 协商阶段的最长等待时间",
                        ),
                        colors,
                    ))
                    .child(div().w(px(130.)).child(Select::new(&self.connect_timeout_select).text_xs())),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Auto Reconnect", "断线自动重连"),
                        language.text(
                            "Automatically restore SSH sessions after network drops or wake from sleep",
                            "网络抖动或休眠唤醒后自动尝试恢复会话，保留屏幕输出",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-auto-reconnect", saved.auto_reconnect, colors)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.auto_reconnect = v, window, cx);
                            })),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Host Key Policy", "Host Key 指纹校验策略"),
                        language.text(
                            "How to handle unknown or changed server fingerprints",
                            "首次连接未知服务器或指纹变化时的安全处理",
                        ),
                        colors,
                    ))
                    .child(host_key_seg),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("SSH Agent Forwarding", "默认启用 SSH Agent 转发"),
                        language.text(
                            "Allow remote hosts to reuse local ssh-agent keys (trusted hosts only)",
                            "允许远程主机复用本机 ssh-agent 密钥（仅建议对可信主机开启）",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-agent-forward", saved.agent_forward, colors).on_click(
                            cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.agent_forward = v, window, cx);
                            }),
                        ),
                    ),
            );

        let conflict_seg = segmented_control(colors, [
            seg_item(
                "pref-sftp-ask",
                saved.sftp_conflict == SftpConflictPolicy::Ask,
                language.text("Ask", "每次询问"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.sftp_conflict = SftpConflictPolicy::Ask, window, cx);
                }),
            ),
            seg_item(
                "pref-sftp-overwrite",
                saved.sftp_conflict == SftpConflictPolicy::Overwrite,
                language.text("Overwrite", "覆盖"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.sftp_conflict = SftpConflictPolicy::Overwrite, window, cx);
                }),
            ),
            seg_item(
                "pref-sftp-skip",
                saved.sftp_conflict == SftpConflictPolicy::Skip,
                language.text("Skip", "跳过"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.sftp_conflict = SftpConflictPolicy::Skip, window, cx);
                }),
            ),
        ]);

        let concurrency_seg = segmented_control(colors, [
            seg_item(
                "pref-conc-2",
                saved.sftp_concurrency == 2,
                language.text("2x", "2 并发"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.sftp_concurrency = 2, window, cx);
                }),
            ),
            seg_item(
                "pref-conc-4",
                saved.sftp_concurrency == 4,
                language.text("4x", "4 并发"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.sftp_concurrency = 4, window, cx);
                }),
            ),
            seg_item(
                "pref-conc-8",
                saved.sftp_concurrency == 8,
                language.text("8x", "8 并发"),
                cx.listener(|this, _, window, cx| {
                    this.save(|s| s.sftp_concurrency = 8, window, cx);
                }),
            ),
        ]);

        let sftp_card = inset_card(colors)
            .child(
                inset_row(false, colors)
                    .child(row_text(
                        language.text("Default Download Directory", "默认本地下载目录"),
                        language.text(
                            "Default folder for downloads from the file drawer",
                            "从文件抽屉下载文件时的默认目录",
                        ),
                        colors,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .w(px(170.))
                                    .child(input_field(&self.sftp_download_dir, None, colors)),
                            )
                            .child(
                                secondary_button(
                                    "pref-sftp-browse",
                                    None,
                                    language.text("Browse…", "选择…"),
                                    colors,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_download_dir(window, cx);
                                })),
                            ),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("File Conflict Policy", "同名文件冲突处理"),
                        language.text(
                            "Default action when destination file already exists",
                            "上传或下载遇到同名目标文件时的默认策略",
                        ),
                        colors,
                    ))
                    .child(conflict_seg),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Max Concurrent Transfers", "最大并发传输任务数"),
                        language.text(
                            "Maximum parallel channels for batch uploads and downloads",
                            "批量上传或下载目录时的并发通道上限",
                        ),
                        colors,
                    ))
                    .child(concurrency_seg),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Show Hidden Files (dotfiles)", "显示隐藏文件 (dotfiles)"),
                        language.text(
                            "Display dotfiles such as .env in SFTP file listings",
                            "在 SFTP 文件列表中展示以 . 开头的配置文件（如 .env）",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-sftp-hidden", saved.sftp_show_hidden, colors)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.sftp_show_hidden = v, window, cx);
                            })),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(group_title(
                language.text("SSH Connection & KeepAlive", "SSH 连接与保活"),
                colors,
            ))
            .child(ssh_card)
            .child(group_title(
                language.text("SFTP File Transfer", "SFTP 文件传输"),
                colors,
            ))
            .child(sftp_card)
    }

    pub(super) fn render_security(
        &self,
        saved: &Settings,
        colors: Colors,
        language: Language,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let pwd = self.vault_passphrase.read(cx).value();
        let (score, strength_label, strength_color) = eval_passphrase_strength(&pwd, language, colors);

        let lock_card = inset_card(colors)
            .child(
                inset_row(false, colors)
                    .child(row_text(
                        language.text("Unlock Portus with Touch ID", "使用 Touch ID 解锁 Portus"),
                        language.text(
                            "Verify with macOS Touch ID when waking or viewing plaintext credentials",
                            "唤醒应用或查看密钥库明文凭证时通过 macOS Touch ID 验证",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-touch-id", saved.touch_id_unlock, colors).on_click(
                            cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.touch_id_unlock = v, window, cx);
                            }),
                        ),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Auto-Lock After Idle", "空闲自动锁定"),
                        language.text(
                            "Automatically lock keychain and sensitive config after inactivity",
                            "离开电脑超过设定时间后自动锁定密钥库与敏感配置",
                        ),
                        colors,
                    ))
                    .child(div().w(px(130.)).child(Select::new(&self.auto_lock_select).text_xs())),
            )
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Hide Secrets on Blur", "切换后台时隐藏敏感凭证"),
                        language.text(
                            "Mask keys and password fields in Mission Control or when unfocused",
                            "在 Mission Control 预览或窗口失焦时自动遮蔽密钥与密码字段",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-hide-blur", saved.hide_secrets_on_blur, colors)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.hide_secrets_on_blur = v, window, cx);
                            })),
                    ),
            );

        let vault_card = inset_card(colors).child(
            inset_col_row(false, colors)
                .child(row_text(
                    language.text(
                        "Argon2id + AES-256-GCM Offline Vault",
                        "Argon2id + AES-256-GCM 离线加密保险库",
                    ),
                    language.text(
                        "Encrypt and export or restore hosts, keychain, tunnels, and snippets (.portus-vault). Key derivation stays local.",
                        "加密导出或导入全部主机、密钥库、端口转发与命令片段（.portus-vault），主密码仅在本地派生密钥，绝不上传",
                    ),
                    colors,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(input_field(&self.vault_passphrase, Some(Icon::Lock), colors)),
                        )
                        .child(
                            secondary_button(
                                "pref-toggle-pwd",
                                None,
                                if self.show_passphrase {
                                    language.text("Hide", "隐藏")
                                } else {
                                    language.text("Show", "显示")
                                },
                                colors,
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_passphrase_visibility(window, cx);
                            })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .gap(px(4.))
                                .children((1..=4).map(|i| {
                                    div()
                                        .flex_1()
                                        .h(px(4.))
                                        .rounded(px(99.))
                                        .bg(if i <= score {
                                            rgb(strength_color).into()
                                        } else {
                                            colors.surface_active_glass()
                                        })
                                })),
                        )
                        .child(
                            div()
                                .min_w(px(64.))
                                .text_right()
                                .text_size(px(10.5))
                                .text_color(rgb(if score > 0 {
                                    strength_color
                                } else {
                                    colors.muted
                                }))
                                .child(format!(
                                    "{}{}",
                                    language.text("Strength: ", "强度："),
                                    strength_label
                                )),
                        ),
                )
                .child(
                    div()
                        .pt(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            primary_button(
                                "pref-export-vault",
                                Some(Icon::Import),
                                language.text("Export Vault…", "导出加密备份…"),
                                colors,
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.export_vault_file(window, cx);
                            })),
                        )
                        .child(
                            secondary_button(
                                "pref-import-vault",
                                Some(Icon::Folder),
                                language.text("Import Vault…", "导入加密备份…"),
                                colors,
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.import_vault_file(window, cx);
                            })),
                        ),
                ),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(group_title(
                language.text("App Lock & Biometrics", "应用锁定与生物认证"),
                colors,
            ))
            .child(lock_card)
            .child(group_title(
                language.text("Encrypted Vault Backup", "端到端加密配置备份 (Vault)"),
                colors,
            ))
            .child(vault_card)
    }

    pub(super) fn render_shortcuts(
        &self,
        saved: &Settings,
        colors: Colors,
        language: Language,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let bindings = if saved.shortcuts.is_empty() {
            default_shortcuts()
        } else {
            saved.shortcuts.clone()
        };

        let shortcuts_card = inset_card(colors).children(
            bindings.into_iter().enumerate().map(|(ix, sc)| {
                let rec = self.recording_shortcut_id.as_deref() == Some(&sc.id);
                let (label, desc) = shortcut_meta(&sc.id, language);
                let sc_id = sc.id.clone();
                inset_row(ix > 0, colors)
                    .child(row_text(label, desc, colors))
                    .child(
                        div()
                            .id(("pref-sc-btn", ix))
                            .min_w(px(82.))
                            .h(px(26.))
                            .px(px(9.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .border_1()
                            .border_color(if rec {
                                rgb(colors.accent).into()
                            } else {
                                colors.hairline_strong()
                            })
                            .bg(if rec {
                                colors.accent_soft()
                            } else {
                                colors.content_bg(100)
                            })
                            .hover(|s| s.border_color(colors.accent_border()))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if rec {
                                colors.accent
                            } else {
                                colors.foreground
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.recording_shortcut_id.as_deref() == Some(&sc_id) {
                                    this.recording_shortcut_id = None;
                                } else {
                                    this.recording_shortcut_id = Some(sc_id.clone());
                                    this.focus_handle.focus(window, cx);
                                }
                                cx.notify();
                            }))
                            .child(if rec {
                                language.text("Press keys…", "按下组合键…").to_owned()
                            } else {
                                sc.keys
                            }),
                    )
            }),
        );

        let config_path_display = self
            .store
            .read(cx)
            .settings_path()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Portus/settings.json".to_owned());

        let version = concat!("v", env!("CARGO_PKG_VERSION"));
        let update_status = self.updater.status();

        let update_action_btn = match &update_status {
            UpdateStatus::Idle | UpdateStatus::UpToDate | UpdateStatus::Error(_) => {
                secondary_button(
                    "pref-check-updates",
                    Some(Icon::Refresh),
                    language.text("Check for Updates", "检查更新"),
                    colors,
                )
                .on_click(cx.listener(|this, _, _, _| {
                    this.updater.check_for_updates(false);
                }))
                .into_any_element()
            }
            UpdateStatus::Checking => secondary_button(
                "pref-check-updates-busy",
                None,
                language.text("Checking…", "检查中…"),
                colors,
            )
            .into_any_element(),
            UpdateStatus::Available(release) => {
                let release_click = release.clone();
                let label = if release.asset.is_some() {
                    language.text("Download & Update", "下载并更新")
                } else {
                    language.text("View Release", "前往发布页")
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        secondary_button(
                            "pref-recheck-updates",
                            Some(Icon::Refresh),
                            language.text("Check Again", "重新检查"),
                            colors,
                        )
                        .on_click(cx.listener(|this, _, _, _| {
                            this.updater.check_for_updates(false);
                        })),
                    )
                    .child(
                        primary_button("pref-download-update", None, label, colors).on_click(
                            cx.listener(move |this, _, _, _| {
                                this.updater.download_and_prepare(release_click.clone());
                            }),
                        ),
                    )
                    .into_any_element()
            }
            UpdateStatus::Downloading { .. } => secondary_button(
                "pref-cancel-update",
                None,
                language.text("Cancel", "取消"),
                colors,
            )
            .on_click(cx.listener(|this, _, _, _| {
                this.updater.cancel_download();
            }))
            .into_any_element(),
            UpdateStatus::Preparing { .. } => secondary_button(
                "pref-preparing-update",
                None,
                language.text("Preparing…", "准备中…"),
                colors,
            )
            .into_any_element(),
            UpdateStatus::ReadyToRestart { .. } => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    secondary_button(
                        "pref-recheck-updates-staged",
                        Some(Icon::Refresh),
                        language.text("Check Again", "重新检查"),
                        colors,
                    )
                    .on_click(cx.listener(|this, _, _, _| {
                        this.updater.check_for_updates(false);
                    })),
                )
                .child(
                    primary_button(
                        "pref-restart-update",
                        None,
                        language.text("Restart to Update", "重启并安装"),
                        colors,
                    )
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(PreferencesEvent::RestartToUpdate);
                    })),
                )
                .into_any_element(),
            UpdateStatus::DownloadedInstaller { installer_path, .. } => {
                let path = installer_path.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        secondary_button(
                            "pref-recheck-updates-installer",
                            Some(Icon::Refresh),
                            language.text("Check Again", "重新检查"),
                            colors,
                        )
                        .on_click(cx.listener(|this, _, _, _| {
                            this.updater.check_for_updates(false);
                        })),
                    )
                    .child(
                        primary_button(
                            "pref-open-installer",
                            None,
                            language.text("Open Installer", "打开安装包"),
                            colors,
                        )
                        .on_click(cx.listener(move |_, _, window, cx| {
                            if let Err(err) = open_external_path(&path) {
                                crate::notify::error(err, window, cx);
                            }
                        })),
                    )
                    .into_any_element()
            }
        };

        let update_detail_row = match &update_status {
            UpdateStatus::Available(release) => {
                let release_url = release.html_url.clone();
                let size_text = release
                    .asset
                    .as_ref()
                    .filter(|a| a.size > 0)
                    .map(|a| format!(" · {}", format_bytes(a.size)))
                    .unwrap_or_default();
                let summary_notes = summarize_release_notes(&release.notes);
                Some(
                    inset_row(true, colors)
                        .items_start()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(colors.foreground))
                                                .child(format!(
                                                    "{} {} → {}{}",
                                                    language.text("New version available:", "发现新版本："),
                                                    version,
                                                    release.tag_name,
                                                    size_text
                                                )),
                                        ),
                                )
                                .children(summary_notes.map(|notes| {
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(colors.secondary))
                                        .child(notes)
                                })),
                        )
                        .child(
                            secondary_button(
                                "pref-release-notes",
                                None,
                                language.text("Release Notes", "查看发布页"),
                                colors,
                            )
                            .on_click(cx.listener(move |_, _, window, cx| {
                                if let Err(err) = open_external_url(&release_url) {
                                    crate::notify::error(err, window, cx);
                                }
                            })),
                        )
                        .into_any_element(),
                )
            }
            UpdateStatus::Downloading {
                release,
                downloaded,
                total,
            } => {
                let ratio = if *total > 0 {
                    (*downloaded as f32 / *total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let pct = (ratio * 100.0).round() as u32;
                let progress_label = if *total > 0 {
                    format!(
                        "{} / {} ({pct}%)",
                        format_bytes(*downloaded),
                        format_bytes(*total)
                    )
                } else {
                    format_bytes(*downloaded)
                };
                Some(
                    inset_row(true, colors)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(colors.foreground))
                                                .child(format!(
                                                    "{} {}…",
                                                    language.text("Downloading Portus", "正在下载 Portus"),
                                                    release.tag_name
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(rgb(colors.secondary))
                                                .child(progress_label),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(5.))
                                        .rounded_full()
                                        .bg(colors.surface_glass())
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(ratio))
                                                .rounded_full()
                                                .bg(rgb(colors.accent)),
                                        ),
                                ),
                        )
                        .into_any_element(),
                )
            }
            UpdateStatus::Preparing { release } => Some(
                inset_row(true, colors)
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(colors.secondary))
                            .child(format!(
                                "{} {}…",
                                language.text(
                                    "Extracting and verifying Portus",
                                    "正在解压并校验 Portus"
                                ),
                                release.tag_name
                            )),
                    )
                    .into_any_element(),
            ),
            UpdateStatus::ReadyToRestart { release, .. } => Some(
                inset_row(true, colors)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(rgb(colors.success))
                            .child(match language {
                                Language::English => format!(
                                    "Portus {} is ready to install. Restart to apply the update.",
                                    release.tag_name
                                ),
                                Language::ChineseSimplified => format!(
                                    "Portus {} 已准备就绪，重启应用即可完成更新。",
                                    release.tag_name
                                ),
                            }),
                    )
                    .into_any_element(),
            ),
            UpdateStatus::DownloadedInstaller { release, .. } => Some(
                inset_row(true, colors)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(rgb(colors.secondary))
                            .child(match language {
                                Language::English => format!(
                                    "Downloaded Portus {} installer. Open the DMG and drag Portus.app to Applications.",
                                    release.tag_name
                                ),
                                Language::ChineseSimplified => format!(
                                    "已下载 Portus {} 安装包，请打开 DMG 并将 Portus.app 拖入 Applications 完成更新。",
                                    release.tag_name
                                ),
                            }),
                    )
                    .into_any_element(),
            ),
            UpdateStatus::Error(err) => Some(
                inset_row(true, colors)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.5))
                            .text_color(rgb(colors.danger))
                            .child(format!(
                                "{} {err}",
                                language.text("Update error:", "更新失败：")
                            )),
                    )
                    .into_any_element(),
            ),
            UpdateStatus::Idle | UpdateStatus::Checking | UpdateStatus::UpToDate => None,
        };

        let about_card = inset_card(colors)
            .child(
                div()
                    .p(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(crate::icons::app_logo(px(46.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(14.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(colors.foreground))
                                            .child("Portus"),
                                    )
                                    .child(value_pill(version.to_owned(), colors))
                                    .children(matches!(update_status, UpdateStatus::UpToDate).then(
                                        || {
                                            div()
                                                .px(px(7.))
                                                .py(px(1.))
                                                .rounded(px(999.))
                                                .bg(rgb(colors.success).alpha(0.14))
                                                .text_color(rgb(colors.success))
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(language.text("Up to date", "已是最新"))
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.secondary))
                                    .child("macOS Native SSH / SFTP / Terminal Client · Apple Silicon (GPUI)"),
                            ),
                    )
                    .child(update_action_btn),
            )
            .children(update_detail_row)
            .child(
                inset_row(true, colors)
                    .child(row_text(
                        language.text("Auto Check for Updates", "自动检查更新"),
                        language.text(
                            "Silently check for new releases in the background",
                            "在后台静默检查新版本发布通知",
                        ),
                        colors,
                    ))
                    .child(
                        toggle_switch("pref-auto-updates", saved.auto_check_updates, colors)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                let v = *checked;
                                this.save(|s| s.auto_check_updates = v, window, cx);
                            })),
                    ),
            )
            .child(
                inset_row(true, colors)
                    .child(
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
                                    .child(language.text(
                                        "Local Config & Diagnostics",
                                        "本地配置与诊断",
                                    )),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors.secondary))
                                    .child(config_path_display),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                secondary_button(
                                    "pref-open-config",
                                    None,
                                    language.text("Open Folder", "打开目录"),
                                    colors,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_config_folder(window, cx);
                                })),
                            )
                            .child(
                                secondary_button(
                                    "pref-export-diag",
                                    None,
                                    language.text("Export Diagnostics", "导出诊断日志"),
                                    colors,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.export_diagnostics(window, cx);
                                })),
                            ),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb(px(-8.))
                    .child(group_title(
                        language.text(
                            "Keyboard Shortcuts (click pill to record)",
                            "键盘快捷键（点击徽章可录制新按键）",
                        ),
                        colors,
                    ))
                    .child(
                        secondary_button(
                            "pref-reset-shortcuts",
                            None,
                            language.text("Reset Defaults", "恢复默认"),
                            colors,
                        )
                        .h(px(23.))
                        .px(px(8.))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reset_shortcuts(window, cx);
                        })),
                    ),
            )
            .child(shortcuts_card)
            .child(group_title(
                language.text("About & Updates", "关于与更新"),
                colors,
            ))
            .child(about_card)
    }
}

fn summarize_release_notes(notes: &str) -> Option<String> {
    let lines: Vec<&str> = notes
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(4)
        .collect();
    if lines.is_empty() {
        return None;
    }
    let joined = lines.join(" · ");
    let mut chars = joined.chars();
    let truncated: String = chars.by_ref().take(240).collect();
    if chars.next().is_some() {
        Some(format!("{truncated}…"))
    } else {
        Some(truncated)
    }
}

fn shortcut_meta(id: &str, language: Language) -> (&'static str, &'static str) {
    match id {
        "cmdk" => (
            language.text("Quick Connect Palette", "快速连接命令面板"),
            language.text("Fuzzy search hosts, snippets, and actions", "全局模糊搜索主机、片段与操作"),
        ),
        "new_tab" => (
            language.text("New Local Terminal", "新建本地终端"),
            language.text("Open a new local shell tab in the titlebar", "在标题栏创建新的本地 Shell 标签"),
        ),
        "new_window" => (
            language.text("New Window", "新建窗口"),
            language.text("Open a separate Portus terminal window", "打开一个新的 Portus 终端窗口"),
        ),
        "split_v" => (
            language.text("Split Vertically", "左右分屏"),
            language.text("Split the current terminal pane side by side", "在当前会话中横向拆分终端窗格"),
        ),
        "split_h" => (
            language.text("Split Horizontally", "上下分屏"),
            language.text("Split the current terminal pane top and bottom", "在当前会话中纵向拆分终端窗格"),
        ),
        "zoom_pane" => (
            language.text("Toggle Split Zoom", "切换分屏最大化"),
            language.text("Focus and expand the active split pane", "临时放大或还原当前聚焦的分屏窗格"),
        ),
        "close_tab" => (
            language.text("Close Pane / Tab", "关闭窗格 / 标签"),
            language.text("Close the focused split pane or current tab", "关闭当前聚焦的分屏窗格或标签页"),
        ),
        "clear_buffer" => (
            language.text("Clear Terminal Buffer", "清空终端缓冲区"),
            language.text("Clear terminal screen and scrollback history", "清空当前终端屏幕与历史回滚区"),
        ),
        "drawer_sftp" => (
            language.text("Toggle SFTP Drawer", "切换 SFTP 文件抽屉"),
            language.text("Expand or collapse remote files on the right", "在终端右侧快速展开/收起远程文件"),
        ),
        "drawer_snippets" => (
            language.text("Toggle Snippets Drawer", "切换命令片段抽屉"),
            language.text("Search and inject saved shell snippets", "快速检索并注入常用命令片段"),
        ),
        "settings" => (
            language.text("Open Settings", "打开设置页"),
            language.text("Jump directly to Portus Settings from anywhere", "从任意界面直接跳转到 Portus 设置"),
        ),
        "zoom_in" => (
            language.text("Zoom In Font", "放大终端字号"),
            language.text("Temporarily increase terminal font size", "临时增大当前窗口终端字体大小"),
        ),
        "zoom_out" => (
            language.text("Zoom Out Font", "缩小终端字号"),
            language.text("Temporarily decrease terminal font size", "临时减小当前窗口终端字体大小"),
        ),
        "zoom_reset" => (
            language.text("Reset Font Zoom", "重置终端字号"),
            language.text("Restore terminal font size to settings default", "恢复为设置页配置的终端字号"),
        ),
        _ => ("Shortcut", ""),
    }
}

pub(super) fn format_keystroke(event: &KeyDownEvent) -> String {
    let mut out = String::new();
    let m = event.keystroke.modifiers;
    if m.control {
        out.push('⌃');
    }
    if m.alt {
        out.push('⌥');
    }
    if m.shift {
        out.push('⇧');
    }
    if m.platform {
        out.push('⌘');
    }
    let key = event.keystroke.key.as_str();
    let display = match key {
        "space" => "Space".to_owned(),
        "escape" => "Esc".to_owned(),
        "enter" => "↩".to_owned(),
        "backspace" => "⌫".to_owned(),
        "delete" => "⌦".to_owned(),
        "tab" => "⇥".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "home" => "Home".to_owned(),
        "end" => "End".to_owned(),
        "pageup" => "PgUp".to_owned(),
        "pagedown" => "PgDn".to_owned(),
        "+" => "=".to_owned(),
        k if k.len() == 1 => k.to_uppercase(),
        k => k.to_owned(),
    };
    out.push_str(&display);
    out
}

fn eval_passphrase_strength(
    pwd: &str,
    language: Language,
    colors: Colors,
) -> (u8, &'static str, u32) {
    if pwd.is_empty() {
        return (0, language.text("Empty", "未输入"), colors.muted);
    }
    let mut s = 0u8;
    if pwd.chars().count() >= 8 {
        s += 1;
    }
    if pwd.chars().count() >= 12 {
        s += 1;
    }
    if pwd.chars().any(|c| c.is_ascii_uppercase()) && pwd.chars().any(|c| c.is_ascii_lowercase()) {
        s += 1;
    }
    if pwd.chars().any(|c| c.is_ascii_digit()) && pwd.chars().any(|c| !c.is_ascii_alphanumeric()) {
        s += 1;
    }
    match s {
        0 | 1 => (1, language.text("Weak", "较弱"), colors.danger),
        2 => (2, language.text("Fair", "中等"), colors.warning()),
        3 => (3, language.text("Good", "良好"), colors.accent),
        _ => (4, language.text("Strong", "极强"), colors.success),
    }
}


pub(super) fn is_executable(shell: &ShellSettings) -> bool {
    let path = shell.custom_path();
    if !path.is_absolute() {
        return false;
    }
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}
