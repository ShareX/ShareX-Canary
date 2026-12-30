//! What is around the tracks: the menus, the buttons under the tracks, the status bar and the questions.

use nsh_core::element::View;
use nsh_core::element::desktop::MenuItem;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_audio_editor::edit::{Edge, Selection};
use sharex_audio_editor::model::{COLORS, Id};
use sharex_audio_editor::time::{Time, format_time};
use sharex_icons::{app as i, audio_editor as ai, video_editor as vi};
use sharex_l10n::{
    Key, audio_editor as a, image_editor as im, main as mn, photo_editor as ph, tr,
    video_editor as v,
};
use sharex_nsh_media_ui::Place;
use sharex_nsh_media_ui::controls::{Tool, icon, label, text_button};
use sharex_nsh_media_ui::dialog::{self, Naming};
use sharex_nsh_media_ui::timeline::{ZOOMS, zoom_tools};
use sharex_nsh_media_ui::window::{entry, title_bar};
use sharex_nsh_ui::{Rgba8Ext, styled_tooltip};
use sharex_theme::photo_editor::{colors as c, metrics as m};

use crate::editor::{After, AudioEditor, Handle};
use crate::effects_panel::effect_entries;
use crate::heads::track_entries;
use crate::layout::{self, Hit};
use crate::timeline::track_color;

fn menu_names() -> [&'static str; 5] {
    [
        tr(ph::EditorCommands_MenuFile),
        tr(ph::EditorCommands_MenuEdit),
        tr(v::MenuClip),
        tr(a::MenuTrack),
        tr(ph::EditorCommands_MenuView),
    ]
}

/// A menu's name without the mark of its access key.
fn plain(name: &str) -> String {
    name.replacen('_', "", 1)
}

/// The letter after the mark.
fn access_key(name: &str) -> Option<String> {
    let at = name.find('_')?;
    name[at + 1..]
        .chars()
        .next()
        .map(|c| c.to_lowercase().collect())
}

/// Each menu that Alt and a letter open.
pub(crate) fn access_keys() -> Vec<(usize, String)> {
    menu_names()
        .iter()
        .enumerate()
        .filter_map(|(n, name)| Some((n, access_key(name)?)))
        .collect()
}

pub(crate) fn open_menu(h: Handle, menu: usize) {
    h.popup_menu_bar(menu, menu_items(h, menu));
}

fn item(h: Handle, name: Key, keys: &str, enabled: bool, act: fn(&mut AudioEditor)) -> MenuItem {
    entry(tr(name), keys, enabled).on_select(move || h.run(act))
}

fn any(e: &mut AudioEditor) -> bool {
    !e.project().is_empty()
}

fn selected(e: &mut AudioEditor) -> bool {
    e.selection != Selection::None
}

fn has_range(e: &mut AudioEditor) -> bool {
    e.selection.range().is_some()
}

/// Whether there is something for an effect to go on.
fn takes_effect(e: &mut AudioEditor) -> bool {
    e.selection != Selection::None || e.track.is_some()
}

