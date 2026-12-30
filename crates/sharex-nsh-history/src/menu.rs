//! Context menu, clipboard copy/open actions, and handoff services for ShareX History & Image History.

use nsh_core::element::{ImageSrc, desktop::MenuItem};
use sharex_core::files::{file_name, file_stem};
use sharex_history::HistoryItem;
use sharex_icons::{IconPack, app as i, svg_source};
use sharex_l10n::{history as s, tr};
use std::path::Path;

use crate::{HistoryServices, file_exists, is_audio, is_image, is_text, is_video};

/// Context-menu / keyboard commands emitted by History & Image History.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    OpenImagePreview,
    OpenUrl,
    OpenShortenedUrl,
    OpenThumbnailUrl,
    OpenDeletionUrl,
    OpenFile,
    OpenFolder,
    CopyUrl,
    CopyShortenedUrl,
    CopyThumbnailUrl,
    CopyDeletionUrl,
    CopyFile,
    CopyImage,
    CopyText,
    CopyHtmlLink,
    CopyHtmlImage,
    CopyHtmlLinkedImage,
    CopyForumLink,
    CopyForumImage,
    CopyForumLinkedImage,
    CopyMarkdownLink,
    CopyMarkdownImage,
    CopyMarkdownLinkedImage,
    CopyFilePath,
    CopyFileName,
    CopyFileNameWithExt,
    CopyFolder,
    ToggleFavorite,
    EditTag,
    EditItem,
    RenameFile,
    DeleteHistoryOnly,
    DeleteFilesAndHistory,
    Handoff(Handoff),
}

/// The context menu's last group, the entries that hand the item's file to another feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handoff {
    ShowImagePreview,
    UploadFile,
    EditImage,
    EditImageInPhotoEditor,
    EditVideo,
    EditAudio,
    TrimVideo,
    TrimAnimatedGif,
    PinToScreen,
    AnalyzeImage,
}

impl Handoff {
    pub const ALL: [Handoff; 10] = [
        Handoff::ShowImagePreview,
        Handoff::UploadFile,
        Handoff::EditImage,
        Handoff::EditImageInPhotoEditor,
        Handoff::EditVideo,
        Handoff::EditAudio,
        Handoff::TrimVideo,
        Handoff::TrimAnimatedGif,
        Handoff::PinToScreen,
        Handoff::AnalyzeImage,
    ];

