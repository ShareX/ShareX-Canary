//! Full-parity Color Picker window (`ShareX.HelpersLib.ColorPickerWindow`), #2009.
//!
//! Uses `sharex_tools::color_picker` for the 6-mode 2D color box & slider rendering/sampling and
//! `sharex_imaging::color_convert` + `sharex_imaging::color::color_name` for exact RGBA/HSB/CMYK/Hex/Decimal conversion.

use nsh_base::button;
use nsh_core::{
    element::ImageSrc,
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_icons::app as i;
use sharex_imaging::color::color_name;
use sharex_imaging::color_convert::{self as cc, Cmyk, ColorFormat, Hsb};
use sharex_l10n::{helpers as h, tr};
use sharex_nsh_ui::{ActionVariant, card, choice_chip, icon};
use sharex_tools::color_picker::{self as model, DrawStyle};

use crate::{
    store::AppStore,
    tool_windows::{
        caption, copy_text_to_clipboard, panel_heading, read_clipboard_text, rgba_array_hsla,
        tool_btn, tool_input_fn, tool_window,
    },
};

const BOX_SIZE: u32 = 220;
const SLIDER_W: u32 = 28;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColorField {
    Name,
    Hex,
    Decimal,
    Red,
    Green,
    Blue,
    Alpha,
    Cyan,
    Magenta,
    Yellow,
    Key,
    Hue,
    Saturation,
    Brightness,
}

impl ColorField {
    fn maximum(self) -> Option<i64> {
        match self {
            Self::Name | Self::Hex => None,
            Self::Decimal => Some(16_777_215),
            Self::Red | Self::Green | Self::Blue | Self::Alpha => Some(255),
            Self::Hue => Some(360),
            _ => Some(100),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Name => tr(h::ColorPickerWindow_Color_name),
            Self::Hex => tr(h::ColorPickerWindow_Hex),
            Self::Decimal => tr(h::ColorPickerWindow_Decimal),
            Self::Red => tr(h::ColorPickerWindow_Red),
            Self::Green => tr(h::ColorPickerWindow_Green),
            Self::Blue => tr(h::ColorPickerWindow_Blue),
            Self::Alpha => tr(h::ColorPickerWindow_Alpha),
            Self::Cyan => tr(h::ColorPickerWindow_Cyan_percent),
            Self::Magenta => tr(h::ColorPickerWindow_Magenta_percent),
            Self::Yellow => tr(h::ColorPickerWindow_Yellow_percent),
            Self::Key => tr(h::ColorPickerWindow_Key_percent),
            Self::Hue => tr(h::ColorPickerWindow_Hue_degrees),
            Self::Saturation => tr(h::ColorPickerWindow_Saturation_percent),
            Self::Brightness => tr(h::ColorPickerWindow_Brightness_percent),
        }
    }
}

fn field_value(field: ColorField, c: [u8; 4]) -> String {
    let hsb = Hsb::from_rgba(c);
    let cmyk = Cmyk::from_rgba(c).percent();
    let round = |v: f64| (v.round_ties_even() as i64).to_string();
    match field {
        ColorField::Name => color_name([c[0], c[1], c[2]]),
        ColorField::Hex => format!("#{}", cc::to_hex(c, ColorFormat::Rgb)),
        ColorField::Decimal => cc::to_decimal(c, ColorFormat::Rgb).to_string(),
        ColorField::Red => c[0].to_string(),
        ColorField::Green => c[1].to_string(),
        ColorField::Blue => c[2].to_string(),
        ColorField::Alpha => c[3].to_string(),
        ColorField::Cyan => round(cmyk[0]),
        ColorField::Magenta => round(cmyk[1]),
        ColorField::Yellow => round(cmyk[2]),
        ColorField::Key => round(cmyk[3]),
        ColorField::Hue => round(hsb.hue360()),
        ColorField::Saturation => round(hsb.saturation100()),
        ColorField::Brightness => round(hsb.brightness100()),
    }
}

fn parse_num(text: &str, max: i64) -> Option<i64> {
    let t = text.trim();
    let v = t.parse::<i64>().ok().or_else(|| {
        t.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v.round_ties_even() as i64)
    })?;
    Some(v.clamp(0, max))
}