fn menu_items(h: Handle, menu: usize) -> Vec<MenuItem> {
    let line = MenuItem::separator;
    let (any, picked, range) = h.edit(|e| (any(e), selected(e), has_range(e)));
    match menu {
        0 => vec![
            item(h, v::NewProject, "mod+n", true, AudioEditor::new_project),
            item(
                h,
                v::OpenProject,
                "mod+o",
                true,
                AudioEditor::browse_project,
            ),
            line(),
            item(h, ph::EditorCommands_Save, "mod+s", true, |e| {
                e.save(false, After::Nothing)
            }),
            item(
                h,
                im::AnnotationToolbar_SaveasEllipsis,
                "mod+shift+s",
                true,
                |e| e.save(true, After::Nothing),
            ),
            line(),
            item(
                h,
                a::AddAudio,
                "mod+i",
                h.edit(|e| !e.is_importing()),
                AudioEditor::browse_audio,
            ),
            item(h, a::ExportAudio, "mod+e", any, AudioEditor::open_export),
            item(
                h,
                a::RingtoneFind,
                "",
                h.edit(|e| e.can_find_ringtone()),
                AudioEditor::find_ringtone,
            ),
            line(),
            item(h, ph::EditorCommands_Close, "", true, AudioEditor::close),
        ],
        1 => {
            let (undo, redo, paste) =
                h.edit(|e| (e.history.can_undo(), e.history.can_redo(), e.can_paste()));
            vec![
                item(h, ph::EditorCommands_Undo, "mod+z", undo, AudioEditor::undo),
                item(h, ph::EditorCommands_Redo, "mod+y", redo, AudioEditor::redo),
                line(),
                item(h, ph::EditorCommands_Cut, "mod+x", picked, AudioEditor::cut),
                item(
                    h,
                    ph::EditorCommands_Copy,
                    "mod+c",
                    picked,
                    AudioEditor::copy,
                ),
                item(
                    h,
                    ph::EditorCommands_Paste,
                    "mod+v",
                    paste,
                    AudioEditor::paste,
                ),
                item(
                    h,
                    im::EditorView_Duplicate,
                    "mod+d",
                    picked,
                    AudioEditor::duplicate,
                ),
                item(h, ph::EditorCommands_Delete, "delete", picked, |e| {
                    e.delete_usual(false)
                }),
                item(
                    h,
                    v::DeleteAndCloseGap,
                    "shift+delete",
                    picked && !range,
                    |e| e.delete(true),
                ),
                line(),
                item(h, a::KeepSelection, "mod+t", range, AudioEditor::keep),
                item(h, a::Silence, "mod+l", picked, AudioEditor::silence),
                item(h, a::InsertSilence, "", any, AudioEditor::insert_silence),
                line(),
                item(h, v::SelectAllClips, "mod+a", any, AudioEditor::select_all),
            ]
        }
        2 => clip_entries(h),
        3 => {
            let track = h.edit(|e| e.track.unwrap_or_default());
            let mut all = vec![
                item(h, a::AddTrack, "", true, AudioEditor::add_track),
                line(),
            ];
            all.extend(track_entries(h, track));
            all
        }
        _ => vec![
            item(h, ph::EditorCommands_ZoomIn, "mod+=", any, |e| {
                e.zoom_timeline(1.25)
            }),
            item(h, ph::EditorCommands_ZoomOut, "mod+-", any, |e| {
                e.zoom_timeline(0.8)
            }),
            item(
                h,
                im::ZoomPickerDropdown_ZoomtoFit,
                "mod+0",
                any,
                AudioEditor::fit_timeline,
            ),
            item(
                h,
                a::ZoomToSelection,
                "z",
                picked,
                AudioEditor::zoom_to_selection,
            ),
            line(),
            item(h, a::TallerTracks, "alt+up", any, |e| e.scale_tracks(1.25)),
            item(h, a::ShorterTracks, "alt+down", any, |e| {
                e.scale_tracks(0.8)
            }),
            line(),
            item(h, a::AddMarker, "m", any, AudioEditor::add_marker),
            item(
                h,
                ph::EditorCommands_Snap,
                "n",
                true,
                AudioEditor::toggle_snapping,
            )
            .checked(h.edit(|e| e.timeline.snapping)),
        ],
    }
}

/// What to do with the selected clips, or with those at the playhead.
fn clip_entries(h: Handle) -> Vec<MenuItem> {
    let (split, join, trim, picked, effect, any) = h.edit(|e| {
        (
            e.can_split(),
            e.can_join(),
            e.can_trim(),
            selected(e),
            takes_effect(e),
            any(e),
        )
    });
    vec![
        item(h, v::Split, "s", split, AudioEditor::split),
        item(h, a::Join, "mod+j", join, AudioEditor::join),
        item(h, v::TrimStart, "q", trim, |e| {
            e.trim_to_playhead(Edge::Start)
        }),
        item(h, v::TrimEnd, "w", trim, |e| e.trim_to_playhead(Edge::End)),
        MenuItem::separator(),
        item(h, v::FadeIn, "", picked, |e| e.fade(Edge::Start)),
        item(h, v::FadeOut, "", picked, |e| e.fade(Edge::End)),
        item(
            h,
            ph::AdjustmentEditor_Reverse,
            "",
            picked,
            AudioEditor::reverse,
        ),
        MenuItem::separator(),
        if effect {
            MenuItem::submenu(tr(a::AddEffect), effect_entries(h, None))
        } else {
            MenuItem::new(tr(a::AddEffect)).disabled(true)
        },
        item(h, a::RemoveSilences, "", any, AudioEditor::remove_silences),
    ]
}

