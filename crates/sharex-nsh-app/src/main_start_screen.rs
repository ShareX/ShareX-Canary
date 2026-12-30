//! First-run Start Screen window (`StartScreenWindow`), ported from `crates/sharex-app/src/start_screen.rs`.
//! Offers Theme (System/Light/Dark), Accent color (8 presets + picker + Follow system), Icon pack (Modern/Legacy),
//! Spacing (Spacious/Compact), and Language, persisting immediately to `ApplicationConfig.json`.

use nsh_base::{button, switch};
use nsh_core::{
    desktop::WindowKind,
    element::{ImageSrc, desktop::window as app_window, svg as nsh_svg},
    geometry::{px, size},
    prelude::*,
};
use sharex_core::{
    SupportedLanguage,
    settings::{ApplicationConfig, ThemeOptions},
    text::enum_description,
};
use sharex_icons::{IconPack, app as i};
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, action_button, card, color_picker_panel};
use sharex_theme::Rgba8;

use crate::store::AppStore;

pub const DEFAULT_ACCENT: &str = "#09AAFF";
pub const ACCENT_PRESETS: [&str; 8] = [
    DEFAULT_ACCENT,
    "#6366F1",
    "#8B5CF6",
    "#EC4899",
    "#EF4444",
    "#F97316",
    "#10B981",
    "#64748B",
];

const LANGUAGE_NAMES: [&str; 30] = [
    "",
    "العربية (Arabic)",
    "Čeština (Czech)",
    "Dansk (Danish)",
    "Nederlands (Dutch)",
    "English",
    "Français (French)",
    "Deutsch (German)",
    "עִברִית (Hebrew)",
    "हिन्दी (Hindi)",
    "Magyar (Hungarian)",
    "Bahasa Indonesia (Indonesian)",
    "Italiano (Italian)",
    "日本語 (Japanese)",
    "한국어 (Korean)",
    "Español mexicano (Mexican Spanish)",
    "فارسی (Persian)",
    "Polski (Polish)",
    "Português (Portuguese)",
    "Português-Brasil (Portuguese-Brazil)",
    "Română (Romanian)",
    "Русский (Russian)",
    "简体中文 (Simplified Chinese)",
    "Español (Spanish)",
    "Svenska (Swedish)",
    "ไทย (Thai)",
    "繁體中文 (Traditional Chinese)",
    "Türkçe (Turkish)",
    "Українська (Ukrainian)",
    "Tiếng Việt (Vietnamese)",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];

    pub fn label(self) -> &'static str {
        tr(match self {
            ThemeChoice::System => m::StartScreen_UseSystemSetting,
            ThemeChoice::Light => m::ApplicationSettingsWindow_Light,
            ThemeChoice::Dark => m::ApplicationSettingsWindow_Dark,
        })
    }
}

pub fn theme_choice(o: &ThemeOptions) -> ThemeChoice {
    if o.use_system_theme {
        ThemeChoice::System
    } else if o.theme.eq_ignore_ascii_case("Light") {
        ThemeChoice::Light
    } else {
        ThemeChoice::Dark
    }
}

pub fn set_theme_choice(o: &mut ThemeOptions, choice: ThemeChoice) -> bool {
    if theme_choice(o) == choice {
        return false;
    }
    match choice {
        ThemeChoice::System => o.use_system_theme = true,
        ThemeChoice::Light | ThemeChoice::Dark => {
            o.theme = if choice == ThemeChoice::Light {
                "Light"
            } else {
                "Dark"
            }
            .into();
            o.use_system_theme = false;
        }
    }
    true
}

pub fn preset_color(idx: usize) -> Rgba8 {
    Rgba8::parse(ACCENT_PRESETS[idx]).expect("valid accent preset")
}

pub fn accent_color(o: &ThemeOptions) -> Rgba8 {
    Rgba8::parse(o.accent_color_hex.trim())
        .filter(|c| c.a > 0)
        .unwrap_or_else(|| preset_color(0))
}