    pub fn label(self) -> &'static str {
        tr(match self {
            Handoff::ShowImagePreview => s::HistoryWindows_Show_image_preview,
            Handoff::UploadFile => s::HistoryWindows_Upload_file,
            Handoff::EditImage => s::HistoryWindows_Edit_image,
            Handoff::EditImageInPhotoEditor => s::HistoryWindows_EditImageInPhotoEditor,
            Handoff::EditVideo => sharex_l10n::video_editor::EditVideo,
            Handoff::EditAudio => sharex_l10n::audio_editor::EditAudio,
            Handoff::TrimVideo => s::HistoryWindows_TrimVideo,
            Handoff::TrimAnimatedGif => s::HistoryWindows_TrimAnimatedGif,
            Handoff::PinToScreen => s::HistoryWindows_Pin_to_screen,
            Handoff::AnalyzeImage => s::HistoryWindows_Analyze_image,
        })
    }

    pub fn icon(self) -> &'static str {
        match self {
            Handoff::ShowImagePreview => i::EYE,
            Handoff::UploadFile => i::UPLOAD,
            Handoff::EditImage => i::IMAGE_EDITOR,
            Handoff::EditImageInPhotoEditor => i::LAYERS,
            Handoff::EditVideo => i::FILM,
            Handoff::EditAudio => i::AUDIO,
            Handoff::TrimVideo | Handoff::TrimAnimatedGif => i::SCISSORS,
            Handoff::PinToScreen => i::PIN,
            Handoff::AnalyzeImage => i::INSPECT_WINDOW,
        }
    }

    /// The gesture label shown in the menu (`InputGesture`).
    pub fn gesture(self) -> Option<&'static str> {
        match self {
            Handoff::UploadFile => Some("Ctrl+U"),
            Handoff::EditImage => Some("Ctrl+E"),
            Handoff::PinToScreen => Some("Ctrl+P"),
            _ => None,
        }
    }

    /// NSH `Shortcut::parse` string.
    pub fn nsh_shortcut(self) -> Option<&'static str> {
        match self {
            Handoff::UploadFile => Some("ctrl+u"),
            Handoff::EditImage => Some("ctrl+e"),
            Handoff::PinToScreen => Some("ctrl+p"),
            _ => None,
        }
    }

    pub fn for_ctrl_key(key: &str) -> Option<Handoff> {
        match key {
            "u" => Some(Handoff::UploadFile),
            "e" => Some(Handoff::EditImage),
            "p" => Some(Handoff::PinToScreen),
            _ => None,
        }
    }

    fn provided(self, svc: &HistoryServices) -> bool {
        match self {
            Handoff::ShowImagePreview => svc.show_images.is_some(),
            _ => self.action(svc).is_some(),
        }
    }

    pub fn action(self, svc: &HistoryServices) -> Option<crate::FileAction> {
        match self {
            Handoff::ShowImagePreview => None,
            Handoff::UploadFile => svc.upload_file.clone(),
            Handoff::EditImage => svc.edit_image.clone(),
            Handoff::EditImageInPhotoEditor => svc.edit_image_in_photo_editor.clone(),
            Handoff::EditVideo => svc.edit_video.clone(),
            Handoff::EditAudio => svc.edit_audio.clone(),
            Handoff::TrimVideo => svc.trim_video.clone(),
            Handoff::TrimAnimatedGif => svc.trim_animated_gif.clone(),
            Handoff::PinToScreen => svc.pin_to_screen.clone(),
            Handoff::AnalyzeImage => svc.analyze_image.clone(),
        }
    }

    pub fn accepts(self, path: &str) -> bool {
        file_exists(path)
            && match self {
                Handoff::UploadFile => true,
                Handoff::EditVideo | Handoff::TrimVideo => is_video(path),
                Handoff::EditAudio => is_audio(path),
                Handoff::TrimAnimatedGif => Path::new(path)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("gif")),
                _ => is_image(path),
            }
    }
}

pub fn handoffs(
    single_path: Option<&str>,
    image_history: bool,
    svc: &HistoryServices,
) -> Vec<Handoff> {
    let Some(path) = single_path else {
        return Vec::new();
    };
    Handoff::ALL
        .into_iter()
        .filter(|h| !(image_history && *h == Handoff::ShowImagePreview))
        .filter(|h| h.provided(svc) && h.accepts(path))
        .collect()
}

pub fn has_url(i: &HistoryItem) -> bool {
    !i.url.trim().is_empty()
}

pub fn has_image_url(i: &HistoryItem) -> bool {
    has_url(i) && is_image(&i.url)
}

pub fn has_linked_image(i: &HistoryItem) -> bool {
    has_image_url(i) && !i.thumbnail_url.trim().is_empty()
}