/// The menu at a place of the tracks, or of the ruler above them.
pub(crate) fn timeline_menu(h: Handle, at: Place) {
    if at.1 < 0.0 {
        let marker = h.edit(|e| e.marker_at(at.0));
        let mut all = vec![item(
            h,
            a::AddMarker,
            "m",
            h.edit(any),
            AudioEditor::add_marker,
        )];
        if let Some(id) = marker {
            all.push(entry(tr(a::RemoveMarker), "", true).on_select(move || {
                h.run(|e| {
                    e.edit(|p| p.remove_marker(id));
                });
            }));
        }
        return h.popup(all);
    }
    let mut in_range = false;
    h.run(|e| {
        let hit = e.hit(at.0, at.1);
        let time = e.timeline.view.time(at.0);
        let row = match hit {
            Hit::Track(n) | Hit::Clip { track: n, .. } => e.project().tracks.get(n).map(|t| t.id),
            Hit::Below => None,
        };
        if row.is_some() && row != e.track {
            e.track = row;
            e.rebuild = true;
        }
        in_range = matches!(&e.selection, Selection::Range { from, to, tracks } if (*from..*to).contains(&time) && row.is_some_and(|r| tracks.contains(&r)));
        if in_range {
            return;
        }
        match hit {
            Hit::Clip { clip, .. } if matches!(&e.selection, Selection::Clips(all) if all.contains(&clip)) => {}
            Hit::Clip { clip, .. } => e.select(Selection::Clips(vec![clip])),
            _ => e.select(Selection::None),
        }
    });
    let (picked, paste) = h.edit(|e| (selected(e), e.can_paste()));
    let mut all = vec![
        item(h, ph::EditorCommands_Cut, "mod+x", picked, AudioEditor::cut),
        item(
            h,
            ph::EditorCommands_Copy,
            "mod+c",
            picked,
            AudioEditor::copy,
        ),
        item(
            h,
            ph::EditorCommands_Paste,
            "mod+v",
            paste,
            AudioEditor::paste,
        ),
        item(h, ph::EditorCommands_Delete, "delete", picked, |e| {
            e.delete_usual(false)
        }),
        if in_range {
            item(h, a::KeepSelection, "mod+t", true, AudioEditor::keep)
        } else {
            item(h, v::DeleteAndCloseGap, "shift+delete", picked, |e| {
                e.delete(true)
            })
        },
        item(h, a::Silence, "mod+l", picked, AudioEditor::silence),
        MenuItem::separator(),
    ];
    all.extend(clip_entries(h));
    h.popup(all);
}

/// The menus on the left, the project's name in the middle and the export on the right.
pub(crate) fn top_bar(h: Handle) -> View {
    let mut menus = view().flex_row();
    for (n, name) in menu_names().into_iter().enumerate() {
        menus = menus.child(
            nsh_base::button()
                .accessibility_label(plain(name))
                .element_ref(&h.menus[n])
                .on_press(move || open_menu(h, n))
                .h(px(m::MENU_HEADER_HEIGHT))
                .px(px(m::MENU_HEADER_PADDING_X))
                .justify_center()
                .rounded(px(m::MENU_HEADER_RADIUS))
                .hover(|s| s.bg(c::HOVER.to_hsla()))
                .child(label(plain(name), c::TEXT)),
        );
    }
    let export = text_button(
        h,
        tr(ph::EditorCommands_Export),
        true,
        any,
        AudioEditor::open_export,
    );
    title_bar(h, menus, |e| e.marked_name(), export)
}

/// From this width on the buttons have their names under them.
const NAMED: f32 = 1120.0;

fn separator() -> View {
    view()
        .w(px(1.0))
        .h(px(24.0))
        .mx(px(5.0))
        .bg(c::DIVIDER.to_hsla())
}