pub fn set_accent_color(o: &mut ThemeOptions, color: Rgba8) -> bool {
    if accent_color(o) == color {
        return false;
    }
    o.accent_color_hex = color.to_hex_argb();
    true
}

pub fn selected_accent(o: &ThemeOptions) -> Option<usize> {
    let color = accent_color(o);
    (0..ACCENT_PRESETS.len()).find(|&i| preset_color(i) == color)
}

pub fn icon_pack(o: &ThemeOptions) -> IconPack {
    if o.icon_pack.eq_ignore_ascii_case("Legacy") {
        IconPack::Legacy
    } else {
        IconPack::Modern
    }
}

pub fn set_icon_pack(o: &mut ThemeOptions, pack: IconPack) -> bool {
    if icon_pack(o) == pack {
        return false;
    }
    o.icon_pack = if pack == IconPack::Legacy {
        "Legacy"
    } else {
        "Modern"
    }
    .into();
    true
}

pub fn remove_trailing_colon(text: &str) -> &str {
    text.trim_end().trim_end_matches([':', '：']).trim_end()
}

pub fn finish_start_screen(config: &mut ApplicationConfig) {
    config.show_start_screen = false;
    config.show_icon_pack_prompt = false;
}

pub fn mini_window_svg(choice: ThemeChoice, accent_start: Rgba8, accent_end: Rgba8) -> String {
    fn hex(c: Rgba8) -> String {
        format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
    }
    fn window(dark: bool) -> String {
        let (frame, frame_border, sidebar, sidebar_border, line) = if dark {
            ("#272727", "#3A3A3A", "#222222", "#333333", "#454545")
        } else {
            ("#F5F5F7", "#DBDBDF", "#FDFDFD", "#E5E5E8", "#D4D4D8")
        };
        format!(
            r##"<g clip-path="url(#frame)"><rect width="186" height="84" fill="{frame}"/><rect x="1" y="1" width="28" height="82" fill="{sidebar}"/><rect x="28" y="1" width="1" height="82" fill="{sidebar_border}"/><rect x="8" y="11" width="13" height="4" rx="2" fill="url(#accent)"/><rect x="8" y="21" width="13" height="4" rx="2" fill="{line}"/><rect x="8" y="31" width="13" height="4" rx="2" fill="{line}"/><rect x="8" y="41" width="13" height="4" rx="2" fill="{line}"/><rect x="39" y="11" width="64" height="5" rx="2.5" fill="{line}"/><rect x="39" y="22" width="96" height="5" rx="2.5" fill="{line}"/><rect x="39" y="33" width="48" height="5" rx="2.5" fill="{line}"/><rect x="39" y="49" width="46" height="13" rx="4" fill="url(#accent)"/></g><rect x="0.5" y="0.5" width="185" height="83" rx="5.5" fill="none" stroke="{frame_border}"/>"##
        )
    }
    let body = match choice {
        ThemeChoice::Light => window(false),
        ThemeChoice::Dark => window(true),
        ThemeChoice::System => format!(
            r#"{}<g clip-path="url(#split)">{}</g>"#,
            window(false),
            window(true)
        ),
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="186" height="84" viewBox="0 0 186 84"><defs><linearGradient id="accent" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient><clipPath id="frame"><rect width="186" height="84" rx="6"/></clipPath><clipPath id="split"><path d="M140,0 L186,0 L186,84 L98,84 Z"/></clipPath></defs>{body}</svg>"##,
        hex(accent_start),
        hex(accent_end)
    )
}

fn language_display(index: usize) -> String {
    if index == 0 {
        enum_description("SupportedLanguage", "Automatic").to_owned()
    } else {
        LANGUAGE_NAMES[index].to_owned()
    }
}

