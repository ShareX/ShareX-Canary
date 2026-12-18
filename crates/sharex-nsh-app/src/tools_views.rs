//! Wave 5 ShareX Tools Suite on NSH: QR Code, Hash Checker, Color Picker, Clipboard Viewer.

use nsh_base::input;
use nsh_core::{
    element::ImageSrc,
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, section_heading};
use sharex_theme::Rgba8;
use sharex_tools::{
    hash_checker::{self, HashType},
    qr_code,
};

/// Active tool inside the ShareX Tools workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveTool {
    QrCode,
    HashChecker,
    ColorPicker,
    ClipboardViewer,
}

const PRESET_COLORS: &[(&str, Rgba8)] = &[
    ("ShareX Accent", Rgba8::rgb(0x09AAFF)),
    ("Crimson", Rgba8::rgb(0xE81123)),
    ("Emerald", Rgba8::rgb(0x16C60C)),
    ("Amber", Rgba8::rgb(0xFFB900)),
    ("Violet", Rgba8::rgb(0x881798)),
    ("Slate", Rgba8::rgb(0x2B2F36)),
];

pub(crate) fn tools_workspace(theme: ShareXTheme, active: Signal<ActiveTool>) -> impl IntoElement {
    view()
        .flex_1()
        .gap_4()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(action_button(theme, "QR Code", ActionVariant::Secondary, move || {
                    active.set(ActiveTool::QrCode);
                }))
                .child(action_button(theme, "Hash Checker", ActionVariant::Secondary, move || {
                    active.set(ActiveTool::HashChecker);
                }))
                .child(action_button(theme, "Color Picker", ActionVariant::Secondary, move || {
                    active.set(ActiveTool::ColorPicker);
                }))
                .child(action_button(theme, "Clipboard Viewer", ActionVariant::Secondary, move || {
                    active.set(ActiveTool::ClipboardViewer);
                })),
        )
        .child(when(
            move || active.get() == ActiveTool::QrCode,
            move || qr_code_tool(theme),
        ))
        .child(when(
            move || active.get() == ActiveTool::HashChecker,
            move || hash_checker_tool(theme),
        ))
        .child(when(
            move || active.get() == ActiveTool::ColorPicker,
            move || color_picker_tool(theme),
        ))
        .child(when(
            move || active.get() == ActiveTool::ClipboardViewer,
            move || clipboard_viewer_tool(theme),
        ))
}

fn qr_code_tool(t: ShareXTheme) -> impl IntoElement {
    let text_input = signal("https://getsharex.com".to_owned());
    let qr_img = computed(move || {
        let content = text_input.get();
        qr_code::generate(&content, 240).map(|img| {
            let w = img.width();
            let h = img.height();
            ImageSrc::rgba(w, h, img.into_raw())
        })
    });

    card(t)
        .child(section_heading(t, "QR Code Generator"))
        .child(
            input()
                .value(move || text_input.get())
                .on_change(move |v: &str| text_input.set(v.to_owned()))
                .placeholder("Enter text or URL to encode...")
                .h(px(34.0))
                .px_3()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        )
        .child(
            canvas(move || {
                let mut p = Painter::new();
                if let Some(ref src) = qr_img.get() {
                    p = p.draw_image_src(src, bounds(point(px(0.0), px(0.0)), size(px(240.0), px(240.0))));
                }
                p
            })
            .size(px(240.0)),
        )
}

fn hash_checker_tool(t: ShareXTheme) -> impl IntoElement {
    let source = signal("ShareX Canary".to_owned());
    let hashes = computed(move || {
        let s = source.get();
        format!(
            "CRC32:   {}\nMD5:     {}\nSHA-1:   {}\nSHA-256: {}\nSHA-512: {}",
            hash_checker::hash_text(&s, HashType::Crc32, false),
            hash_checker::hash_text(&s, HashType::Md5, false),
            hash_checker::hash_text(&s, HashType::Sha1, false),
            hash_checker::hash_text(&s, HashType::Sha256, false),
            hash_checker::hash_text(&s, HashType::Sha512, false),
        )
    });

    card(t)
        .child(section_heading(t, "Hash Checker"))
        .child(
            input()
                .value(move || source.get())
                .on_change(move |v: &str| source.set(v.to_owned()))
                .placeholder("Enter text to hash...")
                .h(px(34.0))
                .px_3()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        )
        .child(
            text(move || hashes.get())
                .text_size(px(12.0))
                .text_color(move || t.text()),
        )
}

fn color_picker_tool(t: ShareXTheme) -> impl IntoElement {
    let selected = signal(sharex_theme::DEFAULT_ACCENT);
    let mut swatches = view().flex_row().flex_wrap().gap_2();
    for &(name, c) in PRESET_COLORS {
        swatches = swatches.child(action_button(t, name, ActionVariant::Secondary, move || {
            selected.set(c);
        }));
    }

    card(t)
        .child(section_heading(t, "Color Picker"))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_4()
                .child(
                    view()
                        .size(px(56.0))
                        .rounded(px(6.0))
                        .bg(move || selected.get().to_hsla())
                        .border_1()
                        .border_color(move || t.control_border()),
                )
                .child(
                    text(move || {
                        let c = selected.get();
                        format!("HEX: #{:02X}{:02X}{:02X} · RGB({}, {}, {})", c.r, c.g, c.b, c.r, c.g, c.b)
                    })
                    .text_size(px(14.0))
                    .text_color(move || t.text()),
                ),
        )
        .child(swatches)
}

fn clipboard_viewer_tool(t: ShareXTheme) -> impl IntoElement {
    let content = signal("Click Refresh to inspect the system clipboard.".to_owned());
    card(t)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_heading(t, "Clipboard Viewer"))
                .child(action_button(t, "Refresh", ActionVariant::Primary, move || {
                    let msg = match arboard::Clipboard::new() {
                        Ok(mut cb) => match cb.get_text() {
                            Ok(txt) => format!("Text ({} chars):\n{txt}", txt.len()),
                            Err(_) => match cb.get_image() {
                                Ok(img) => format!("Image: {}×{} RGBA", img.width, img.height),
                                Err(_) => "Clipboard is empty or holds an unsupported format.".to_owned(),
                            },
                        },
                        Err(e) => format!("Clipboard unavailable: {e}"),
                    };
                    content.set(msg);
                })),
        )
        .child(
            text(move || content.get())
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
}
