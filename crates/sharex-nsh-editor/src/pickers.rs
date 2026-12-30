//! Popups and pickers for NSH Image Editor: font family, font size, cursor type, emoji picker,
//! and shadow options.

pub use crate::emoji;

use crate::cursors;
use nsh_base::{button, input};
use nsh_core::{
    element::{ImageSrc, image as nsh_image},
    geometry::px,
    prelude::*,
};
use sharex_annotate::{CursorType, Rgba8};
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, setting_slider,
};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub const FONT_SIZES: [f32; 12] = [
    10.0, 13.0, 16.0, 20.0, 24.0, 30.0, 48.0, 72.0, 96.0, 144.0, 216.0, 288.0,
];

pub fn matches_font_search(family: &str, query: &str) -> bool {
    let fold = |text: &str| {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let q = fold(query);
    q.is_empty() || fold(family).contains(&q)
}

pub fn parse_font_size(text: &str) -> Option<f32> {
    let mut value = text.trim();
    if value.len() >= 2
        && value.is_char_boundary(value.len() - 2)
        && value[value.len() - 2..].eq_ignore_ascii_case("pt")
    {
        value = value[..value.len() - 2].trim_end();
    }
    let parsed: f32 = value.replace(',', ".").parse().ok()?;
    if !parsed.is_finite() || parsed <= 0.0 {
        return None;
    }
    Some((parsed.clamp(1.0, 1000.0) * 10.0).round() / 10.0)
}

fn pixmap_to_src(pm: &tiny_skia::Pixmap) -> ImageSrc {
    let w = pm.width();
    let h = pm.height();
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for px_bytes in pm.data().chunks_exact(4) {
        let a = px_bytes[3] as u32;
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(px_bytes);
        } else {
            let unpremul = |c: u8| ((c as u32 * 255 + a / 2) / a).min(255) as u8;
            rgba.extend_from_slice(&[
                unpremul(px_bytes[0]),
                unpremul(px_bytes[1]),
                unpremul(px_bytes[2]),
                px_bytes[3],
            ]);
        }
    }
    ImageSrc::rgba(w, h, rgba)
}

fn emoji_preview(index: usize) -> Option<ImageSrc> {
    static CACHE: OnceLock<Mutex<HashMap<usize, Option<ImageSrc>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(index)
        .or_insert_with(|| {
            let item = emoji::catalog().get(index)?;
            let pm = sharex_render::emoji::render(
                &item.unicode,
                40,
                sharex_render::emoji::PREVIEW_PADDING,
            )?;
            Some(pixmap_to_src(&pm))
        })
        .clone()
}

/// Font family picker dropdown panel (`FontFamilyPickerDropdown`).
pub fn font_family_picker_panel(
    t: ShareXTheme,
    selected: impl Fn() -> String + 'static,
    on_pick: impl Fn(String) + Copy + 'static,
) -> impl IntoElement {
    let selected = std::rc::Rc::new(selected);
    let query = signal(String::new());
    let matches = computed(move || {
        let q = query.get();
        sharex_render::text::font_families()
            .iter()
            .filter(|f| matches_font_search(f, &q))
            .cloned()
            .collect::<Vec<_>>()
    });

    card(t)
        .w(px(260.0))
        .max_h(px(340.0))
        .p_2()
        .gap_2()
        .bg(move || t.bg_popup())
        .child(
            input()
                .value(move || query.get())
                .on_change(move |v: &str| query.set(v.to_owned()))
                .placeholder(tr(s::FontFamilyPickerDropdown_SearchfontsEllipsis))
                .h(px(32.0))
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        )
        .child(when(
            move || matches.with(Vec::is_empty),
            move || {
                text(tr(s::FontFamilyPickerDropdown_Nomatchingfonts))
                    .text_size(px(12.0))
                    .text_color(move || t.text_secondary())
            },
        ))
        .child(scroll().max_h(px(260.0)).child(dynamic(move || {
            let cur = selected();
            matches.with(|list| {
                list.iter()
                    .take(120)
                    .map(|family| {
                        let fam = family.clone();
                        let fam_click = fam.clone();
                        let active = fam == cur;
                        button()
                            .on_press(move || on_pick(fam_click.clone()))
                            .w_full()
                            .h(px(28.0))
                            .px_2()
                            .rounded(px(4.0))
                            .flex_row()
                            .items_center()
                            .bg(move || {
                                if active {
                                    t.accent()
                                } else {
                                    Hsla::transparent_black()
                                }
                            })
                            .child(
                                text(fam).text_size(px(13.0)).text_color(move || {
                                    if active { t.accent_fg() } else { t.text() }
                                }),
                            )
                    })
                    .collect::<Vec<_>>()
            })
        })))
}