pub fn start_screen_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let picker_open = signal(false);
    let lang_open = signal(false);
    let rev = signal(0u64);

    let cfg_read = move || {
        let _ = rev.get();
        crate::store_settings::load_app_config()
    };

    let update_cfg = move |f: fn(&mut ApplicationConfig) -> bool,
                           arg_update: Box<dyn Fn(&mut ApplicationConfig)>| {
        let _ = f;
        crate::store_settings::update_app_config(|cfg| {
            arg_update(cfg);
        });
        crate::settings_app::apply_saved(t);
        rev.update(|v| *v += 1);
    };
    let _ = update_cfg;

    let close_fn = move || {
        store.start_screen_open.set(false);
        crate::store_settings::update_app_config(finish_start_screen);
    };

    app_window()
        .id("start-screen")
        .kind(WindowKind::Dialog)
        .parent("main")
        .default_size(size(px(700.0), px(720.0)))
        .title(move || {
            let _ = store.theme.language.get();
            tr(m::StartScreen_Welcome)
        })
        .open(move || store.start_screen_open.get())
        .on_open_change(move |change| {
            if !change.open {
                close_fn();
            }
        })
        .content(move || {
            let section_label = |key| {
                text(remove_trailing_colon(tr(key)).to_owned())
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || t.text_secondary())
            };

            let theme_tiles = {
                let mut row = view().flex_row().gap_3();
                for choice in ThemeChoice::ALL {
                    let selected = move || theme_choice(&cfg_read().theme_options) == choice;
                    let svg_markup = move || {
                        let p = t.palette();
                        mini_window_svg(choice, p.accent_start, p.accent_end)
                    };
                    row = row.child(
                        button()
                            .flex_1()
                            .p_2()
                            .gap_2()
                            .rounded(px(8.0))
                            .items_center()
                            .bg(move || t.bg_panel())
                            .border_1()
                            .border_color(move || {
                                if selected() {
                                    t.accent_border()
                                } else {
                                    t.border()
                                }
                            })
                            .on_press(move || {
                                crate::store_settings::update_app_config(|cfg| {
                                    set_theme_choice(&mut cfg.theme_options, choice);
                                });
                                crate::settings_app::apply_saved(t);
                                rev.update(|v| *v += 1);
                            })
                            .child(
                                nsh_svg(move || ImageSrc::svg_markup(&svg_markup()))
                                    .w(px(140.0))
                                    .h(px(63.0)),
                            )
                            .child(
                                text(choice.label())
                                    .text_size(px(13.0))
                                    .text_color(move || t.text_secondary()),
                            ),
                    );
                }
                row
            };

            let accent_row = {
                let can_edit = move || !cfg_read().theme_options.use_system_accent_color;
                let follow = move || cfg_read().theme_options.use_system_accent_color;
                let mut swatches = view().flex_row().items_center().gap_1();
                for idx in 0..ACCENT_PRESETS.len() {
                    let c = preset_color(idx);
                    let is_sel = move || selected_accent(&cfg_read().theme_options) == Some(idx);
                    swatches = swatches.child(
                        button()
                            .accessibility_label(ACCENT_PRESETS[idx])
                            .disabled(move || !can_edit())
                            .on_press(move || {
                                crate::store_settings::update_app_config(|cfg| {
                                    set_accent_color(&mut cfg.theme_options, c);
                                });
                                crate::settings_app::apply_saved(t);
                                rev.update(|v| *v += 1);
                            })
                            .w(px(30.0))
                            .h(px(30.0))
                            .rounded(px(15.0))
                            .items_center()
                            .justify_center()
                            .border_2()
                            .border_color(move || {
                                if is_sel() {
                                    t.text()
                                } else {
                                    Hsla::transparent_black()
                                }
                            })
                            .child(view().size(px(22.0)).rounded(px(11.0)).bg(c.to_hsla())),
                    );
                }

                let current_accent = move || accent_color(&cfg_read().theme_options);
                let custom_btn = button()
                    .accessibility_label(remove_trailing_colon(tr(
                        m::ApplicationSettingsWindow_AccentColorLabel,
                    )))
                    .disabled(move || !can_edit())
                    .on_press(move || picker_open.update(|v| *v = !*v))
                    .h(px(30.0))
                    .px_2()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(move || t.control_border())
                    .bg(move || t.control_bg())
                    .items_center()
                    .justify_center()
                    .child(
                        view()
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded(px(4.0))
                            .bg(move || current_accent().to_hsla()),
                    );

                let follow_check = button()
                    .on_press(move || {
                        crate::store_settings::update_app_config(|cfg| {
                            cfg.theme_options.use_system_accent_color =
                                !cfg.theme_options.use_system_accent_color;
                        });
                        crate::settings_app::apply_saved(t);
                        rev.update(|v| *v += 1);
                    })
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        switch()
                            .accessibility_label(tr(
                                m::ApplicationSettingsWindow_FollowSystemAccentColor,
                            ))
                            .checked(follow)
                            .on_change(move |&v: &bool| {
                                crate::store_settings::update_app_config(|cfg| {
                                    cfg.theme_options.use_system_accent_color = v;
                                });
                                crate::settings_app::apply_saved(t);
                                rev.update(|v| *v += 1);
                            })
                            .w(px(36.0))
                            .h(px(20.0))
                            .rounded(px(10.0))
                            .p(px(2.0))
                            .bg(move || {
                                if follow() {
                                    t.accent()
                                } else {
                                    t.control_border()
                                }
                            })
                            .child(
                                view()
                                    .size(px(16.0))
                                    .rounded(px(8.0))
                                    .bg(move || t.bg_main()),
                            ),
                    )
                    .child(
                        text(tr(m::ApplicationSettingsWindow_FollowSystemAccentColor))
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    );

                view()
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(swatches)
                                    .child(custom_btn),
                            )
                            .child(follow_check),
                    )
                    .child(when(
                        move || picker_open.get() && can_edit(),
                        move || {
                            static PRESETS: [Rgba8; 8] = [
                                Rgba8::rgb(0x09AAFF),
                                Rgba8::rgb(0x6366F1),
                                Rgba8::rgb(0x8B5CF6),
                                Rgba8::rgb(0xEC4899),
                                Rgba8::rgb(0xEF4444),
                                Rgba8::rgb(0xF97316),
                                Rgba8::rgb(0x10B981),
                                Rgba8::rgb(0x64748B),
                            ];
                            color_picker_panel(t, current_accent, &PRESETS, move |c| {
                                crate::store_settings::update_app_config(|cfg| {
                                    set_accent_color(&mut cfg.theme_options, c);
                                });
                                crate::settings_app::apply_saved(t);
                                rev.update(|v| *v += 1);
                            })
                        },
                    ))
            };

            let icon_pack_tiles = {
                let mut row = view().flex_row().gap_3();
                for (pack, key) in [
                    (
                        IconPack::Modern,
                        m::ApplicationSettingsWindow_IconPackModern,
                    ),
                    (
                        IconPack::Legacy,
                        m::ApplicationSettingsWindow_IconPackLegacy,
                    ),
                ] {
                    let selected = move || icon_pack(&cfg_read().theme_options) == pack;
                    row = row.child(
                        button()
                            .flex_1()
                            .px_4()
                            .py_3()
                            .rounded(px(8.0))
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .bg(move || t.bg_panel())
                            .border_1()
                            .border_color(move || {
                                if selected() {
                                    t.accent_border()
                                } else {
                                    t.border()
                                }
                            })
                            .on_press(move || {
                                crate::store_settings::update_app_config(|cfg| {
                                    set_icon_pack(&mut cfg.theme_options, pack);
                                });
                                rev.update(|v| *v += 1);
                            })
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .text_color(move || t.text())
                                    .child(sharex_nsh_ui::icon_in_pack(
                                        i::CAMERA,
                                        pack,
                                        pack == IconPack::Modern,
                                        18.0,
                                    ))
                                    .child(sharex_nsh_ui::icon_in_pack(
                                        i::SCREEN_RECORDING,
                                        pack,
                                        pack == IconPack::Modern,
                                        18.0,
                                    ))
                                    .child(sharex_nsh_ui::icon_in_pack(
                                        i::IMAGE_EDITOR,
                                        pack,
                                        pack == IconPack::Modern,
                                        18.0,
                                    ))
                                    .child(sharex_nsh_ui::icon_in_pack(
                                        i::CLOUD_UPLOAD,
                                        pack,
                                        pack == IconPack::Modern,
                                        18.0,
                                    ))
                                    .child(sharex_nsh_ui::icon_in_pack(
                                        i::HISTORY,
                                        pack,
                                        pack == IconPack::Modern,
                                        18.0,
                                    )),
                            )
                            .child(
                                text(tr(key))
                                    .text_size(px(13.0))
                                    .text_color(move || t.text_secondary()),
                            ),
                    );
                }
                row
            };

            let spacing_tiles = {
                let mut row = view().flex_row().gap_3();
                for (compact, key) in [
                    (false, m::StartScreen_Spacious),
                    (true, m::ApplicationSettingsWindow_SpacingCompact),
                ] {
                    let selected = move || cfg_read().theme_options.compact_mode == compact;
                    row = row.child(
                        button()
                            .flex_1()
                            .px_4()
                            .py_3()
                            .rounded(px(8.0))
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .bg(move || t.bg_panel())
                            .border_1()
                            .border_color(move || {
                                if selected() {
                                    t.accent_border()
                                } else {
                                    t.border()
                                }
                            })
                            .on_press(move || {
                                crate::store_settings::update_app_config(|cfg| {
                                    cfg.theme_options.compact_mode = compact;
                                });
                                crate::settings_app::apply_saved(t);
                                rev.update(|v| *v += 1);
                            })
                            .child(
                                text(tr(key))
                                    .text_size(px(13.0))
                                    .text_color(move || t.text()),
                            ),
                    );
                }
                row
            };

            let language_row = {
                let current_label = move || {
                    let lang = cfg_read().language;
                    let idx = SupportedLanguage::ALL
                        .iter()
                        .position(|&l| l == lang)
                        .unwrap_or(0);
                    language_display(idx)
                };
                let mut dropdown_items = view().gap_1();
                for (idx, &lang) in SupportedLanguage::ALL.iter().enumerate() {
                    let label = language_display(idx);
                    let active = move || cfg_read().language == lang;
                    dropdown_items = dropdown_items.child(
                        button()
                            .on_press(move || {
                                crate::store_settings::update_app_config(|cfg| {
                                    cfg.language = lang;
                                });
                                crate::settings_app::apply_saved(t);
                                lang_open.set(false);
                                rev.update(|v| *v += 1);
                            })
                            .w_full()
                            .px_3()
                            .py_1()
                            .rounded(px(4.0))
                            .bg(move || {
                                if active() {
                                    t.accent()
                                } else {
                                    Hsla::transparent_black()
                                }
                            })
                            .child(text(label).text_size(px(13.0)).text_color(move || {
                                if active() { t.accent_fg() } else { t.text() }
                            })),
                    );
                }
                view()
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(section_label(m::ApplicationSettingsWindow_LanguageLabel))
                            .child(
                                button()
                                    .on_press(move || lang_open.update(|v| *v = !*v))
                                    .h(px(32.0))
                                    .px_3()
                                    .rounded(px(6.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        text(current_label)
                                            .text_size(px(13.0))
                                            .text_color(move || t.text()),
                                    ),
                            ),
                    )
                    .child(when(
                        move || lang_open.get(),
                        move || {
                            card(t)
                                .max_h(px(180.0))
                                .child(scroll().flex_1().child(dropdown_items.clone()))
                        },
                    ))
            };

            let startup_ui = signal(crate::settings_integration::read_startup_ui(false));
            let run_at_login_row = view()
                .opacity(move || {
                    if startup_ui.get().enabled || crate::store_settings::headless() {
                        1.0_f32
                    } else {
                        0.45_f32
                    }
                })
                .child(sharex_nsh_ui::setting_toggle_row(
                    t,
                    startup_ui.get_untracked().label,
                    move || startup_ui.get().checked,
                    move |on| {
                        let now = startup_ui.get_untracked();
                        if !now.enabled {
                            return;
                        }
                        if !crate::store_settings::headless() {
                            let _ = crate::settings_integration::startup::set(on);
                        }
                        if crate::store_settings::headless() {
                            startup_ui.update(|u| u.checked = on);
                        } else {
                            startup_ui
                                .set(crate::settings_integration::read_startup_ui(now.checked));
                        }
                    },
                ));

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .child(
                    scroll().flex_1().child(
                        view()
                            .p_6()
                            .gap_3()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        view()
                                            .text_color(move || t.accent())
                                            .child(sharex_nsh_ui::icon(i::CAMERA, 32.0)),
                                    )
                                    .child(
                                        view()
                                            .gap_1()
                                            .child(
                                                text(tr(m::StartScreen_Welcome))
                                                    .text_size(px(22.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(move || t.text()),
                                            )
                                            .child(
                                                text(tr(m::StartScreen_ThankYou))
                                                    .text_size(px(13.0))
                                                    .text_color(move || t.text_secondary()),
                                            ),
                                    ),
                            )
                            .child(section_label(m::ApplicationSettingsWindow_ThemeLabel))
                            .child(theme_tiles)
                            .child(section_label(m::ApplicationSettingsWindow_AccentColorLabel))
                            .child(accent_row)
                            .child(section_label(m::ApplicationSettingsWindow_IconPackLabel))
                            .child(icon_pack_tiles)
                            .child(section_label(m::ApplicationSettingsWindow_Spacing))
                            .child(spacing_tiles)
                            .child(language_row)
                            .child(run_at_login_row),
                    ),
                )
                .child(
                    view()
                        .px_6()
                        .py_4()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .border_t_1()
                        .border_color(move || t.separator())
                        .bg(move || t.bg_panel())
                        .child(
                            text(tr(m::StartScreen_SettingsNote))
                                .text_size(px(12.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .child(action_button(
                            t,
                            tr(m::StartScreen_GetStarted),
                            ActionVariant::Primary,
                            close_fn,
                        )),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_accent_icon_pack_and_finish_helpers_work() {
        let mut o = ThemeOptions::default();
        assert_eq!(theme_choice(&o), ThemeChoice::Dark);
        assert!(set_theme_choice(&mut o, ThemeChoice::System));
        assert_eq!(theme_choice(&o), ThemeChoice::System);
        assert!(set_theme_choice(&mut o, ThemeChoice::Light));
        assert_eq!(theme_choice(&o), ThemeChoice::Light);
        assert!(!o.use_system_theme);

        assert!(set_accent_color(&mut o, preset_color(3)));
        assert_eq!(selected_accent(&o), Some(3));

        assert_eq!(icon_pack(&o), IconPack::Modern);
        assert!(set_icon_pack(&mut o, IconPack::Legacy));
        assert_eq!(icon_pack(&o), IconPack::Legacy);

        let mut cfg = ApplicationConfig::default();
        assert!(cfg.show_start_screen);
        finish_start_screen(&mut cfg);
        assert!(!cfg.show_start_screen);
        assert!(!cfg.show_icon_pack_prompt);
    }

    #[test]
    fn mini_window_svg_renders_valid_svg() {
        let svg = mini_window_svg(
            ThemeChoice::System,
            Rgba8::rgb(0x09AAFF),
            Rgba8::rgb(0x067ACC),
        );
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("clip-path=\"url(#split)\""));
    }
}