pub fn folder(path: &str) -> String {
    Path::new(path)
        .parent()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn copy_values(
    selected: &[&HistoryItem],
    value: impl Fn(&HistoryItem) -> Option<String>,
    filter: impl Fn(&HistoryItem) -> bool,
) {
    let values: Vec<String> = selected
        .iter()
        .copied()
        .filter(|i| filter(i))
        .filter_map(value)
        .filter(|v| !v.trim().is_empty())
        .collect();
    if !values.is_empty() {
        let newline = if cfg!(windows) { "\r\n" } else { "\n" };
        if let Err(e) = sharex_core::clipboard::copy_text(&values.join(newline)) {
            log::error!("{e:#}");
        }
    }
}

pub fn execute_clipboard_or_shell(cmd: &MenuCommand, selected: &[&HistoryItem]) {
    let primary = selected.first().copied();
    match cmd {
        MenuCommand::OpenUrl => {
            if let Some(i) = primary
                && !i.url.trim().is_empty()
            {
                sharex_core::shell::open_url(&i.url);
            }
        }
        MenuCommand::OpenShortenedUrl => {
            if let Some(i) = primary
                && !i.shortened_url.trim().is_empty()
            {
                sharex_core::shell::open_url(&i.shortened_url);
            }
        }
        MenuCommand::OpenThumbnailUrl => {
            if let Some(i) = primary
                && !i.thumbnail_url.trim().is_empty()
            {
                sharex_core::shell::open_url(&i.thumbnail_url);
            }
        }
        MenuCommand::OpenDeletionUrl => {
            if let Some(i) = primary
                && !i.deletion_url.trim().is_empty()
            {
                sharex_core::shell::open_url(&i.deletion_url);
            }
        }
        // OpenFile is run by the History view through `open_history_file`, which reports a missing file.
        MenuCommand::OpenFile => {}
        MenuCommand::OpenFolder => {
            if let Some(i) = primary
                && file_exists(&i.file_path)
            {
                sharex_core::shell::show_in_explorer(Path::new(&i.file_path));
            }
        }
        MenuCommand::CopyUrl => copy_values(selected, |i| Some(i.url.clone()), |_| true),
        MenuCommand::CopyShortenedUrl => {
            copy_values(selected, |i| Some(i.shortened_url.clone()), |_| true)
        }
        MenuCommand::CopyThumbnailUrl => {
            copy_values(selected, |i| Some(i.thumbnail_url.clone()), |_| true)
        }
        MenuCommand::CopyDeletionUrl => {
            copy_values(selected, |i| Some(i.deletion_url.clone()), |_| true)
        }
        MenuCommand::CopyFile => {
            let files: Vec<&Path> = selected
                .iter()
                .filter(|i| file_exists(&i.file_path))
                .map(|i| Path::new(&i.file_path))
                .collect();
            if !files.is_empty()
                && let Err(e) = sharex_core::clipboard::copy_files(&files)
            {
                log::error!("{e:#}");
            }
        }
        MenuCommand::CopyImage => {
            if let Some(i) = primary
                && file_exists(&i.file_path)
                && is_image(&i.file_path)
                && let Err(e) =
                    sharex_core::clipboard::copy_image_from_file(Path::new(&i.file_path))
            {
                log::error!("{e:#}");
            }
        }
        MenuCommand::CopyText => {
            if let Some(i) = primary
                && file_exists(&i.file_path)
                && is_text(&i.file_path)
                && let Err(e) = sharex_core::clipboard::copy_text_from_file(Path::new(&i.file_path))
            {
                log::error!("{e:#}");
            }
        }
        MenuCommand::CopyHtmlLink => copy_values(
            selected,
            |i| Some(format!("<a href=\"{0}\">{0}</a>", i.url)),
            |i| has_url(i),
        ),
        MenuCommand::CopyHtmlImage => copy_values(
            selected,
            |i| Some(format!("<img src=\"{}\"/>", i.url)),
            |i| has_image_url(i),
        ),
        MenuCommand::CopyHtmlLinkedImage => copy_values(
            selected,
            |i| {
                Some(format!(
                    "<a href=\"{}\"><img src=\"{}\"/></a>",
                    i.url, i.thumbnail_url
                ))
            },
            |i| has_linked_image(i),
        ),
        MenuCommand::CopyForumLink => copy_values(
            selected,
            |i| Some(format!("[url]{}[/url]", i.url)),
            |i| has_url(i),
        ),
        MenuCommand::CopyForumImage => copy_values(
            selected,
            |i| Some(format!("[img]{}[/img]", i.url)),
            |i| has_image_url(i),
        ),
        MenuCommand::CopyForumLinkedImage => copy_values(
            selected,
            |i| {
                Some(format!(
                    "[url={}][img]{}[/img][/url]",
                    i.url, i.thumbnail_url
                ))
            },
            |i| has_linked_image(i),
        ),
        MenuCommand::CopyMarkdownLink => copy_values(
            selected,
            |i| Some(format!("[{}]({})", i.file_name, i.url)),
            |i| has_url(i),
        ),
        MenuCommand::CopyMarkdownImage => copy_values(
            selected,
            |i| Some(format!("![{}]({})", i.file_name, i.url)),
            |i| has_image_url(i),
        ),
        MenuCommand::CopyMarkdownLinkedImage => copy_values(
            selected,
            |i| {
                Some(format!(
                    "[![{}]({})]({})",
                    i.file_name, i.thumbnail_url, i.url
                ))
            },
            |i| has_linked_image(i),
        ),
        MenuCommand::CopyFilePath => copy_values(
            selected,
            |i| Some(i.file_path.clone()),
            |i| !i.file_path.trim().is_empty(),
        ),
        MenuCommand::CopyFileName => copy_values(
            selected,
            |i| Some(file_stem(&i.file_path)),
            |i| !i.file_path.trim().is_empty(),
        ),
        MenuCommand::CopyFileNameWithExt => copy_values(
            selected,
            |i| Some(file_name(&i.file_path)),
            |i| !i.file_path.trim().is_empty(),
        ),
        MenuCommand::CopyFolder => copy_values(
            selected,
            |i| Some(folder(&i.file_path)),
            |i| !i.file_path.trim().is_empty(),
        ),
        _ => {}
    }
}

/// Platform-neutral menu specification entry used to verify menu layout and render NSH `MenuItem`s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuSpec {
    Separator,
    Item {
        label: String,
        icon: &'static str,
        shortcut: Option<&'static str>,
        cmd: MenuCommand,
    },
    Submenu {
        label: String,
        icon: &'static str,
        items: Vec<MenuSpec>,
    },
}

