//! Desktop shell layout, pages, About dialog and restart FX preview overlay.

use nsh_base::theme;
use nsh_core::{
    color::hsla,
    desktop::WindowKind,
    element::{Position, desktop::window as app_window},
    geometry::{px, size},
    prelude::*,
};
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{
    ActionVariant, action_button, card, nav_item, section_heading, setting_switch_row,
    status_badge,
};

use crate::store::{AppStore, Section};

/// Desktop shell: left navigation sidebar + main content pane + status bar.
pub(crate) fn shell(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .flex_col()
        .child(
            view()
                .flex_1()
                .flex_row()
                .child(sidebar(store))
                .child(content_pane(store)),
        )
        .child(status_bar(store))
        .child(when(
            move || store.restart_fx_active.get(),
            move || restart_fx_overlay(store),
        ))
}

fn sidebar(store: AppStore) -> impl IntoElement {
    view()
        .w(px(220.0))
        .p_3()
        .gap_2()
        .bg(move || theme().card)
        .border_r_1()
        .border_color(move || theme().border)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .px_2()
                .py_2()
                .child(
                    text("ShareX")
                        .text_size(px(18.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme().foreground),
                )
                .child(status_badge("Canary · NSH")),
        )
        .child(nav_item(
            tr(m::MainMenuBuilder_Capture),
            "app/camera",
            move || store.section.get() == Section::Capture,
            move || store.section.set(Section::Capture),
        ))
        .child(nav_item(
            tr(m::MainMenuBuilder_History),
            "app/history",
            move || store.section.get() == Section::History,
            move || store.section.set(Section::History),
        ))
        .child(nav_item(
            tr(m::MainMenuBuilder_Tools),
            "app/tools",
            move || store.section.get() == Section::Tools,
            move || store.section.set(Section::Tools),
        ))
        .child(nav_item(
            tr(m::MainMenuBuilder_ApplicationSettings),
            "app/settings",
            move || store.section.get() == Section::Settings,
            move || store.section.set(Section::Settings),
        ))
        .child(view().flex_1())
        .child(action_button(
            tr(m::AboutWindow_Title),
            ActionVariant::Secondary,
            move || store.about_open.set(true),
        ))
}

fn content_pane(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .p_6()
        .gap_4()
        .child(when(
            move || store.section.get() == Section::Capture,
            move || capture_page(store),
        ))
        .child(when(
            move || store.section.get() == Section::History,
            move || history_page(store),
        ))
        .child(when(
            move || store.section.get() == Section::Tools,
            move || tools_page(store),
        ))
        .child(when(
            move || store.section.get() == Section::Settings,
            move || settings_page(store),
        ))
}

fn capture_page(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .gap_4()
        .child(section_heading(tr(m::MainMenuBuilder_Capture)))
        .child(
            card()
                .child(
                    text("Native Shell capture pipeline wired to ShareX domain crates.")
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_3()
                        .child(action_button(
                            "Capture Fullscreen",
                            ActionVariant::Primary,
                            move || store.trigger_fullscreen_capture(),
                        ))
                        .child(action_button(
                            "Capture Region",
                            ActionVariant::Secondary,
                            move || store.open_region_capture(),
                        )),
                ),
        )
        .child(
            card()
                .flex_1()
                .child(section_heading("Recent Captures"))
                .child(history_list(store)),
        )
}

fn history_page(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .gap_4()
        .child(section_heading(tr(m::MainMenuBuilder_History)))
        .child(card().flex_1().child(history_list(store)))
}

fn history_list(store: AppStore) -> impl IntoElement {
    list(
        move || store.entry_count(),
        move |at: Position| {
            let item = computed(move || store.entry_at(at.index()));
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .py_2()
                .px_3()
                .border_b_1()
                .border_color(move || theme().border)
                .child(
                    text(move || {
                        item.get()
                            .map(|e| e.label)
                            .unwrap_or_default()
                    })
                    .text_color(move || theme().foreground),
                )
                .child(
                    text(move || {
                        item.get()
                            .map(|e| e.dimensions)
                            .unwrap_or_default()
                    })
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground),
                )
        },
    )
    .keys(move || store.entry_ids())
    .estimated_item_size(px(40.0))
    .flex_1()
}