/// Font size picker dropdown panel (`FontSizePickerDropdown`).
pub fn font_size_picker_panel(
    t: ShareXTheme,
    selected: impl Fn() -> f32 + Copy + 'static,
    on_pick: impl Fn(f32) + Copy + 'static,
) -> impl IntoElement {
    let custom_text = signal(format!("{}", selected()));

    let mut list = view().gap_1();
    for size in FONT_SIZES {
        list = list.child(
            button()
                .on_press(move || {
                    custom_text.set(format!("{size}"));
                    on_pick(size);
                })
                .w_full()
                .h(px(28.0))
                .px_2()
                .rounded(px(4.0))
                .items_center()
                .justify_center()
                .bg(move || {
                    if (selected() - size).abs() < 0.05 {
                        t.accent()
                    } else {
                        Hsla::transparent_black()
                    }
                })
                .child(
                    text(format!("{size} pt"))
                        .text_size(px(12.0))
                        .text_color(move || {
                            if (selected() - size).abs() < 0.05 {
                                t.accent_fg()
                            } else {
                                t.text()
                            }
                        }),
                ),
        );
    }

    card(t)
        .w(px(110.0))
        .p_2()
        .gap_2()
        .bg(move || t.bg_popup())
        .child(
            input()
                .value(move || custom_text.get())
                .on_change(move |v: &str| custom_text.set(v.to_owned()))
                .on_submit(move |v: &str| {
                    if let Some(sz) = parse_font_size(v) {
                        on_pick(sz);
                    }
                })
                .h(px(28.0))
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_size(px(12.0))
                .text_color(move || t.text()),
        )
        .child(scroll().max_h(px(280.0)).child(list))
}

/// Cursor type picker dropdown (`CursorTypePickerDropdown`).
pub fn cursor_type_picker_panel(
    t: ShareXTheme,
    selected: impl Fn() -> CursorType + Copy + 'static,
    on_pick: impl Fn(CursorType) + Copy + 'static,
) -> impl IntoElement {
    let mut rows = view().gap_1();
    for ct in CursorType::ALL {
        let name = cursors::display_name(ct);
        let preview = cursors::preview_src(ct, 24);
        rows = rows.child(
            button()
                .on_press(move || on_pick(ct))
                .w_full()
                .h(px(30.0))
                .px_2()
                .rounded(px(4.0))
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .bg(move || {
                    if selected() == ct {
                        t.accent()
                    } else {
                        Hsla::transparent_black()
                    }
                })
                .child(text(name).text_size(px(13.0)).text_color(move || {
                    if selected() == ct {
                        t.accent_fg()
                    } else {
                        t.text()
                    }
                }))
                .children(preview.map(|src| nsh_image(src).size(px(20.0)))),
        );
    }

    card(t)
        .w(px(190.0))
        .max_h(px(360.0))
        .p_2()
        .bg(move || t.bg_popup())
        .child(scroll().max_h(px(340.0)).child(rows))
}

