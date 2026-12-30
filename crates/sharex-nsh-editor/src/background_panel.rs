//! NSH Background settings panel (`BackgroundSettingsPanel`): margin, padding, smart padding,
//! rounded corner, shadow radius, output ratio, background mode (Gradient/Color/Transparent/Image/Wallpaper),
//! presets, and live frame composition via `sharex_render::background`.

use image::RgbaImage;
use nsh_base::button;
use nsh_core::{file_dialog::FileFilter, geometry::px, prelude::*};
use sharex_annotate::{EditorOptions, Rgba8};
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, icon, section_heading,
    setting_slider, setting_toggle_row, status_badge,
};
use sharex_render::background::{self, Fill, GRADIENT_PRESETS, PictureLayout, Settings};
use std::sync::Arc;

pub const RATIOS: [Option<(u32, u32)>; 9] = [
    None,
    Some((1, 1)),
    Some((4, 3)),
    Some((3, 2)),
    Some((16, 9)),
    Some((5, 3)),
    Some((9, 16)),
    Some((3, 4)),
    Some((2, 3)),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BgColorTarget {
    Gradient1,
    Gradient2,
    Color,
}

pub fn background_modes() -> Vec<(&'static str, sharex_l10n::Key)> {
    let mut modes = vec![
        ("Gradient", s::MainViewModel_BackgroundModeGradient),
        ("Color", s::MainViewModel_BackgroundModeColor),
        ("Transparent", s::MainViewModel_BackgroundModeTransparent),
        ("Image", s::MainViewModel_BackgroundModeImage),
    ];
    if sharex_capture::desktop_wallpaper_supported() {
        modes.push(("Wallpaper", s::MainViewModel_BackgroundModeWallpaper));
    }
    modes
}

fn picture_layout(layout: sharex_capture::WallpaperLayout) -> PictureLayout {
    use sharex_capture::WallpaperLayout as W;
    match layout {
        W::Fill => PictureLayout::Fill,
        W::Fit => PictureLayout::Fit,
        W::Stretch | W::Span => PictureLayout::Stretch,
        W::Center => PictureLayout::Center,
        W::Tile => PictureLayout::Tile,
    }
}

/// Builds `sharex_render::background::Settings` from `EditorOptions` and `ratio`.
pub fn build_background_settings(
    options: &EditorOptions,
    source_image: &RgbaImage,
    ratio: Option<(u32, u32)>,
) -> Settings {
    let can_smart = background::smart_insets(source_image) != (0, 0, 0, 0);
    let smart = options.background_smart_padding && can_smart;
    let fill = match options.background_type.as_str() {
        "Gradient" => Fill::Gradient(
            options.background_gradient_color1,
            options.background_gradient_color2,
        ),
        "Color" => Fill::Color(options.background_color),
        "Image" => {
            let p = options.background_image_path.trim();
            if p.is_empty() {
                Fill::Transparent
            } else if let Ok(img) = sharex_imaging::load_image(std::path::Path::new(p)) {
                Fill::Image(Arc::new(img), PictureLayout::Fill)
            } else {
                Fill::Transparent
            }
        }
        "Wallpaper" => {
            if let Some(w) = sharex_capture::desktop_wallpaper()
                && let Ok(img) = sharex_imaging::load_image(&w.path)
            {
                Fill::Image(Arc::new(img), picture_layout(w.layout))
            } else {
                Fill::Transparent
            }
        }
        _ => Fill::Transparent,
    };

    Settings {
        margin: options.background_margin.max(0.0) as f32,
        padding: options.background_padding.max(0.0) as f32,
        smart_padding: smart,
        corner_radius: options.background_rounded_corner.max(0.0) as f32,
        shadow_radius: options.background_shadow_radius.max(0.0) as f32,
        shadow_color: options.shadow_color,
        ratio: ratio.map(|(w, h)| w as f32 / h as f32),
        fill,
    }
}

/// The Background mode drop-down (`bg-mode` combo box): a full width box with the current mode, and the
/// list of modes under it while open.
fn mode_dropdown(
    t: ShareXTheme,
    open: Signal<bool>,
    modes: Vec<(&'static str, sharex_l10n::Key)>,
    options_ver: Signal<u64>,
    read_options: impl Fn() -> EditorOptions + Copy + 'static,
    on_pick: impl Fn(&'static str) + Copy + 'static,
) -> impl IntoElement {
    let current_modes = modes.clone();
    let current_label = move || {
        let _ = options_ver.get();
        let kind = read_options().background_type;
        let (_, key) = current_modes
            .iter()
            .find(|(k, _)| *k == kind)
            .or_else(|| current_modes.iter().find(|(k, _)| *k == "Transparent"))
            .copied()
            .unwrap_or(("Transparent", s::MainViewModel_BackgroundModeTransparent));
        tr(key).to_owned()
    };
    let mut list = view()
        .p_1()
        .gap_1()
        .rounded(px(6.0))
        .bg(move || t.bg_popup())
        .border_1()
        .border_color(move || t.border());
    for (key, label_key) in modes {
        list = list.child(
            button()
                .on_press(move || {
                    open.set(false);
                    on_pick(key);
                })
                .accessibility_label(tr(label_key))
                .h(px(32.0))
                .px_3()
                .rounded(px(4.0))
                .items_center()
                .bg(move || {
                    let _ = options_ver.get();
                    if read_options().background_type == key {
                        t.accent()
                    } else {
                        Hsla::transparent_black()
                    }
                })
                .child(text(tr(label_key)).text_size(px(13.0)).text_color(move || {
                    let _ = options_ver.get();
                    if read_options().background_type == key {
                        t.accent_fg()
                    } else {
                        t.text()
                    }
                })),
        );
    }
    view()
        .gap_1()
        .child(
            button()
                .test_id("bg-mode")
                .on_press(move || open.set(!open.get_untracked()))
                .accessibility_label(tr(s::EditorView_Background))
                .w_full()
                .h(px(40.0))
                .px_3()
                .rounded(px(4.0))
                .flex_row()
                .items_center()
                .justify_between()
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .child(
                    text(current_label)
                        .text_size(px(13.0))
                        .text_color(move || t.text()),
                )
                .child(
                    view()
                        .text_color(move || t.text_secondary())
                        .child(icon(sharex_icons::app::CHEVRON_DOWN, 12.0)),
                ),
        )
        .child(when(move || open.get(), move || list.clone()))
}

/// Renders the left-docked Background settings sidebar (`BackgroundSettingsPanel`).
#[allow(clippy::too_many_arguments)]
pub fn background_sidebar(
    t: ShareXTheme,
    open: Signal<bool>,
    ratio: Signal<Option<(u32, u32)>>,
    options_ver: Signal<u64>,
    picker_target: Signal<Option<BgColorTarget>>,
    can_smart_pad: impl Fn() -> bool + Copy + 'static,
    read_options: impl Fn() -> EditorOptions + Copy + 'static,
    mutate_options: impl Fn(&mut dyn FnMut(&mut EditorOptions)) + Copy + 'static,
) -> impl IntoElement {
    let mode_open = signal(false);

    when(
        move || open.get(),
        move || {
            let modes = background_modes();
            let mode_combo =
                mode_dropdown(t, mode_open, modes, options_ver, read_options, move |k| {
                    picker_target.set(None);
                    mutate_options(&mut |o: &mut EditorOptions| o.background_type = k.to_string());
                });

            let mut ratio_grid = view().flex_row().flex_wrap().gap_1();
            for &r in &RATIOS {
                let label = match r {
                    None => tr(s::EditorView_Auto).to_string(),
                    Some((w, h)) => format!("{w}:{h}"),
                };
                ratio_grid = ratio_grid.child(choice_chip(
                    t,
                    label,
                    move || ratio.get() == r,
                    move || ratio.set(r),
                ));
            }

            let mut gradient_grid = view().flex_row().flex_wrap().gap_1();
            for (name, a, b) in GRADIENT_PRESETS {
                let (ca, cb) = (Rgba8::rgb(*a), Rgba8::rgb(*b));
                let tip = *name;
                gradient_grid = gradient_grid.child(
                    button()
                        .on_press(move || {
                            mutate_options(&mut |o| {
                                o.background_gradient_color1 = ca;
                                o.background_gradient_color2 = cb;
                                o.background_type = "Gradient".into();
                            });
                        })
                        .accessibility_label(tip)
                        .tooltip(sharex_nsh_ui::styled_tooltip(t, tip))
                        .w(px(52.0))
                        .h(px(30.0))
                        .rounded(px(4.0))
                        .bg(ca.to_hsla())
                        .border_1()
                        .border_color(move || t.control_border())
                        .child(
                            view()
                                .w(px(24.0))
                                .h(px(28.0))
                                .self_end()
                                .rounded_r(px(3.0))
                                .bg(cb.to_hsla()),
                        ),
                );
            }

            view()
                .w(px(290.0))
                .bg(move || t.bg_panel())
                .border_r_1()
                .border_color(move || t.border())
                .child(
                    scroll().flex_1().child(
                        view()
                            .p_4()
                            .gap_3()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        view()
                                            .text_color(move || t.text())
                                            .child(icon(sharex_icons::app::WALLPAPER, 15.0)),
                                    )
                                    .child(section_heading(t, tr(s::EditorView_Background))),
                            )
                            .child(bg_slider(
                                t,
                                tr(s::EditorView_Margin),
                                200.0,
                                move || {
                                    let _ = options_ver.get();
                                    read_options().background_margin
                                },
                                move |v| mutate_options(&mut |o| o.background_margin = v),
                            ))
                            .child(bg_slider(
                                t,
                                tr(s::EditorView_Padding),
                                200.0,
                                move || {
                                    let _ = options_ver.get();
                                    read_options().background_padding
                                },
                                move |v| mutate_options(&mut |o| o.background_padding = v),
                            ))
                            .child(
                                view()
                                    .opacity(
                                        move || if can_smart_pad() { 1.0_f32 } else { 0.45_f32 },
                                    )
                                    .child(setting_toggle_row(
                                        t,
                                        tr(s::EditorView_SmartPadding),
                                        move || {
                                            let _ = options_ver.get();
                                            can_smart_pad()
                                                && read_options().background_smart_padding
                                        },
                                        move |next| {
                                            if can_smart_pad() {
                                                mutate_options(&mut |o| {
                                                    o.background_smart_padding = next
                                                });
                                            }
                                        },
                                    )),
                            )
                            .child(bg_slider(
                                t,
                                tr(s::EditorView_RoundedCorner),
                                50.0,
                                move || {
                                    let _ = options_ver.get();
                                    read_options().background_rounded_corner
                                },
                                move |v| mutate_options(&mut |o| o.background_rounded_corner = v),
                            ))
                            .child(bg_slider(
                                t,
                                tr(s::EditorView_ShadowRadius),
                                100.0,
                                move || {
                                    let _ = options_ver.get();
                                    read_options().background_shadow_radius
                                },
                                move |v| mutate_options(&mut |o| o.background_shadow_radius = v),
                            ))
                            .child(
                                text(tr(s::EditorView_Ratio))
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || t.text()),
                            )
                            .child(ratio_grid)
                            .child(
                                text(tr(s::EditorView_Background))
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || t.text()),
                            )
                            .child(mode_combo)
                            .child(when(
                                move || {
                                    let _ = options_ver.get();
                                    read_options().background_type == "Gradient"
                                },
                                move || {
                                    view()
                                        .w_full()
                                        .gap_2()
                                        .child(
                                            view()
                                                .w_full()
                                                .flex_row()
                                                .flex_wrap()
                                                .gap_2()
                                                .child(action_button(
                                                    t,
                                                    tr(s::EditorView_Editgradientcolor1),
                                                    ActionVariant::Secondary,
                                                    move || {
                                                        let cur = picker_target.get_untracked();
                                                        picker_target.set(
                                                            if cur == Some(BgColorTarget::Gradient1)
                                                            {
                                                                None
                                                            } else {
                                                                Some(BgColorTarget::Gradient1)
                                                            },
                                                        );
                                                    },
                                                ))
                                                .child(action_button(
                                                    t,
                                                    tr(s::EditorView_Editgradientcolor2),
                                                    ActionVariant::Secondary,
                                                    move || {
                                                        let cur = picker_target.get_untracked();
                                                        picker_target.set(
                                                            if cur == Some(BgColorTarget::Gradient2)
                                                            {
                                                                None
                                                            } else {
                                                                Some(BgColorTarget::Gradient2)
                                                            },
                                                        );
                                                    },
                                                )),
                                        )
                                        .child(gradient_grid.clone())
                                },
                            ))
                            .child(when(
                                move || {
                                    let _ = options_ver.get();
                                    read_options().background_type == "Color"
                                },
                                move || {
                                    card(t).p_2().gap_2().child(action_button(
                                        t,
                                        tr(s::EditorView_Editbackgroundcolor),
                                        ActionVariant::Secondary,
                                        move || {
                                            let cur = picker_target.get_untracked();
                                            picker_target.set(
                                                if cur == Some(BgColorTarget::Color) {
                                                    None
                                                } else {
                                                    Some(BgColorTarget::Color)
                                                },
                                            );
                                        },
                                    ))
                                },
                            ))
                            .child(when(
                                move || {
                                    let _ = options_ver.get();
                                    read_options().background_type == "Image"
                                },
                                move || {
                                    view()
                                        .gap_2()
                                        .child(action_button(
                                            t,
                                            tr(s::EditorView_BrowsebackgroundimageEllipsis),
                                            ActionVariant::Secondary,
                                            move || {
                                                let picked = file_dialog()
                                                    .title(tr(
                                                        s::EditorView_BrowsebackgroundimageEllipsis,
                                                    ))
                                                    .filter(FileFilter::new(
                                                        sharex_nsh_ui::image_file_filter_label(),
                                                        [
                                                            "png", "jpg", "jpeg", "bmp", "gif",
                                                            "webp",
                                                        ],
                                                    ))
                                                    .open_file();
                                                spawn(async move {
                                                    if let Ok(Some(path)) = picked.await {
                                                        let txt =
                                                            path.to_string_lossy().into_owned();
                                                        mutate_options(&mut |o| {
                                                            o.background_image_path = txt.clone();
                                                            o.background_type = "Image".into();
                                                        });
                                                    }
                                                });
                                            },
                                        ))
                                        .child(when(
                                            move || {
                                                let _ = options_ver.get();
                                                !read_options()
                                                    .background_image_path
                                                    .trim()
                                                    .is_empty()
                                            },
                                            move || {
                                                view()
                                                    .gap_1()
                                                    .child(
                                                        text(tr(s::EditorView_Backgroundimage))
                                                            .text_size(px(11.0))
                                                            .text_color(move || t.text_secondary()),
                                                    )
                                                    .child(
                                                        text(move || {
                                                            let _ = options_ver.get();
                                                            read_options().background_image_path
                                                        })
                                                        .text_size(px(11.0))
                                                        .text_color(move || t.text()),
                                                    )
                                            },
                                        ))
                                },
                            )),
                    ),
                )
        },
    )
}