fn tools_page(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .gap_4()
        .child(section_heading(tr(m::MainMenuBuilder_Tools)))
        .child(
            card()
                .child(
                    text("Tools powered by sharex-tools, sharex-ocr, sharex-imaging, and sharex-photo-editor.")
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_3()
                        .child(action_button(
                            tr(m::AboutWindow_PreviewUpdateEffect),
                            ActionVariant::Secondary,
                            move || store.trigger_restart_fx_preview(),
                        )),
                ),
        )
}

fn settings_page(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .gap_4()
        .child(section_heading(tr(m::MainMenuBuilder_ApplicationSettings)))
        .child(
            card()
                .child(setting_switch_row(
                    "Copy image to clipboard",
                    "Place new captures onto the system clipboard automatically.",
                    move || store.copy_to_clipboard.get(),
                    move |v| store.copy_to_clipboard.set(v),
                ))
                .child(setting_switch_row(
                    "Save image to file",
                    "Write captures to the ShareX screenshots folder.",
                    move || store.save_to_file.get(),
                    move |v| store.save_to_file.set(v),
                ))
                .child(setting_switch_row(
                    "Upload image to host",
                    "Automatically upload captures using configured destinations.",
                    move || store.auto_upload.get(),
                    move |v| store.auto_upload.set(v),
                )),
        )
}

fn status_bar(store: AppStore) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .px_4()
        .py_2()
        .bg(move || theme().card)
        .border_t_1()
        .border_color(move || theme().border)
        .child(
            text(move || store.status_line.get())
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
        .child(
            text(format!("v{} · NSH", env!("CARGO_PKG_VERSION")))
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
}

/// Secondary About dialog window (`WindowKind::Dialog`).
pub(crate) fn about_dialog(store: AppStore) -> impl IntoElement {
    app_window()
        .id("about")
        .kind(WindowKind::Dialog)
        .parent("main")
        .default_size(size(px(440.0), px(300.0)))
        .title(tr(m::AboutWindow_Title))
        .open(move || store.about_open.get())
        .on_open_change(move |change| {
            if !change.open {
                store.about_open.set(false);
            }
        })
        .content(move || {
            view()
                .flex_1()
                .p_6()
                .gap_4()
                .items_center()
                .justify_center()
                .bg(move || theme().background)
                .child(
                    text("ShareX Canary")
                        .text_size(px(24.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme().foreground),
                )
                .child(
                    text(format!("v{} · Native Shell (ShareX/nsh)", env!("CARGO_PKG_VERSION")))
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_3()
                        .child(action_button(
                            tr(m::AboutWindow_PreviewUpdateEffect),
                            ActionVariant::Primary,
                            move || store.trigger_restart_fx_preview(),
                        ))
                        .child(action_button(
                            "Close",
                            ActionVariant::Secondary,
                            move || store.about_open.set(false),
                        )),
                )
        })
}

fn restart_fx_overlay(store: AppStore) -> impl IntoElement {
    view()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .bg(hsla(0.0, 0.0, 0.05, 0.78))
        .child(
            card()
                .items_center()
                .child(
                    text(tr(m::UpdateMessageWindow_RestartToUpdate))
                        .text_size(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme().foreground),
                )
                .child(
                    text("Optical Aperture & Prism Shutter Preview (NSH)")
                        .text_size(px(12.0))
                        .text_color(move || theme().muted_foreground),
                )
                .child(action_button(
                    "Dismiss Preview",
                    ActionVariant::Primary,
                    move || store.restart_fx_active.set(false),
                )),
        )
}