/// Shadow options popup (`ShadowOptionsPopup`).
pub fn shadow_options_panel(
    t: ShareXTheme,
    shadow_color: impl Fn() -> Rgba8 + Copy + 'static,
    blur: impl Fn() -> f64 + Copy + 'static,
    opacity: impl Fn() -> f64 + Copy + 'static,
    offset_x: impl Fn() -> f64 + Copy + 'static,
    offset_y: impl Fn() -> f64 + Copy + 'static,
    on_color: impl Fn(Rgba8) + Copy + 'static,
    on_blur: impl Fn(f64) + Copy + 'static,
    on_opacity: impl Fn(f64) + Copy + 'static,
    on_offset_x: impl Fn(f64) + Copy + 'static,
    on_offset_y: impl Fn(f64) + Copy + 'static,
    on_screen_pick: Option<impl Fn() + Copy + 'static>,
) -> impl IntoElement {
    let color_open = signal(false);
    const PRESETS: &[Rgba8] = &[
        Rgba8::rgb(0x000000),
        Rgba8::rgb(0x333333),
        Rgba8::rgb(0x1E293B),
        Rgba8::rgb(0x09AAFF),
        Rgba8::rgb(0xE81123),
        Rgba8::rgb(0xFFFFFF),
    ];

    card(t)
        .w(px(260.0))
        .p_3()
        .gap_2()
        .bg(move || t.bg_popup())
        .child(
            text(tr(s::AnnotationToolbar_Shadow))
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || t.accent()),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(tr(s::AnnotationToolbar_Color))
                        .text_size(px(12.0))
                        .text_color(move || t.text()),
                )
                .child(
                    button()
                        .on_press(move || color_open.set(!color_open.get_untracked()))
                        .accessibility_label(tr(s::AnnotationToolbar_Shadowcolor))
                        .tooltip(sharex_nsh_ui::styled_tooltip(
                            t,
                            tr(s::AnnotationToolbar_Shadowcolor),
                        ))
                        .w(px(48.0))
                        .h(px(26.0))
                        .rounded(px(4.0))
                        .bg(move || shadow_color().to_hsla())
                        .border_1()
                        .border_color(move || t.control_border()),
                ),
        )
        .child(when(
            move || color_open.get(),
            move || {
                sharex_nsh_ui::color_picker_panel_with_screen(
                    t,
                    shadow_color,
                    PRESETS,
                    on_color,
                    on_screen_pick,
                )
            },
        ))
        .child(slider_with_badge(
            t,
            tr(s::AnnotationToolbar_Blur),
            0.0,
            200.0,
            1.0,
            blur,
            move |v| format!("{:.0} px", v),
            on_blur,
        ))
        .child(slider_with_badge(
            t,
            tr(s::AnnotationToolbar_Opacity),
            0.0,
            1.0,
            0.01,
            opacity,
            move |v| format!("{:.0}%", v * 100.0),
            on_opacity,
        ))
        .child(slider_with_badge(
            t,
            tr(s::AnnotationToolbar_OffsetX),
            -200.0,
            200.0,
            1.0,
            offset_x,
            move |v| format!("{:.0} px", v),
            on_offset_x,
        ))
        .child(slider_with_badge(
            t,
            tr(s::AnnotationToolbar_OffsetY),
            -200.0,
            200.0,
            1.0,
            offset_y,
            move |v| format!("{:.0} px", v),
            on_offset_y,
        ))
}

fn slider_with_badge(
    t: ShareXTheme,
    label: &'static str,
    min: f64,
    max: f64,
    step: f64,
    value: impl Fn() -> f64 + Copy + 'static,
    fmt: impl Fn(f64) -> String + Copy + 'static,
    on_change: impl Fn(f64) + Copy + 'static,
) -> impl IntoElement {
    view()
        .gap_1()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(text(label).text_size(px(12.0)).text_color(move || t.text()))
                .child(sharex_nsh_ui::status_badge(t, move || fmt(value()))),
        )
        .child(setting_slider(t, label, min, max, step, value, on_change))
}