/// Floating overlay for the Background color / gradient stop picker so it never clips
/// at the bottom of the sidebar on 800 px high screens.
pub fn background_color_picker_overlay(
    t: ShareXTheme,
    open: Signal<bool>,
    options_ver: Signal<u64>,
    picker_target: Signal<Option<BgColorTarget>>,
    read_options: impl Fn() -> EditorOptions + Copy + 'static,
    mutate_options: impl Fn(&mut dyn FnMut(&mut EditorOptions)) + Copy + 'static,
) -> impl IntoElement {
    const PRESETS: &[Rgba8] = &[
        Rgba8::rgb(0x1E293B),
        Rgba8::rgb(0x09AAFF),
        Rgba8::rgb(0x16C60C),
        Rgba8::rgb(0xE81123),
        Rgba8::rgb(0xF59E0B),
        Rgba8::rgb(0xFFFFFF),
        Rgba8::rgb(0x000000),
    ];

    when(
        move || open.get() && picker_target.get().is_some(),
        move || {
            let target = picker_target
                .get_untracked()
                .unwrap_or(BgColorTarget::Color);
            let title = match target {
                BgColorTarget::Gradient1 => tr(s::EditorView_Editgradientcolor1),
                BgColorTarget::Gradient2 => tr(s::EditorView_Editgradientcolor2),
                BgColorTarget::Color => tr(s::EditorView_Editbackgroundcolor),
            };
            let get_color = move || {
                let _ = options_ver.get();
                let opts = read_options();
                match target {
                    BgColorTarget::Gradient1 => opts.background_gradient_color1,
                    BgColorTarget::Gradient2 => opts.background_gradient_color2,
                    BgColorTarget::Color => opts.background_color,
                }
            };
            let set_color = move |c: Rgba8| {
                mutate_options(&mut |o| match target {
                    BgColorTarget::Gradient1 => o.background_gradient_color1 = c,
                    BgColorTarget::Gradient2 => o.background_gradient_color2 = c,
                    BgColorTarget::Color => o.background_color = c,
                });
            };
            view()
                .absolute()
                .inset_0()
                .bg(Hsla {
                    h: 0.0,
                    s: 0.0,
                    l: 0.0,
                    a: 0.35,
                })
                .items_center()
                .justify_center()
                .p_4()
                .child(
                    card(t)
                        .w(px(300.0))
                        .p_3()
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    text(title)
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || t.text()),
                                )
                                .child(action_button(
                                    t,
                                    tr(s::ToolbarCustomizationDialogView_OK),
                                    ActionVariant::Secondary,
                                    move || picker_target.set(None),
                                )),
                        )
                        .child(sharex_nsh_ui::color_picker_panel_with_screen(
                            t,
                            get_color,
                            PRESETS,
                            set_color,
                            crate::screen_pick::pick_screen(set_color),
                        )),
                )
        },
    )
}

fn bg_slider(
    t: ShareXTheme,
    label: &'static str,
    max: f64,
    value: impl Fn() -> f64 + Copy + 'static,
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
                .child(status_badge(t, move || format!("{:.0} px", value()))),
        )
        .child(setting_slider(t, label, 0.0, max, 1.0, value, on_change))
}