/// A button with its name under it where there is room.
#[derive(Clone, Copy)]
struct Action {
    icon: &'static str,
    name: Key,
    /// What it does, when the name is short for it.
    tip: Key,
    keys: &'static str,
}

impl Action {
    fn build(
        self,
        h: Handle,
        width: Signal<f32>,
        enabled: fn(&mut AudioEditor) -> bool,
        press: impl Fn(Handle) + 'static,
    ) -> View {
        let on = h.memo(enabled);
        let color = move || if on.get() { c::TEXT } else { c::TEXT_DISABLED };
        let tip = if self.keys.is_empty() {
            tr(self.tip).to_owned()
        } else {
            format!("{} ({})", tr(self.tip), shown_keys(self.keys))
        };
        let Self {
            icon: sign, name, ..
        } = self;
        let named = h.memo(move |_| width.get() >= NAMED);
        view().child(
            nsh_base::button()
                .accessibility_label(tr(self.tip))
                .tooltip(styled_tooltip(h.t, tip))
                .disabled(move || !on.get())
                .on_press(move || press(h))
                .h(px(42.0))
                .min_w(px(34.0))
                .px(px(7.0))
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.0))
                .rounded(px(4.0))
                .hover(|s| s.bg(c::HOVER.to_hsla()))
                .child(h.region(move |_| view().child(icon(sign, 18.0, color()))))
                .child(h.region(move |_| {
                    let under = view();
                    if named.get() {
                        under.child(
                            label(tr(name), c::TEXT)
                                .text_size(px(10.5))
                                .text_color(move || color().to_hsla()),
                        )
                    } else {
                        under
                    }
                })),
        )
    }
}