fn tidy_specs(entries: Vec<MenuSpec>) -> Vec<MenuSpec> {
    let mut out = Vec::new();
    let mut pending = false;
    for e in entries {
        match e {
            MenuSpec::Separator => pending = !out.is_empty(),
            item => {
                if pending {
                    out.push(MenuSpec::Separator);
                    pending = false;
                }
                out.push(item);
            }
        }
    }
    out
}

/// Builds the full context menu specification for `selected` in History or Image History.
pub fn context_menu_spec(
    selected: &[&HistoryItem],
    image_history: bool,
    svc: &HistoryServices,
) -> Vec<MenuSpec> {
    if selected.is_empty() {
        return Vec::new();
    }
    let single = selected.len() == 1;
    let item = single.then(|| selected[0]);
    let file = item.is_some_and(|i| file_exists(&i.file_path));
    let image_file = file && item.is_some_and(|i| is_image(&i.file_path));
    let text_file = file && item.is_some_and(|i| is_text(&i.file_path));
    let has_file = selected.iter().any(|i| file_exists(&i.file_path));
    let has_path = selected.iter().any(|i| !i.file_path.trim().is_empty());
    let has_folder = selected
        .iter()
        .any(|i| !folder(&i.file_path).trim().is_empty());
    let has_url_ = selected.iter().any(|i| has_url(i));
    let has_short = selected.iter().any(|i| !i.shortened_url.trim().is_empty());
    let has_thumb = selected.iter().any(|i| !i.thumbnail_url.trim().is_empty());
    let has_deletion = selected.iter().any(|i| !i.deletion_url.trim().is_empty());
    let has_image_url_ = selected.iter().any(|i| has_image_url(i));
    let has_linked = selected.iter().any(|i| has_linked_image(i));
    let favorite = selected.first().is_some_and(|i| i.favorite());

    let push_if = |list: &mut Vec<MenuSpec>,
                   cond: bool,
                   label: &str,
                   icon: &'static str,
                   shortcut: Option<&'static str>,
                   cmd: MenuCommand| {
        if cond {
            list.push(MenuSpec::Item {
                label: label.to_owned(),
                icon,
                shortcut,
                cmd,
            });
        }
    };

    let mut open = Vec::new();
    push_if(
        &mut open,
        single && has_url_,
        tr(s::HistoryWindows_URL),
        "",
        Some("enter"),
        MenuCommand::OpenUrl,
    );
    push_if(
        &mut open,
        single && has_short,
        tr(s::HistoryWindows_Shortened_URL),
        "",
        None,
        MenuCommand::OpenShortenedUrl,
    );
    push_if(
        &mut open,
        single && has_thumb,
        tr(s::HistoryWindows_Thumbnail_URL),
        "",
        None,
        MenuCommand::OpenThumbnailUrl,
    );
    push_if(
        &mut open,
        single && has_deletion,
        tr(s::HistoryWindows_Deletion_URL),
        "",
        None,
        MenuCommand::OpenDeletionUrl,
    );
    open.push(MenuSpec::Separator);
    push_if(
        &mut open,
        file,
        tr(s::HistoryWindows_File),
        "",
        Some("ctrl+enter"),
        MenuCommand::OpenFile,
    );
    push_if(
        &mut open,
        file,
        tr(s::HistoryWindows_Folder),
        "",
        Some("shift+enter"),
        MenuCommand::OpenFolder,
    );
    let open = tidy_specs(open);

    let (mut urls, mut files, mut html_link, mut html_img, mut forum, mut md, mut paths) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    push_if(
        &mut urls,
        has_url_,
        tr(s::HistoryWindows_URL),
        "",
        Some("ctrl+c"),
        MenuCommand::CopyUrl,
    );
    push_if(
        &mut urls,
        has_short,
        tr(s::HistoryWindows_Shortened_URL),
        "",
        None,
        MenuCommand::CopyShortenedUrl,
    );
    push_if(
        &mut urls,
        has_thumb,
        tr(s::HistoryWindows_Thumbnail_URL),
        "",
        None,
        MenuCommand::CopyThumbnailUrl,
    );
    push_if(
        &mut urls,
        has_deletion,
        tr(s::HistoryWindows_Deletion_URL),
        "",
        None,
        MenuCommand::CopyDeletionUrl,
    );
    push_if(
        &mut files,
        has_file,
        tr(s::HistoryWindows_File),
        "",
        Some("shift+c"),
        MenuCommand::CopyFile,
    );
    push_if(
        &mut files,
        image_file,
        tr(s::HistoryWindows_Image),
        "",
        Some("alt+c"),
        MenuCommand::CopyImage,
    );
    push_if(
        &mut files,
        text_file,
        tr(s::HistoryWindows_Text),
        "",
        None,
        MenuCommand::CopyText,
    );
    push_if(
        &mut html_link,
        has_url_,
        tr(s::HistoryWindows_HTML_link),
        "",
        None,
        MenuCommand::CopyHtmlLink,
    );
    push_if(
        &mut html_img,
        has_image_url_,
        tr(s::HistoryWindows_HTML_image),
        "",
        None,
        MenuCommand::CopyHtmlImage,
    );
    push_if(
        &mut html_img,
        has_linked,
        tr(s::HistoryWindows_HTML_linked_image),
        "",
        None,
        MenuCommand::CopyHtmlLinkedImage,
    );
    push_if(
        &mut forum,
        has_url_,
        tr(if image_history {
            s::HistoryWindows_Forum_link
        } else {
            s::HistoryWindows_Forum_BBCode_link
        }),
        "",
        None,
        MenuCommand::CopyForumLink,
    );
    push_if(
        &mut forum,
        has_image_url_,
        tr(if image_history {
            s::HistoryWindows_Forum_image
        } else {
            s::HistoryWindows_Forum_BBCode_image
        }),
        "",
        None,
        MenuCommand::CopyForumImage,
    );
    push_if(
        &mut forum,
        has_linked,
        tr(if image_history {
            s::HistoryWindows_Forum_linked_image
        } else {
            s::HistoryWindows_Forum_BBCode_linked_image
        }),
        "",
        None,
        MenuCommand::CopyForumLinkedImage,
    );
    push_if(
        &mut md,
        has_url_,
        tr(s::HistoryWindows_Markdown_link),
        "",
        None,
        MenuCommand::CopyMarkdownLink,
    );
    push_if(
        &mut md,
        has_image_url_,
        tr(s::HistoryWindows_Markdown_image),
        "",
        None,
        MenuCommand::CopyMarkdownImage,
    );
    push_if(
        &mut md,
        has_linked,
        tr(s::HistoryWindows_Markdown_linked_image),
        "",
        None,
        MenuCommand::CopyMarkdownLinkedImage,
    );
    push_if(
        &mut paths,
        has_path,
        tr(s::HistoryWindows_File_path),
        "",
        Some("ctrl+shift+c"),
        MenuCommand::CopyFilePath,
    );
    push_if(
        &mut paths,
        has_path,
        tr(s::HistoryWindows_File_name),
        "",
        None,
        MenuCommand::CopyFileName,
    );
    push_if(
        &mut paths,
        has_path,
        tr(s::HistoryWindows_File_name_with_extension),
        "",
        None,
        MenuCommand::CopyFileNameWithExt,
    );
    push_if(
        &mut paths,
        has_folder,
        tr(s::HistoryWindows_Folder),
        "",
        None,
        MenuCommand::CopyFolder,
    );

    let sep = || vec![MenuSpec::Separator];
    let copy = tidy_specs(if image_history {
        [
            urls,
            sep(),
            files,
            sep(),
            html_link,
            paths,
            sep(),
            html_img,
            forum,
            md,
        ]
        .concat()
    } else {
        [
            urls,
            sep(),
            files,
            sep(),
            html_link,
            html_img,
            sep(),
            forum,
            sep(),
            md,
            sep(),
            paths,
        ]
        .concat()
    });

    let mut entries = Vec::new();
    push_if(
        &mut entries,
        image_history && image_file,
        tr(s::HistoryWindows_Open_image),
        i::IMAGE,
        Some("enter"),
        MenuCommand::OpenImagePreview,
    );
    if !open.is_empty() {
        entries.push(MenuSpec::Submenu {
            label: tr(s::HistoryWindows_Open).to_owned(),
            icon: i::EXTERNAL_LINK,
            items: open,
        });
    }
    if image_history {
        entries.push(MenuSpec::Separator);
    }
    if !copy.is_empty() {
        entries.push(MenuSpec::Submenu {
            label: tr(s::HistoryWindows_Copy).to_owned(),
            icon: i::COPY,
            items: copy,
        });
    }
    entries.push(MenuSpec::Separator);
    let favorite_label = if image_history {
        tr(s::HistoryWindows_Toggle_favorite)
    } else if favorite {
        tr(s::HistoryWindow_Unfavorite)
    } else {
        tr(s::HistoryWindows_Favorite)
    };
    entries.push(MenuSpec::Item {
        label: favorite_label.to_owned(),
        icon: i::STAR,
        shortcut: None,
        cmd: MenuCommand::ToggleFavorite,
    });
    push_if(
        &mut entries,
        single,
        tr(s::HistoryWindows_Edit_tag),
        i::TAG,
        None,
        MenuCommand::EditTag,
    );
    push_if(
        &mut entries,
        single,
        tr(s::HistoryWindows_Edit_item),
        i::EDIT,
        None,
        MenuCommand::EditItem,
    );
    push_if(
        &mut entries,
        file,
        tr(s::HistoryWindows_Rename_file),
        i::FILE_EDIT,
        None,
        MenuCommand::RenameFile,
    );
    entries.push(MenuSpec::Item {
        label: tr(s::HistoryWindows_Delete_from_history).to_owned(),
        icon: i::CLEAR_LIST,
        shortcut: Some("delete"),
        cmd: MenuCommand::DeleteHistoryOnly,
    });
    push_if(
        &mut entries,
        has_file,
        tr(s::HistoryWindows_Delete_file_and_history_item),
        i::FILE_DELETE,
        Some("shift+delete"),
        MenuCommand::DeleteFilesAndHistory,
    );
    entries.push(MenuSpec::Separator);
    for handoff in handoffs(item.map(|it| it.file_path.as_str()), image_history, svc) {
        entries.push(MenuSpec::Item {
            label: handoff.label().to_owned(),
            icon: handoff.icon(),
            shortcut: handoff.nsh_shortcut(),
            cmd: MenuCommand::Handoff(handoff),
        });
    }
    tidy_specs(entries)
}