/// Emoji Picker modal overlay (`EmojiPickerDialogView`).
pub fn emoji_picker_modal(
    t: ShareXTheme,
    open: Signal<bool>,
    on_select: impl Fn(String, String) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let query = signal(String::new());
    let group_idx = signal(0usize);
    let groups = emoji::groups();

    let queried = computed(move || {
        let q = query.get();
        let idx = group_idx.get();
        let group = groups.get(idx).map(String::as_str).unwrap_or("");
        emoji::query(group, &q)
    });

    when(
        move || open.get(),
        move || {
            let mut group_chips = view().flex_row().flex_wrap().gap_1();
            for (idx, name) in groups.iter().enumerate() {
                let label = name.clone();
                group_chips = group_chips.child(choice_chip(
                    t,
                    label,
                    move || group_idx.get() == idx,
                    move || group_idx.set(idx),
                ));
            }

            view()
                .absolute()
                .inset_0()
                .bg(Hsla {
                    h: 0.0,
                    s: 0.0,
                    l: 0.0,
                    a: 0.55,
                })
                .items_center()
                .justify_center()
                .p_6()
                .on_key_down(move |e: &KeyEvent| {
                    if e.key == "Escape" {
                        on_cancel();
                    }
                })
                .child(
                    card(t)
                        .w(px(740.0))
                        .h(px(580.0))
                        .p_4()
                        .gap_3()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    input()
                                        .value(move || query.get())
                                        .on_change(move |v: &str| query.set(v.to_owned()))
                                        .placeholder(move || {
                                            let (_, total) = queried.get();
                                            tr(s::EmojiPickerDialogView_SearchEmojisCount)
                                                .replace("{0}", &total.to_string())
                                        })
                                        .flex_1()
                                        .h(px(34.0))
                                        .px_3()
                                        .rounded(px(4.0))
                                        .bg(move || t.control_bg())
                                        .border_1()
                                        .border_color(move || t.control_border())
                                        .text_color(move || t.text()),
                                )
                                .child(action_button(
                                    t,
                                    tr(s::EmojiPickerDialogView_Cancel),
                                    ActionVariant::Secondary,
                                    on_cancel,
                                )),
                        )
                        .child(group_chips)
                        .child(when(
                            move || queried.with(|(list, _)| list.is_empty()),
                            move || {
                                view()
                                    .flex_1()
                                    .items_center()
                                    .justify_center()
                                    .gap_2()
                                    .child(
                                        text(tr(s::EmojiPickerDialogView_NoMatches))
                                            .text_size(px(14.0))
                                            .text_color(move || t.text()),
                                    )
                                    .child(
                                        text(tr(s::EmojiPickerDialogView_TryDifferentKeyword))
                                            .text_size(px(12.0))
                                            .text_color(move || t.text_secondary()),
                                    )
                                    .child(action_button(
                                        t,
                                        tr(s::EmojiPickerDialogView_Cancel),
                                        ActionVariant::Secondary,
                                        on_cancel,
                                    ))
                            },
                        ))
                        .child(when(
                            move || queried.with(|(list, _)| !list.is_empty()),
                            move || {
                                scroll().flex_1().child(
                                    view().flex_row().flex_wrap().gap_1().child(dynamic(
                                        move || {
                                            queried.with(|(indices, _)| {
                                                indices
                                                    .iter()
                                                    .take(180)
                                                    .map(|&idx| {
                                                        let entry = &emoji::catalog()[idx];
                                                        let unicode = entry.unicode.clone();
                                                        let name = entry.name.clone();
                                                        let tip = name.clone();
                                                        let glyph =
                                                            sharex_render::emoji::glyph(&unicode);
                                                        let preview = emoji_preview(idx);
                                                        button()
                                                            .on_press(move || {
                                                                on_select(
                                                                    unicode.clone(),
                                                                    name.clone(),
                                                                )
                                                            })
                                                            .accessibility_label(tip.clone())
                                                            .tooltip(sharex_nsh_ui::styled_tooltip(
                                                                t, tip,
                                                            ))
                                                            .size(px(48.0))
                                                            .rounded(px(6.0))
                                                            .items_center()
                                                            .justify_center()
                                                            .bg(move || t.control_bg())
                                                            .border_1()
                                                            .border_color(move || {
                                                                t.control_border()
                                                            })
                                                            .child(match preview {
                                                                Some(src) => nsh_image(src)
                                                                    .size(px(36.0))
                                                                    .into_element(),
                                                                None => text(glyph)
                                                                    .text_size(px(22.0))
                                                                    .into_element(),
                                                            })
                                                    })
                                                    .collect::<Vec<_>>()
                                            })
                                        },
                                    )),
                                )
                            },
                        )),
                )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_search_and_size_parsing_match_gpui() {
        assert!(matches_font_search("Segoe UI", "segoeui"));
        assert!(!matches_font_search("Arial", "segoe"));
        assert_eq!(parse_font_size(" 36.54 pt"), Some(36.5));
        assert_eq!(parse_font_size("5000"), Some(1000.0));
        assert_eq!(parse_font_size("0"), None);
    }
}