/// Keys as they are written for people.
fn shown_keys(keys: &str) -> String {
    keys.split('+')
        .map(|key| match key {
            "mod" if cfg!(target_os = "macos") => "⌘".to_owned(),
            "mod" => "Ctrl".to_owned(),
            key => key[..1].to_uppercase() + &key[1..],
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// What is done most, under the tracks. `width` is how wide the window is.
pub(crate) fn action_bar(h: Handle, width: Signal<f32>) -> View {
    let act = |icon,
               name,
               tip,
               keys,
               enabled: fn(&mut AudioEditor) -> bool,
               act: fn(&mut AudioEditor)| {
        Action {
            icon,
            name,
            tip,
            keys,
        }
        .build(h, width, enabled, move |h| h.run(act))
    };
    let plain = |icon, name, keys, enabled, run| act(icon, name, name, keys, enabled, run);
    let left = view()
        .flex_row()
        .items_center()
        .child(plain(
            i::UNDO,
            ph::EditorCommands_Undo,
            "mod+z",
            |e| e.history.can_undo(),
            AudioEditor::undo,
        ))
        .child(plain(
            i::REDO,
            ph::EditorCommands_Redo,
            "mod+y",
            |e| e.history.can_redo(),
            AudioEditor::redo,
        ))
        .child(separator())
        .child(plain(
            i::SCISSORS,
            ph::EditorCommands_Cut,
            "mod+x",
            selected,
            AudioEditor::cut,
        ))
        .child(plain(
            i::COPY,
            ph::EditorCommands_Copy,
            "mod+c",
            selected,
            AudioEditor::copy,
        ))
        .child(plain(
            i::CLIPBOARD_PASTE,
            ph::EditorCommands_Paste,
            "mod+v",
            |e| e.can_paste(),
            AudioEditor::paste,
        ))
        .child(plain(
            i::TRASH,
            ph::EditorCommands_Delete,
            "delete",
            selected,
            |e| e.delete_usual(false),
        ))
        .child(separator())
        .child(act(
            ai::KEEP,
            ph::EditorCommands_Trim,
            a::KeepSelection,
            "mod+t",
            has_range,
            AudioEditor::keep,
        ))
        .child(plain(
            ai::SILENCE,
            a::Silence,
            "mod+l",
            selected,
            AudioEditor::silence,
        ))
        .child(plain(
            ai::SPLIT,
            v::Split,
            "s",
            |e| e.can_split(),
            AudioEditor::split,
        ))
        .child(separator())
        .child(plain(ai::FADE_IN, v::FadeIn, "", selected, |e| {
            e.fade(Edge::Start)
        }))
        .child(plain(ai::FADE_OUT, v::FadeOut, "", selected, |e| {
            e.fade(Edge::End)
        }))
        .child(separator())
        .child(
            Action {
                icon: i::SLIDERS,
                name: mn::TaskSettingsWindow_Effects,
                tip: a::AddEffect,
                keys: "",
            }
            .build(h, width, takes_effect, |h| h.popup(effect_entries(h, None))),
        );
    let mut right = view()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(Tool::new(ai::MARKER, tr(a::AddMarker)).build(h, any, AudioEditor::add_marker))
        .child(Tool::new(vi::MAGNET, tr(ph::EditorCommands_Snap)).active(
            h,
            |_| true,
            |e| e.timeline.snapping,
            AudioEditor::toggle_snapping,
        ))
        .child(separator());
    for tool in zoom_tools(
        h,
        any,
        (ZOOMS.0, layout::NEAREST),
        |e| e.timeline.view.zoom,
        AudioEditor::zoom_timeline,
        AudioEditor::fit_timeline,
    ) {
        right = right.child(tool);
    }
    view()
        .test_id("actions")
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .h(px(50.0))
        .px(px(6.0))
        .bg(c::CHROME.to_hsla())
        .border_t_1()
        .border_color(c::GUTTER.to_hsla())
        .child(left)
        .child(right)
}

/// How long the project is, its rate, and what the mouse and the keys do.
pub(crate) fn status_bar(h: Handle) -> View {
    let small = |t: Text| t.text_size(px(m::SMALL_FONT_SIZE));
    let length = h.memo(|e| {
        format!(
            "{}: {}",
            tr(v::Duration),
            format_time(e.project().duration().max(Time::ZERO))
        )
    });
    let rate = h.memo(|e| tr(a::Hertz).replace("{0}", &e.project().rate.to_string()));
    let hint = h.memo(|e| {
        tr(if e.selection.range().is_some() {
            a::StatusHintRange
        } else {
            a::StatusHint
        })
    });
    view()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .mt(px(m::STATUS_MARGIN_TOP))
        .h(px(m::STATUS_HEIGHT))
        .px(px(8.0))
        .gap(px(20.0))
        .bg(c::CHROME.to_hsla())
        .child(small(label(
            move || SharedString::from(length.get()),
            c::TEXT,
        )))
        .child(small(label(
            move || SharedString::from(rate.get()),
            c::TEXT_DIM,
        )))
        .child(view().flex_1().min_w(px(0.0)).child(small(label(
            move || SharedString::from(hint.get()),
            c::TEXT_DIM,
        ))))
}

/// The colours a track can have.
pub(crate) fn color_squares(h: Handle, id: Id, now: u8) -> View {
    let mut all = view().flex_row().gap(px(4.0));
    for color in 0..COLORS {
        all = all.child(
            nsh_base::button()
                .accessibility_label(format!(
                    "{} {}",
                    tr(sharex_l10n::image_effects::ImageEffectProperty_Color),
                    color + 1
                ))
                .on_press(move || h.run(|e| e.change_track(id, |t| t.color = color)))
                .size(px(16.0))
                .rounded(px(3.0))
                .border_2()
                .border_color(if color == now {
                    c::WHITE.to_hsla()
                } else {
                    track_color(color).to_hsla()
                })
                .bg(track_color(color).to_hsla()),
        );
    }
    all
}

/// The question or message there is over the window.
pub(crate) fn question(h: Handle) -> View {
    let naming = Naming {
        title: tr(a::WindowTitle),
        message: "audio-editor-message",
        question: "audio-editor-question",
        sign: i::AUDIO,
    };
    dialog::question(
        h,
        naming,
        h.edit(|e| e.dialog.clone()),
        AudioEditor::answer_dialog,
        |e| e.answer_dialog(None),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_has_an_access_key_of_its_own() {
        let mut keys: Vec<_> = menu_names()
            .iter()
            .map(|name| access_key(name).expect("an access key"))
            .collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), menu_names().len());
        assert_eq!(
            (plain("_File"), access_key("Fil_ter")),
            ("File".to_owned(), Some("t".to_owned()))
        );
    }
}