fn spec_to_menu_item(spec: MenuSpec, on_cmd: impl Fn(MenuCommand) + Copy + 'static) -> MenuItem {
    match spec {
        MenuSpec::Separator => MenuItem::separator(),
        MenuSpec::Item {
            label,
            icon,
            shortcut,
            cmd,
        } => {
            let mut m = MenuItem::new(label).on_select(move || on_cmd(cmd.clone()));
            if !icon.is_empty()
                && let Some(bytes) = svg_source(icon, IconPack::Modern, false)
            {
                m = m.icon(ImageSrc::svg_markup(&String::from_utf8_lossy(bytes)));
            }
            if let Some(sc) = shortcut {
                m = m.shortcut(sc);
            }
            m
        }
        MenuSpec::Submenu { label, icon, items } => {
            let children: Vec<MenuItem> = items
                .into_iter()
                .map(|c| spec_to_menu_item(c, on_cmd))
                .collect();
            let mut m = MenuItem::submenu(label, children);
            if !icon.is_empty()
                && let Some(bytes) = svg_source(icon, IconPack::Modern, false)
            {
                m = m.icon(ImageSrc::svg_markup(&String::from_utf8_lossy(bytes)));
            }
            m
        }
    }
}

/// Converts `selected` items into NSH `MenuItem`s ready for `popup_menu` / `popup_menu_at`.
pub fn build_context_menu_items(
    selected: &[&HistoryItem],
    image_history: bool,
    svc: &HistoryServices,
    on_cmd: impl Fn(MenuCommand) + Copy + 'static,
) -> Vec<MenuItem> {
    context_menu_spec(selected, image_history, svc)
        .into_iter()
        .map(|s| spec_to_menu_item(s, on_cmd))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::rc::Rc;

    fn noop() -> Option<crate::FileAction> {
        Some(Rc::new(|_, _| {}))
    }

    fn all_services() -> HistoryServices {
        HistoryServices {
            upload_file: noop(),
            edit_image: noop(),
            edit_image_in_photo_editor: noop(),
            edit_video: noop(),
            edit_audio: noop(),
            trim_video: noop(),
            trim_animated_gif: noop(),
            pin_to_screen: noop(),
            analyze_image: noop(),
            show_images: Some(Rc::new(|_, _| {})),
            ..Default::default()
        }
    }

    struct Files {
        dir: PathBuf,
    }

    impl Files {
        fn new(name: &str) -> Self {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "sharex-nsh-history-handoff-{name}-{}-{nonce}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            for f in ["shot.png", "anim.GIF", "clip.mp4", "song.m4a", "notes.txt"] {
                std::fs::write(dir.join(f), b"x").unwrap();
            }
            Files { dir }
        }

        fn path(&self, name: &str) -> String {
            self.dir.join(name).to_string_lossy().into_owned()
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    use Handoff::*;

    #[test]
    fn history_window_shows_each_handoff_for_the_files_it_takes() {
        let files = Files::new("history");
        let svc = all_services();
        let shown = |name: &str| handoffs(Some(&files.path(name)), false, &svc);
        assert_eq!(
            shown("shot.png"),
            vec![
                ShowImagePreview,
                UploadFile,
                EditImage,
                EditImageInPhotoEditor,
                PinToScreen,
                AnalyzeImage
            ]
        );
        assert_eq!(
            shown("anim.GIF"),
            vec![
                ShowImagePreview,
                UploadFile,
                EditImage,
                EditImageInPhotoEditor,
                TrimAnimatedGif,
                PinToScreen,
                AnalyzeImage
            ]
        );
        assert_eq!(shown("clip.mp4"), vec![UploadFile, EditVideo, TrimVideo]);
        assert_eq!(shown("song.m4a"), vec![UploadFile, EditAudio]);
        assert_eq!(shown("notes.txt"), vec![UploadFile]);
        assert_eq!(shown("missing.png"), Vec::<Handoff>::new());
        assert_eq!(handoffs(Some(""), false, &svc), Vec::<Handoff>::new());
        assert_eq!(handoffs(None, false, &svc), Vec::<Handoff>::new());
    }

    #[test]
    fn image_history_window_opens_images_from_its_first_entry_instead_of_show_image_preview() {
        let files = Files::new("image-history");
        let svc = all_services();
        assert_eq!(
            handoffs(Some(&files.path("shot.png")), true, &svc),
            vec![
                UploadFile,
                EditImage,
                EditImageInPhotoEditor,
                PinToScreen,
                AnalyzeImage
            ]
        );
        assert_eq!(
            handoffs(Some(&files.path("clip.mp4")), true, &svc),
            vec![UploadFile, EditVideo, TrimVideo]
        );
    }

    #[test]
    fn an_action_the_application_did_not_give_is_hidden() {
        let files = Files::new("services");
        let svc = HistoryServices {
            upload_file: noop(),
            edit_image: noop(),
            pin_to_screen: noop(),
            ..Default::default()
        };
        assert_eq!(
            handoffs(Some(&files.path("shot.png")), false, &svc),
            vec![UploadFile, EditImage, PinToScreen]
        );
        assert_eq!(
            handoffs(Some(&files.path("anim.GIF")), false, &svc),
            vec![UploadFile, EditImage, PinToScreen]
        );
        assert_eq!(
            handoffs(Some(&files.path("clip.mp4")), false, &svc),
            vec![UploadFile]
        );
        assert_eq!(
            handoffs(
                Some(&files.path("shot.png")),
                false,
                &HistoryServices::default()
            ),
            Vec::<Handoff>::new()
        );
    }

    #[test]
    fn running_an_action_checks_the_file_again() {
        let files = Files::new("accepts");
        assert!(UploadFile.accepts(&files.path("notes.txt")));
        assert!(!UploadFile.accepts(&files.path("missing.txt")));
        assert!(!EditImage.accepts(&files.path("clip.mp4")));
        assert!(PinToScreen.accepts(&files.path("anim.GIF")));
        assert!(EditVideo.accepts(&files.path("clip.mp4")));
        assert!(!EditVideo.accepts(&files.path("shot.png")));
        assert!(!TrimVideo.accepts(&files.path("shot.png")));
        assert!(!TrimAnimatedGif.accepts(&files.path("shot.png")));
        assert!(TrimAnimatedGif.accepts(&files.path("anim.GIF")));
    }

    #[test]
    fn shortcuts_and_icons_match_the_reference_menu() {
        let gestures: Vec<_> = Handoff::ALL.iter().map(|h| h.gesture()).collect();
        assert_eq!(
            gestures,
            vec![
                None,
                Some("Ctrl+U"),
                Some("Ctrl+E"),
                None,
                None,
                None,
                None,
                None,
                Some("Ctrl+P"),
                None
            ]
        );
        assert_eq!(Handoff::for_ctrl_key("u"), Some(UploadFile));
        assert_eq!(Handoff::for_ctrl_key("e"), Some(EditImage));
        assert_eq!(Handoff::for_ctrl_key("p"), Some(PinToScreen));
        assert_eq!(Handoff::for_ctrl_key("t"), None);
        let icons: Vec<_> = Handoff::ALL.iter().map(|h| h.icon()).collect();
        assert_eq!(
            icons,
            vec![
                i::EYE,
                i::UPLOAD,
                i::IMAGE_EDITOR,
                i::LAYERS,
                i::FILM,
                i::AUDIO,
                i::SCISSORS,
                i::SCISSORS,
                i::PIN,
                i::INSPECT_WINDOW
            ]
        );
    }

    #[test]
    fn build_context_menu_populates_open_copy_and_edit_entries() {
        let files = Files::new("menu");
        let svc = all_services();
        let item = HistoryItem {
            id: 42,
            file_name: "shot.png".into(),
            file_path: files.path("shot.png"),
            url: "https://example.com/shot.png".into(),
            thumbnail_url: "https://example.com/thumb.png".into(),
            deletion_url: "https://example.com/del".into(),
            shortened_url: "https://sho.rt/1".into(),
            ..Default::default()
        };
        let specs = context_menu_spec(&[&item], false, &svc);
        assert!(specs.iter().any(
            |s| matches!(s, MenuSpec::Submenu { label, .. } if label == tr(s::HistoryWindows_Open))
        ));
        assert!(specs.iter().any(
            |s| matches!(s, MenuSpec::Submenu { label, .. } if label == tr(s::HistoryWindows_Copy))
        ));
        assert!(specs.iter().any(|s| matches!(
            s,
            MenuSpec::Item {
                cmd: MenuCommand::EditItem,
                ..
            }
        )));
        let items = build_context_menu_items(&[&item], false, &svc, |_| {});
        assert!(!items.is_empty());
    }
}