fn parse_hex(text: &str) -> Option<[u8; 4]> {
    let t = text.trim();
    let fmt = if t.trim_start_matches('#').len() == 8 {
        ColorFormat::Rgba
    } else {
        ColorFormat::Rgb
    };
    cc::from_hex(t, fmt)
}

fn apply_field_edit(field: ColorField, text: &str, current: [u8; 4]) -> Option<[u8; 4]> {
    match field {
        ColorField::Name => None,
        ColorField::Hex => parse_hex(text),
        ColorField::Decimal => parse_num(text, 16_777_215).map(|v| cc::from_decimal(v as i32)),
        ColorField::Red => {
            parse_num(text, 255).map(|v| [v as u8, current[1], current[2], current[3]])
        }
        ColorField::Green => {
            parse_num(text, 255).map(|v| [current[0], v as u8, current[2], current[3]])
        }
        ColorField::Blue => {
            parse_num(text, 255).map(|v| [current[0], current[1], v as u8, current[3]])
        }
        ColorField::Alpha => {
            parse_num(text, 255).map(|v| [current[0], current[1], current[2], v as u8])
        }
        ColorField::Hue | ColorField::Saturation | ColorField::Brightness => {
            let max = field.maximum()?;
            let v = parse_num(text, max)? as i32;
            let hsb = Hsb::from_rgba(current);
            let h = if field == ColorField::Hue {
                v
            } else {
                hsb.hue360().round_ties_even() as i32
            };
            let s = if field == ColorField::Saturation {
                v
            } else {
                hsb.saturation100().round_ties_even() as i32
            };
            let b = if field == ColorField::Brightness {
                v
            } else {
                hsb.brightness100().round_ties_even() as i32
            };
            Some(Hsb::from_degrees(h, s, b, current[3]).to_rgba())
        }
        ColorField::Cyan | ColorField::Magenta | ColorField::Yellow | ColorField::Key => {
            let v = parse_num(text, 100)? as i32;
            let cmyk = Cmyk::from_rgba(current).percent();
            let c = if field == ColorField::Cyan {
                v
            } else {
                cmyk[0].round_ties_even() as i32
            };
            let m = if field == ColorField::Magenta {
                v
            } else {
                cmyk[1].round_ties_even() as i32
            };
            let y = if field == ColorField::Yellow {
                v
            } else {
                cmyk[2].round_ties_even() as i32
            };
            let k = if field == ColorField::Key {
                v
            } else {
                cmyk[3].round_ties_even() as i32
            };
            Some(Cmyk::from_percent(c, m, y, k, current[3]).to_rgba())
        }
    }
}

fn draw_style_label(style: DrawStyle) -> &'static str {
    match style {
        DrawStyle::Hue => tr(h::ColorPickerWindow_Hue),
        DrawStyle::Saturation => tr(h::ColorPickerWindow_Saturation),
        DrawStyle::Brightness => tr(h::ColorPickerWindow_Brightness),
        DrawStyle::Red => tr(h::ColorPickerWindow_Red),
        DrawStyle::Green => tr(h::ColorPickerWindow_Green),
        DrawStyle::Blue => tr(h::ColorPickerWindow_Blue),
    }
}

const ALL_STYLES: [DrawStyle; 6] = [
    DrawStyle::Hue,
    DrawStyle::Saturation,
    DrawStyle::Brightness,
    DrawStyle::Red,
    DrawStyle::Green,
    DrawStyle::Blue,
];

fn copy_format_text(idx: usize, c: [u8; 4]) -> String {
    let hsb = Hsb::from_rgba(c);
    let cmyk = Cmyk::from_rgba(c).percent();
    let d = cc::one_decimal;
    match idx {
        0 => cc::all_details(c),
        1 => format!("{}, {}, {}", c[0], c[1], c[2]),
        2 => format!("#{}", cc::to_hex(c, ColorFormat::Rgb)),
        3 => format!(
            "{}°, {}%, {}%",
            d(hsb.hue360()),
            d(hsb.saturation100()),
            d(hsb.brightness100())
        ),
        4 => format!(
            "{}%, {}%, {}%, {}%",
            d(cmyk[0]),
            d(cmyk[1]),
            d(cmyk[2]),
            d(cmyk[3])
        ),
        _ => cc::to_decimal(c, ColorFormat::Rgb).to_string(),
    }
}

pub(crate) fn color_picker_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let color = signal([255u8, 0, 0, 255]);
    let previous = signal([255u8, 0, 0, 255]);
    let has_previous = signal(false);
    let style = signal(DrawStyle::Hue);
    let recent_selected = signal(false);
    let copy_menu_open = signal(false);
    let recent_colors = signal(Vec::<[u8; 4]>::new());
    let status = signal(String::new());
    let hex_draft = signal(String::from("#FF0000"));

    let pick_color = move |next: [u8; 4]| {
        previous.set(color.get_untracked());
        has_previous.set(true);
        color.set(next);
        hex_draft.set(field_value(ColorField::Hex, next));
    };

    let set_live_color = move |next: [u8; 4]| {
        color.set(next);
        hex_draft.set(field_value(ColorField::Hex, next));
    };

    let box_src = computed(move || {
        let c = color.get();
        let s = style.get();
        let rgba = model::render(s, false, BOX_SIZE, BOX_SIZE, c);
        ImageSrc::rgba(BOX_SIZE, BOX_SIZE, rgba)
    });

    let slider_src = computed(move || {
        let c = color.get();
        let s = style.get();
        let rgba = model::render(s, true, SLIDER_W, BOX_SIZE, c);
        ImageSrc::rgba(SLIDER_W, BOX_SIZE, rgba)
    });

    tool_window(
        "color-picker-window",
        tr(h::ColorPickerWindow_Title),
        820.0,
        660.0,
        740.0,
        560.0,
        tools.color_picker_open,
        move || {
            let c = color.get_untracked();
            recent_colors.update(|list| model::add_recent_color(list, c));
        },
        move || {
            let _ = tools.color_picker_rev.get();
            let field_row = move |field: ColorField| {
                let readonly = field == ColorField::Name;
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(view().w(px(92.0)).child(caption(t, field.label())))
                    .child(view().flex_1().child(tool_input_fn(
                        t,
                        move || {
                            if field == ColorField::Hex {
                                hex_draft.get()
                            } else {
                                field_value(field, color.get())
                            }
                        },
                        move |v| {
                            if field == ColorField::Hex {
                                hex_draft.set(v.to_owned());
                            }
                            if let Some(next) = apply_field_edit(field, v, color.get_untracked()) {
                                color.set(next);
                                if field != ColorField::Hex {
                                    hex_draft.set(field_value(ColorField::Hex, next));
                                }
                            }
                        },
                        field.label(),
                        move || readonly,
                    )))
            };

            let mode_bar = {
                let mut row = view().flex_row().flex_wrap().items_center().gap_1();
                row = row.child(caption(t, tr(h::ColorPickerWindow_Color_mode)));
                for mode in ALL_STYLES {
                    row = row.child(choice_chip(
                        t,
                        draw_style_label(mode),
                        move || style.get() == mode,
                        move || style.set(mode),
                    ));
                }
                row
            };

            let color_box = view()
                .flex_row()
                .gap_3()
                .child(
                    view()
                        .size(px(BOX_SIZE as f32))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(move || t.control_border())
                        .on_press_down(move |ev: &PressEvent| {
                            let next = model::color_at(
                                style.get_untracked(),
                                false,
                                (ev.position.x.0 as f64, ev.position.y.0 as f64),
                                (BOX_SIZE as f64, BOX_SIZE as f64),
                                color.get_untracked(),
                            );
                            set_live_color(next);
                        })
                        .child(
                            canvas(move || {
                                let src = box_src.get();
                                let c = color.get();
                                let s = style.get();
                                let (bx, by) =
                                    model::box_point(s, (BOX_SIZE as f64, BOX_SIZE as f64), c);
                                Painter::new()
                                    .draw_image_src(
                                        &src,
                                        bounds(
                                            point(px(0.0), px(0.0)),
                                            size(px(BOX_SIZE as f32), px(BOX_SIZE as f32)),
                                        ),
                                    )
                                    .stroke_color(Hsla::white())
                                    .line_width(2.0)
                                    .stroke_rect(bounds(
                                        point(
                                            px((bx as f32 - 5.0).max(0.0)),
                                            px((by as f32 - 5.0).max(0.0)),
                                        ),
                                        size(px(10.0), px(10.0)),
                                    ))
                            })
                            .size(px(BOX_SIZE as f32)),
                        ),
                )
                .child(
                    view()
                        .w(px(SLIDER_W as f32))
                        .h(px(BOX_SIZE as f32))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(move || t.control_border())
                        .on_press_down(move |ev: &PressEvent| {
                            let next = model::color_at(
                                style.get_untracked(),
                                true,
                                (0.0, ev.position.y.0 as f64),
                                (SLIDER_W as f64, BOX_SIZE as f64),
                                color.get_untracked(),
                            );
                            set_live_color(next);
                        })
                        .child(
                            canvas(move || {
                                let src = slider_src.get();
                                let c = color.get();
                                let s = style.get();
                                let sy = model::slider_y(s, BOX_SIZE as f64, c) as f32;
                                Painter::new()
                                    .draw_image_src(
                                        &src,
                                        bounds(
                                            point(px(0.0), px(0.0)),
                                            size(px(SLIDER_W as f32), px(BOX_SIZE as f32)),
                                        ),
                                    )
                                    .stroke_color(Hsla::white())
                                    .line_width(2.0)
                                    .stroke_rect(bounds(
                                        point(px(0.0), px((sy - 2.0).max(0.0))),
                                        size(px(SLIDER_W as f32), px(4.0)),
                                    ))
                            })
                            .w(px(SLIDER_W as f32))
                            .h(px(BOX_SIZE as f32)),
                        ),
                );

            let swatches = view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(
                    view()
                        .gap_1()
                        .child(caption(t, tr(h::ColorPickerWindow_Current)))
                        .child(
                            view()
                                .w(px(90.0))
                                .h(px(36.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(move || t.control_border())
                                .bg(move || rgba_array_hsla(color.get())),
                        ),
                )
                .child(
                    view()
                        .gap_1()
                        .child(caption(t, tr(h::ColorPickerWindow_Previous)))
                        .child(
                            button()
                                .accessibility_label(tr(h::ColorPickerWindow_Previous))
                                .on_press(move || {
                                    if has_previous.get_untracked() {
                                        let cur = color.get_untracked();
                                        let prev = previous.get_untracked();
                                        previous.set(cur);
                                        set_live_color(prev);
                                    }
                                })
                                .w(px(90.0))
                                .h(px(36.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(move || t.control_border())
                                .bg(move || rgba_array_hsla(previous.get())),
                        ),
                );

            let copy_items: [(&'static str, usize); 6] = [
                (tr(h::ColorPickerWindow_Copy_all_details), 0),
                (tr(h::ColorPickerWindow_Copy_RGB), 1),
                (tr(h::ColorPickerWindow_Copy_hexadecimal), 2),
                (tr(h::ColorPickerWindow_Copy_HSB), 3),
                (tr(h::ColorPickerWindow_Copy_CMYK), 4),
                (tr(h::ColorPickerWindow_Copy_decimal), 5),
            ];

            let copy_panel = view()
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(tool_btn(
                            t,
                            Some(i::COPY),
                            tr(h::ColorPickerWindow_Copy),
                            ActionVariant::Primary,
                            || true,
                            move || copy_menu_open.update(|v| *v = !*v),
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::SCREEN_COLOR_PICKER),
                            tr(h::ColorPickerWindow_Pick_from_screen),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                if let Ok(shot) = sharex_capture::capture_all() {
                                    let cx = shot.image.width() / 2;
                                    let cy = shot.image.height() / 2;
                                    let px_c = shot.image.get_pixel(cx, cy).0;
                                    pick_color([px_c[0], px_c[1], px_c[2], 255]);
                                    recent_colors.update(|list| {
                                        model::add_recent_color(
                                            list,
                                            [px_c[0], px_c[1], px_c[2], 255],
                                        )
                                    });
                                    status.set(field_value(
                                        ColorField::Hex,
                                        [px_c[0], px_c[1], px_c[2], 255],
                                    ));
                                } else {
                                    status.set(
                                        "Screen capture unavailable in this session.".to_owned(),
                                    );
                                }
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::CLIPBOARD),
                            tr(h::ColorPickerWindow_Pick_from_clipboard),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                if let Some(c) =
                                    read_clipboard_text().and_then(|txt| cc::parse_color(&txt))
                                {
                                    pick_color(c);
                                    status.set(field_value(ColorField::Hex, c));
                                } else {
                                    status.set("No color text on clipboard.".to_owned());
                                }
                            },
                        )),
                )
                .child(when(
                    move || copy_menu_open.get(),
                    move || {
                        let mut row = view().flex_row().flex_wrap().gap_1();
                        for (lbl, idx) in copy_items {
                            row = row.child(tool_btn(
                                t,
                                None,
                                lbl,
                                ActionVariant::Secondary,
                                || true,
                                move || {
                                    let txt = copy_format_text(idx, color.get_untracked());
                                    let _ = copy_text_to_clipboard(txt.clone());
                                    status.set(txt);
                                    copy_menu_open.set(false);
                                },
                            ));
                        }
                        row
                    },
                ));

            let palette_card = card(t)
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(choice_chip(
                            t,
                            tr(h::ColorPickerWindow_Standard_colors),
                            move || !recent_selected.get(),
                            move || recent_selected.set(false),
                        ))
                        .child(choice_chip(
                            t,
                            tr(h::ColorPickerWindow_Recent_colors),
                            move || recent_selected.get(),
                            move || recent_selected.set(true),
                        )),
                )
                .child(when(
                    move || !recent_selected.get(),
                    move || {
                        let mut grid = view().flex_row().flex_wrap().gap_1();
                        for rgb in cc::STANDARD_COLORS {
                            let rgba = [rgb[0], rgb[1], rgb[2], 255];
                            grid = grid.child(
                                button()
                                    .accessibility_label(field_value(ColorField::Hex, rgba))
                                    .on_press(move || pick_color(rgba))
                                    .size(px(22.0))
                                    .rounded(px(3.0))
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .bg(move || rgba_array_hsla(rgba)),
                            );
                        }
                        grid
                    },
                ))
                .child(when(
                    move || recent_selected.get(),
                    move || {
                        let list = recent_colors.get();
                        let mut grid = view().flex_row().flex_wrap().gap_1();
                        if list.is_empty() {
                            grid = grid.child(caption(t, "—"));
                        } else {
                            for rgba in list {
                                grid = grid.child(
                                    button()
                                        .accessibility_label(field_value(ColorField::Hex, rgba))
                                        .on_press(move || pick_color(rgba))
                                        .size(px(22.0))
                                        .rounded(px(3.0))
                                        .border_1()
                                        .border_color(move || t.control_border())
                                        .bg(move || rgba_array_hsla(rgba)),
                                );
                            }
                        }
                        grid
                    },
                ));

            scroll()
                .flex_1()
                .bg(move || t.bg_main())
                .child(
                    view()
                        .flex_1()
                        .p_4()
                        .gap_3()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    view()
                                        .text_color(move || t.accent())
                                        .child(icon(i::PALETTE, 16.0)),
                                )
                                .child(panel_heading(t, tr(h::ColorPickerWindow_Title))),
                        )
                        .child(mode_bar)
                        .child(
                            view()
                                .flex_row()
                                .gap_4()
                                .child(
                                    card(t)
                                        .gap_3()
                                        .child(color_box)
                                        .child(swatches)
                                        .child(copy_panel),
                                )
                                .child(
                                    card(t)
                                        .flex_1()
                                        .gap_1()
                                        .child(field_row(ColorField::Name))
                                        .child(field_row(ColorField::Hex))
                                        .child(field_row(ColorField::Decimal))
                                        .child(field_row(ColorField::Red))
                                        .child(field_row(ColorField::Green))
                                        .child(field_row(ColorField::Blue))
                                        .child(field_row(ColorField::Alpha))
                                        .child(field_row(ColorField::Cyan))
                                        .child(field_row(ColorField::Magenta))
                                        .child(field_row(ColorField::Yellow))
                                        .child(field_row(ColorField::Key))
                                        .child(field_row(ColorField::Hue))
                                        .child(field_row(ColorField::Saturation))
                                        .child(field_row(ColorField::Brightness)),
                                ),
                        )
                        .child(palette_card)
                        .child(caption(t, move || status.get())),
                )
                .into_element()
        },
    )
}
