//! Main Window task context menu (`MainWindow.BuildTaskContextMenu`, `BuildOpenTaskMenu`, `BuildCopyTaskMenu`),
//! empty-area menu, task shortcuts (`Ctrl+C`, `Ctrl+V`, `Ctrl+U`, `Ctrl+D`, `Ctrl+E`, `Ctrl+P`, `Enter`, `Delete`),
//! and command execution (`UploadInfoManager`, `UploadInfoStatus`).

use nsh_core::{element::desktop::MenuItem, prelude::blocking};
use sharex_core::{
    TaskStatus, TaskViewMode,
    destinations::{FILE_DESTINATIONS, URL_SHARING_SERVICES, URL_SHORTENERS},
    external_program::{ExternalProgram, check_extension},
    files::{
        IMAGE_EXTENSIONS, file_name, file_name_extension, file_stem, is_audio_file, is_image_file,
        is_text_file, is_video_file,
    },
    name_parser::{NameParser, NameParserType},
    settings::ImageCombinerOrientation,
};
use sharex_icons::app as i;
use sharex_l10n::{main as m, tr};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::{
    store::{AppStore, CaptureEntry},
    tools_views::ActiveTool,
};

pub mod pattern {
    pub const HTML_LINK: &str = "<a href=\"$url\">$url</a>";
    pub const HTML_IMAGE: &str = "<img src=\"$url\">";
    pub const HTML_LINKED_IMAGE: &str = "<a href=\"$url\"><img src=\"$thumbnailurl\"></a>";
    pub const FORUM_LINK: &str = "[url]$url[/url]";
    pub const FORUM_IMAGE: &str = "[img]$url[/img]";
    pub const FORUM_LINKED_IMAGE: &str = "[url=$url][img]$thumbnailurl[/img][/url]";
    pub const WIKI_IMAGE: &str = "[$url]";
    pub const WIKI_LINKED_IMAGE: &str = "[$url $thumbnailurl]";
    pub const MARKDOWN_LINK: &str = "[$url]($url)";
    pub const MARKDOWN_IMAGE: &str = "![]($url)";
    pub const MARKDOWN_LINKED_IMAGE: &str = "[![]($thumbnailurl)]($url)";
}

/// `UploadInfoStatus` of a task entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub url: bool,
    pub shortened_url: bool,
    pub thumbnail_url: bool,
    pub deletion_url: bool,
    pub file_url: bool,
    pub image_url: bool,
    pub file_path_valid: bool,
    pub file_exists: bool,
    pub thumbnail_file_exists: bool,
    pub image_file: bool,
    pub video_file: bool,
    pub audio_file: bool,
    pub text_file: bool,
    pub gif_file: bool,
    pub working: bool,
    pub error: bool,
    pub response: bool,
}

fn non_empty(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|s| !s.is_empty())
}

fn has_extension(p: &Path) -> bool {
    p.extension().is_some_and(|e| !e.is_empty())
}

fn is_file_url(url: &str) -> bool {
    url.rfind('/')
        .is_some_and(|idx| url[idx + 1..].contains('.'))
}

pub fn is_image_url(url: &str) -> bool {
    let ext = file_name_extension(url);
    IMAGE_EXTENSIONS
        .iter()
        .any(|e| e.eq_ignore_ascii_case(&ext))
}

pub fn is_working_status(status: TaskStatus) -> bool {
    matches!(
        status,
        TaskStatus::Preparing | TaskStatus::Working | TaskStatus::Stopping
    )
}

impl Status {
    pub fn of(entry: &CaptureEntry, exists: &dyn Fn(&Path) -> bool) -> Self {
        let url = non_empty(&entry.url);
        let file_url = url.is_some_and(is_file_url);
        let path_buf = entry.path.as_deref().map(PathBuf::from);
        let path = path_buf.as_deref().filter(|p| has_extension(p));
        let existing = path.filter(|p| exists(p));
        let thumb_buf = entry.thumbnail_file.as_deref().map(PathBuf::from);
        let thumbnail = thumb_buf.as_deref().filter(|p| has_extension(p));
        Status {
            url: url.is_some(),
            shortened_url: non_empty(&entry.shortened_url).is_some(),
            thumbnail_url: non_empty(&entry.thumbnail_url).is_some(),
            deletion_url: non_empty(&entry.deletion_url).is_some(),
            file_url,
            image_url: file_url && url.is_some_and(is_image_url),
            file_path_valid: path.is_some(),
            file_exists: existing.is_some(),
            thumbnail_file_exists: thumbnail.is_some_and(exists),
            image_file: existing.is_some_and(is_image_file),
            video_file: existing.is_some_and(is_video_file),
            audio_file: existing.is_some_and(is_audio_file),
            text_file: existing.is_some_and(is_text_file),
            gif_file: existing
                .is_some_and(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"))),
            working: is_working_status(entry.task_status),
            error: match &entry.upload_result {
                Some(r) => r.is_error(),
                None => entry.error.is_some() || entry.task_status == TaskStatus::Failed,
            },
            response: entry
                .upload_result
                .as_ref()
                .is_some_and(|r| !r.response.is_empty()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenItem {
    Url,
    ShortenedUrl,
    ThumbnailUrl,
    DeletionUrl,
    File,
    Folder,
    ThumbnailFile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyItem {
    Url,
    ShortenedUrl,
    ThumbnailUrl,
    DeletionUrl,
    File,
    Image,
    ImageDimensions,
    Text,
    ThumbnailFile,
    ThumbnailImage,
    HtmlLink,
    HtmlImage,
    HtmlLinkedImage,
    ForumLink,
    ForumImage,
    ForumLinkedImage,
    MarkdownLink,
    MarkdownImage,
    MarkdownLinkedImage,
    FilePath,
    FileName,
    FileNameWithExtension,
    Folder,
    Custom(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    ShowErrors,
    StopUpload,
    Open(OpenItem),
    Copy(CopyItem),
    TryOpen,
    TryCopy,
    Upload,
    Download,
    EditImage,
    PhotoEditor,
    ResizeImage,
    EditVideo,
    EditAudio,
    TrimVideo,
    TrimGif,
    BeautifyImage,
    ImageEffects,
    PinToScreen,
    DeleteItem,
    DeleteFile,
    DeleteRemotely,
    Shorten(&'static str),
    Share(&'static str),
    AnalyzeImage,
    GoogleLens,
    BingVisualSearch,
    QrCode,
    Ocr,
    CombineImages(ImageCombinerOrientation),
    ShowResponse,
    ClearTasks,
    SwitchView,
    ClipboardUpload,
    RunAction(usize),
}

impl Command {
    pub fn available(self) -> bool {
        // S3 remote delete and core actions are supported; video/gif trimmers & beautifier/pin wait on Package C/B3.
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Submenu {
    Open,
    Copy,
    RunAction,
    ShortenUrl,
    ShareUrl,
    CombineImages,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Item {
        command: Command,
        label: String,
        icon: &'static str,
        gesture: Option<&'static str>,
        enabled: bool,
    },
    Menu {
        submenu: Submenu,
        label: String,
        icon: &'static str,
        enabled: bool,
        children: Vec<Node>,
    },
    Separator,
}

fn item(command: Command, label: impl Into<String>, icon: &'static str) -> Node {
    Node::Item {
        command,
        label: label.into(),
        icon,
        gesture: None,
        enabled: command.available(),
    }
}

fn keyed(
    command: Command,
    label: impl Into<String>,
    icon: &'static str,
    gesture: &'static str,
) -> Node {
    Node::Item {
        command,
        label: label.into(),
        icon,
        gesture: Some(gesture),
        enabled: command.available(),
    }
}

fn menu(submenu: Submenu, label: &str, icon: &'static str, children: Vec<Node>) -> Node {
    Node::Menu {
        submenu,
        label: label.to_string(),
        icon,
        enabled: true,
        children,
    }
}

fn tidy(nodes: Vec<Node>) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    let mut pending = false;
    for node in nodes {
        match node {
            Node::Separator => pending = !out.is_empty(),
            node => {
                if std::mem::take(&mut pending) {
                    out.push(Node::Separator);
                }
                out.push(node);
            }
        }
    }
    out
}

pub struct MenuInput<'a> {
    pub selected: &'a [Status],
    pub list_view: bool,
    pub task_count: usize,
    pub disable_upload: bool,
    pub clipboard_formats: &'a [String],
    pub external_actions: &'a [(usize, String)],
    pub remote_delete: bool,
}

fn view_entries(list_view: bool, task_count: usize) -> Vec<Node> {
    let mut entries = Vec::new();
    if task_count > 0 {
        let clear = if list_view {
            m::MainWindow_ClearTaskList
        } else {
            m::MainWindow_ClearThumbnailView
        };
        entries.push(item(Command::ClearTasks, tr(clear), i::CLEAR_LIST));
    }
    entries.push(if list_view {
        item(
            Command::SwitchView,
            tr(m::MainWindow_SwitchToThumbnailView),
            i::GRID,
        )
    } else {
        item(
            Command::SwitchView,
            tr(m::MainWindow_SwitchToListView),
            i::LIST_VIEW,
        )
    });
    entries
}

pub fn area_menu(list_view: bool, task_count: usize) -> Vec<Node> {
    view_entries(list_view, task_count)
}

pub fn task_menu(input: &MenuInput) -> Vec<Node> {
    let all = input.selected;
    let Some(&s) = all.first() else {
        return view_entries(input.list_view, input.task_count);
    };
    let working = all.iter().any(|x| x.working);
    let idle = !working;
    let uploads = !input.disable_upload;
    let any_image = all.iter().any(|x| x.image_file);
    let mut v = Vec::new();
    let mut add = |show: bool, node: Node| {
        if show {
            v.push(node);
        }
    };
    add(
        idle && s.error,
        item(
            Command::ShowErrors,
            tr(m::MainWindow_ShowErrors),
            i::WARNING,
        ),
    );
    add(
        working,
        item(
            Command::StopUpload,
            tr(m::MainWindow_StopUpload),
            i::CIRCLE_STOP,
        ),
    );
    add(
        true,
        menu(
            Submenu::Open,
            tr(m::MainWindow_Open),
            i::EXTERNAL_LINK,
            open_menu(s),
        ),
    );
    add(
        idle,
        menu(
            Submenu::Copy,
            tr(m::MainWindow_Copy),
            i::COPY,
            copy_menu(s, all, input.clipboard_formats),
        ),
    );
    add(
        uploads && idle && s.file_exists,
        keyed(
            Command::Upload,
            tr(m::MainWindow_UploadSelectedFile),
            i::FILE_UPLOAD,
            "Ctrl+U",
        ),
    );
    add(
        idle && s.file_url,
        keyed(
            Command::Download,
            tr(m::MainWindow_DownloadSelectedUrl),
            i::DOWNLOAD,
            "Ctrl+D",
        ),
    );
    add(
        idle && s.image_file,
        keyed(
            Command::EditImage,
            tr(m::MainWindow_EditImage),
            i::IMAGE_EDITOR,
            "Ctrl+E",
        ),
    );
    add(
        idle && any_image,
        item(
            Command::PhotoEditor,
            tr(m::MainWindow_EditImageInPhotoEditor),
            i::LAYERS,
        ),
    );
    add(
        idle && any_image,
        item(
            Command::ResizeImage,
            tr(m::MainWindow_ResizeImage),
            i::RESIZE,
        ),
    );
    add(
        idle && s.video_file,
        item(
            Command::EditVideo,
            tr(sharex_l10n::video_editor::EditVideo),
            i::FILM,
        ),
    );
    add(
        idle && s.video_file,
        item(Command::TrimVideo, tr(m::MainWindow_TrimVideo), i::SCISSORS),
    );
    add(
        idle && s.audio_file,
        item(
            Command::EditAudio,
            tr(sharex_l10n::audio_editor::EditAudio),
            i::AUDIO,
        ),
    );
    add(
        idle && s.gif_file,
        item(
            Command::TrimGif,
            tr(m::MainWindow_TrimAnimatedGif),
            i::SCISSORS,
        ),
    );
    add(
        idle && s.image_file,
        item(
            Command::BeautifyImage,
            tr(m::MainWindow_BeautifyImage),
            i::IMAGE_BEAUTIFIER,
        ),
    );
    add(
        idle && s.image_file,
        item(
            Command::ImageEffects,
            tr(m::MainWindow_AddImageEffects),
            i::MAGIC_WAND,
        ),
    );
    add(
        idle && s.image_file,
        keyed(
            Command::PinToScreen,
            tr(m::MainWindow_PinToScreen),
            i::PIN,
            "Ctrl+P",
        ),
    );
    add(
        idle && !input.external_actions.is_empty(),
        menu(
            Submenu::RunAction,
            tr(m::MainWindow_RunAction),
            i::PLAY,
            input
                .external_actions
                .iter()
                .map(|(index, name)| item(Command::RunAction(*index), name.clone(), i::PLAY))
                .collect(),
        ),
    );
    add(
        idle,
        keyed(
            Command::DeleteItem,
            tr(m::MainWindow_DeleteSelectedItem),
            i::TRASH,
            "Delete",
        ),
    );
    add(
        idle && s.file_exists,
        keyed(
            Command::DeleteFile,
            tr(m::MainWindow_DeleteSelectedFile),
            i::FILE_DELETE,
            "Shift+Delete",
        ),
    );
    add(
        all.len() == 1 && idle && input.remote_delete,
        item(
            Command::DeleteRemotely,
            tr(m::MainWindow_DeleteItemRemotely),
            i::CLOUD_OFF,
        ),
    );
    add(
        uploads && idle && s.url,
        menu(
            Submenu::ShortenUrl,
            tr(m::MainWindow_ShortenSelectedUrl),
            i::SHORT_LINK,
            shortener_menu(),
        ),
    );
    add(
        uploads && idle && s.url,
        menu(
            Submenu::ShareUrl,
            tr(m::MainWindow_ShareSelectedUrl),
            i::SHARE,
            sharing_menu(),
        ),
    );
    add(
        idle && s.image_file,
        item(
            Command::AnalyzeImage,
            tr(m::MainWindow_AnalyzeImage),
            i::ROBOT,
        ),
    );
    add(
        idle && s.url,
        item(
            Command::GoogleLens,
            tr(m::MainWindow_SearchWithGoogleLens),
            i::SEARCH,
        ),
    );
    add(
        idle && s.url,
        item(
            Command::BingVisualSearch,
            tr(m::MainWindow_SearchWithBingVisualSearch),
            i::INSPECT_WINDOW,
        ),
    );
    add(
        idle && s.url,
        item(Command::QrCode, tr(m::MainWindow_ShowQRCode), i::QR_CODE),
    );
    add(
        idle && s.image_file,
        item(
            Command::Ocr,
            tr(m::MainWindow_OCRImage),
            i::TEXT_RECOGNITION,
        ),
    );
    add(
        idle && all.iter().filter(|x| x.image_file).count() > 1,
        menu(
            Submenu::CombineImages,
            tr(m::MainWindow_CombineImagesDialog),
            i::COMBINE,
            combine_images_menu(),
        ),
    );
    add(
        idle && s.response,
        item(
            Command::ShowResponse,
            tr(m::MainWindow_ShowResponse),
            i::FILE_TEXT,
        ),
    );
    v.push(Node::Separator);
    v.extend(view_entries(input.list_view, input.task_count));
    tidy(v)
}

fn open_menu(s: Status) -> Vec<Node> {
    let mut v = Vec::new();
    let mut add = |show: bool, node: Node| {
        if show {
            v.push(node);
        }
    };
    add(
        s.url,
        keyed(
            Command::Open(OpenItem::Url),
            tr(m::MainWindow_Url),
            i::LINK,
            "Return",
        ),
    );
    add(
        s.shortened_url,
        item(
            Command::Open(OpenItem::ShortenedUrl),
            tr(m::MainWindow_ShortenedUrl),
            i::SHORT_LINK,
        ),
    );
    add(
        s.thumbnail_url,
        item(
            Command::Open(OpenItem::ThumbnailUrl),
            tr(m::MainWindow_ThumbnailUrl),
            i::IMAGE,
        ),
    );
    add(
        s.deletion_url,
        item(
            Command::Open(OpenItem::DeletionUrl),
            tr(m::MainWindow_DeletionUrl),
            i::TRASH,
        ),
    );
    v.push(Node::Separator);
    let mut add = |show: bool, node: Node| {
        if show {
            v.push(node);
        }
    };
    add(
        s.file_exists,
        keyed(
            Command::Open(OpenItem::File),
            tr(m::MainWindow_File),
            i::FILE,
            "Ctrl+Return",
        ),
    );
    add(
        s.file_exists,
        keyed(
            Command::Open(OpenItem::Folder),
            tr(m::MainWindow_Folder),
            i::FOLDER_OPEN,
            "Shift+Return",
        ),
    );
    add(
        s.thumbnail_file_exists,
        item(
            Command::Open(OpenItem::ThumbnailFile),
            tr(m::MainWindow_ThumbnailFile),
            i::FILE_IMAGE,
        ),
    );
    tidy(v)
}

fn copy_menu(s: Status, all: &[Status], formats: &[String]) -> Vec<Node> {
    let any = |f: fn(&Status) -> bool| all.iter().any(f);
    let c = Command::Copy;
    let mut v = Vec::new();
    let mut add = |show: bool, node: Node| {
        if show {
            v.push(node);
        }
    };
    add(
        any(|x| x.url),
        keyed(c(CopyItem::Url), tr(m::MainWindow_Url), i::LINK, "Ctrl+C"),
    );
    add(
        any(|x| x.shortened_url),
        item(
            c(CopyItem::ShortenedUrl),
            tr(m::MainWindow_ShortenedUrl),
            i::SHORT_LINK,
        ),
    );
    add(
        any(|x| x.thumbnail_url),
        item(
            c(CopyItem::ThumbnailUrl),
            tr(m::MainWindow_ThumbnailUrl),
            i::IMAGE,
        ),
    );
    add(
        any(|x| x.deletion_url),
        item(
            c(CopyItem::DeletionUrl),
            tr(m::MainWindow_DeletionUrl),
            i::TRASH,
        ),
    );
    v.push(Node::Separator);
    let mut add = |show: bool, node: Node| {
        if show {
            v.push(node);
        }
    };
    add(
        s.file_exists,
        keyed(
            c(CopyItem::File),
            tr(m::MainWindow_File),
            i::FILE,
            "Shift+C",
        ),
    );
    add(
        s.image_file,
        keyed(
            c(CopyItem::Image),
            tr(m::MainWindow_Image),
            i::IMAGE,
            "Alt+C",
        ),
    );
    add(
        s.image_file,
        item(
            c(CopyItem::ImageDimensions),
            tr(m::MainWindow_ImageDimensions),
            i::RULER,
        ),
    );
    add(
        s.text_file,
        item(c(CopyItem::Text), tr(m::MainWindow_Text), i::FILE_TEXT),
    );
    add(
        s.thumbnail_file_exists,
        item(
            c(CopyItem::ThumbnailFile),
            tr(m::MainWindow_ThumbnailFile),
            i::FILE_IMAGE,
        ),
    );
    add(
        s.thumbnail_file_exists,
        item(
            c(CopyItem::ThumbnailImage),
            tr(m::MainWindow_ThumbnailImage),
            i::IMAGES,
        ),
    );
    v.push(Node::Separator);
    let mut add = |show: bool, node: Node| {
        if show {
            v.push(node);
        }
    };
    add(
        any(|x| x.url),
        item(c(CopyItem::HtmlLink), tr(m::MainWindow_HtmlLink), i::CODE),
    );
    add(
        any(|x| x.image_url),
        item(
            c(CopyItem::HtmlImage),
            tr(m::MainWindow_HtmlImage),
            i::FILE_CODE,
        ),
    );
    add(
        any(|x| x.image_url && x.thumbnail_url),
        item(
            c(CopyItem::HtmlLinkedImage),
            tr(m::MainWindow_HtmlLinkedImage),
            i::BRACES,
        ),
    );
    add(
        any(|x| x.url),
        item(
            c(CopyItem::ForumLink),
            tr(m::MainWindow_ForumLink),
            i::MESSAGE,
        ),
    );
    add(
        any(|x| x.image_url && x.url),
        item(
            c(CopyItem::ForumImage),
            tr(m::MainWindow_ForumImage),
            i::MESSAGES,
        ),
    );
    add(
        any(|x| x.image_url && x.thumbnail_url),
        item(
            c(CopyItem::ForumLinkedImage),
            tr(m::MainWindow_ForumLinkedImage),
            i::MESSAGE_SHARE,
        ),
    );
    add(
        any(|x| x.url),
        item(
            c(CopyItem::MarkdownLink),
            tr(m::MainWindow_MarkdownLink),
            i::LINK,
        ),
    );
    add(
        any(|x| x.image_url),
        item(
            c(CopyItem::MarkdownImage),
            tr(m::MainWindow_MarkdownImage),
            i::IMAGE,
        ),
    );
    add(
        any(|x| x.image_url && x.thumbnail_url),
        item(
            c(CopyItem::MarkdownLinkedImage),
            tr(m::MainWindow_MarkdownLinkedImage),
            i::IMAGES,
        ),
    );
    v.push(Node::Separator);
    let mut add = |show: bool, node: Node| {
        if show {
            v.push(node);
        }
    };
    add(
        any(|x| x.file_path_valid),
        keyed(
            c(CopyItem::FilePath),
            tr(m::MainWindow_FilePath),
            i::FILE_PATH,
            "Ctrl+Shift+C",
        ),
    );
    add(
        any(|x| x.file_path_valid),
        item(c(CopyItem::FileName), tr(m::MainWindow_FileName), i::FILE),
    );
    add(
        any(|x| x.file_path_valid),
        item(
            c(CopyItem::FileNameWithExtension),
            tr(m::MainWindow_FileNameWithExtension),
            i::FILES,
        ),
    );
    add(
        any(|x| x.file_path_valid),
        item(c(CopyItem::Folder), tr(m::MainWindow_Folder), i::FOLDER),
    );
    if !formats.is_empty() {
        v.push(Node::Separator);
        for (index, description) in formats.iter().enumerate() {
            v.push(item(
                c(CopyItem::Custom(index)),
                description.clone(),
                i::CLIPBOARD_COPY,
            ));
        }
    }
    tidy(v)
}

fn shortener_menu() -> Vec<Node> {
    URL_SHORTENERS
        .names()
        .map(|n| {
            item(
                Command::Shorten(n),
                URL_SHORTENERS.describe(n),
                i::SHORT_LINK,
            )
        })
        .collect()
}

fn combine_images_menu() -> Vec<Node> {
    vec![
        item(
            Command::CombineImages(ImageCombinerOrientation::Horizontal),
            tr(m::MainWindow_Horizontally),
            i::COLUMNS,
        ),
        item(
            Command::CombineImages(ImageCombinerOrientation::Vertical),
            tr(m::MainWindow_Vertically),
            i::ROWS,
        ),
    ]
}

fn sharing_menu() -> Vec<Node> {
    URL_SHARING_SERVICES
        .names()
        .map(|n| {
            item(
                Command::Share(n),
                URL_SHARING_SERVICES.describe(n),
                i::SHARE,
            )
        })
        .collect()
}

pub fn external_actions(
    path: Option<&Path>,
    programs: Option<&[ExternalProgram]>,
) -> Vec<(usize, String)> {
    let Some(path) = path.filter(|p| p.is_file()) else {
        return Vec::new();
    };
    let path = path.to_string_lossy();
    programs
        .unwrap_or_default()
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.name.is_empty() && check_extension(&path, &p.extensions))
        .map(|(index, p)| (index, truncate_with_ending(&p.name, 50, "...")))
        .collect()
}

fn truncate_with_ending(text: &str, max: usize, ending: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let keep = max.saturating_sub(ending.chars().count());
    if chars.len() <= max || keep == 0 {
        return text.to_string();
    }
    chars[..keep].iter().collect::<String>() + ending
}

pub fn can_delete_remotely(entry: &CaptureEntry) -> bool {
    non_empty(&entry.url).is_some() && entry.host == FILE_DESTINATIONS.describe("AmazonS3")
}

pub fn s3_configured(uploaders: &sharex_uploaders::UploadersConfig) -> bool {
    sharex_uploaders::instance_validate::validate_uploader_config("AmazonS3", uploaders).is_ok()
}

pub fn shortcut(key: &str, ctrl: bool, shift: bool, alt: bool) -> Option<Command> {
    let key_lower = key.to_ascii_lowercase();
    Some(match key_lower.as_str() {
        "enter" | "return" if ctrl => Command::Open(OpenItem::File),
        "enter" | "return" if shift => Command::Open(OpenItem::Folder),
        "enter" | "return" => Command::TryOpen,
        "c" if ctrl && shift => Command::Copy(CopyItem::FilePath),
        "c" if shift => Command::Copy(CopyItem::File),
        "c" if alt => Command::Copy(CopyItem::Image),
        "c" if ctrl => Command::TryCopy,
        "v" if ctrl => Command::ClipboardUpload,
        "u" if ctrl => Command::Upload,
        "d" if ctrl => Command::Download,
        "e" if ctrl => Command::EditImage,
        "p" if ctrl => Command::PinToScreen,
        "delete" if shift => Command::DeleteFile,
        "delete" => Command::DeleteItem,
        _ => return None,
    })
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRoute {
    Ignore,
    CloseMenu,
    CloseWindow,
    Run(Command),
}

#[allow(dead_code)]
pub fn route_key(
    key: &str,
    ctrl: bool,
    shift: bool,
    alt: bool,
    menu_open: bool,
    dialog_open: bool,
) -> KeyRoute {
    let key_lower = key.to_ascii_lowercase();
    if dialog_open {
        KeyRoute::Ignore
    } else if menu_open {
        if key_lower == "escape" {
            KeyRoute::CloseMenu
        } else {
            KeyRoute::Ignore
        }
    } else if key_lower == "escape" {
        KeyRoute::CloseWindow
    } else {
        shortcut(key, ctrl, shift, alt).map_or(KeyRoute::Ignore, KeyRoute::Run)
    }
}

pub fn is_menu_key(key: &str, shift: bool) -> bool {
    let key_lower = key.to_ascii_lowercase();
    key_lower == "menu" || (key_lower == "f10" && shift) || key_lower == "contextmenu"
}

pub fn file_delete_answer(accepted: bool, dont_remind: bool) -> (bool, bool) {
    (accepted, accepted && dont_remind)
}

pub fn join_texts(texts: &[String]) -> Option<String> {
    let text = texts.join("\r\n");
    (!text.is_empty()).then_some(text)
}

pub fn replace_upload_info(mut out: String, entry: &CaptureEntry) -> String {
    let file_path = entry.path.clone().unwrap_or_default();
    let best = entry
        .shortened_url
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| entry.url.as_deref().filter(|s| !s.is_empty()))
        .unwrap_or(&file_path)
        .to_string();
    let folder = entry
        .path
        .as_deref()
        .and_then(|p| Path::new(p).parent())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let thumb = entry.thumbnail_file.clone().unwrap_or_default();
    for (k, v) in [
        ("$result", best),
        ("$url", entry.url.clone().unwrap_or_default()),
        ("$shorturl", entry.shortened_url.clone().unwrap_or_default()),
        (
            "$thumbnailurl",
            entry.thumbnail_url.clone().unwrap_or_default(),
        ),
        (
            "$deletionurl",
            entry.deletion_url.clone().unwrap_or_default(),
        ),
        ("$filenamenoext", file_stem(&entry.label)),
        ("$filename", entry.label.clone()),
        ("$filepath", file_path),
        ("$folderpath", folder.clone()),
        ("$foldername", file_name(&folder)),
        ("$thumbnailfilenamenoext", file_stem(&thumb)),
        ("$thumbnailfilename", file_name(&thumb)),
    ] {
        out = out.replace(k, &v);
    }
    out
}

pub fn upload_info(parser: &mut NameParser, format: &str, entry: &CaptureEntry) -> String {
    if format.is_empty() {
        return String::new();
    }
    let text = parser.parse(format);
    replace_upload_info(text, entry)
}

pub fn build_nodes_for_store(store: AppStore, selected: &[CaptureEntry]) -> Vec<Node> {
    let statuses: Vec<Status> = selected
        .iter()
        .map(|e| Status::of(e, &|p| p.is_file()))
        .collect();
    let app_cfg = crate::store_settings::load_app_config();
    let uploaders = crate::uploaders_views::load_uploaders_config();
    let formats: Vec<String> = app_cfg
        .clipboard_content_formats
        .iter()
        .map(|f| f.description.clone())
        .collect();
    let first_path = selected
        .first()
        .and_then(|e| e.path.as_deref())
        .map(PathBuf::from);
    let actions = external_actions(
        first_path.as_deref(),
        app_cfg.default_task_settings.external_programs.as_deref(),
    );
    let input = MenuInput {
        selected: &statuses,
        list_view: store.view_mode.get_untracked() == TaskViewMode::ListView,
        task_count: store.entry_count(),
        disable_upload: store.disable_upload.get_untracked(),
        clipboard_formats: &formats,
        external_actions: &actions,
        remote_delete: selected
            .first()
            .is_some_and(|e| can_delete_remotely(e) && s3_configured(&uploaders)),
    };
    task_menu(&input)
}

pub fn nodes_to_menu_items(
    store: AppStore,
    nodes: Vec<Node>,
    selected: Vec<CaptureEntry>,
) -> Vec<MenuItem> {
    let selected = Rc::new(selected);
    let parser = Rc::new(RefCell::new(NameParser::new(NameParserType::Default)));
    nodes_to_items_inner(store, nodes, &selected, &parser)
}

fn nodes_to_items_inner(
    store: AppStore,
    nodes: Vec<Node>,
    selected: &Rc<Vec<CaptureEntry>>,
    parser: &Rc<RefCell<NameParser>>,
) -> Vec<MenuItem> {
    nodes
        .into_iter()
        .map(|node| match node {
            Node::Separator => MenuItem::separator(),
            Node::Item {
                command,
                label,
                enabled,
                gesture,
                ..
            } => {
                let mut item = MenuItem::new(label).disabled(!enabled);
                if let Some(g) = gesture {
                    item = item.shortcut(&g.to_ascii_lowercase().replace("return", "enter"));
                }
                if enabled {
                    let sel = Rc::clone(selected);
                    let parser = Rc::clone(parser);
                    item = item.on_select(move || {
                        let mut p = parser.borrow_mut();
                        run_command(store, command, &sel, &mut p);
                    });
                }
                item
            }
            Node::Menu {
                label,
                enabled,
                children,
                ..
            } => {
                let sub = nodes_to_items_inner(store, children, selected, parser);
                MenuItem::submenu(label, sub).disabled(!enabled)
            }
        })
        .collect()
}

pub fn run_command(
    store: AppStore,
    command: Command,
    entries: &[CaptureEntry],
    parser: &mut NameParser,
) {
    let statuses: Vec<Status> = entries
        .iter()
        .map(|e| Status::of(e, &|p| p.is_file()))
        .collect();
    let first = entries.first().zip(statuses.first().copied());
    let ids: Vec<u64> = entries.iter().map(|e| e.id).collect();
    let entry_path = |e: &CaptureEntry| e.path.as_deref().map(PathBuf::from).unwrap_or_default();

    match command {
        Command::ShowErrors => {
            if let Some(e) = entries.first() {
                crate::flow_diagnostics::open_task_errors(store, e);
            }
        }
        Command::StopUpload => store.stop_tasks(&ids),
        Command::Open(what) => {
            let Some((e, s)) = first else { return };
            match what {
                OpenItem::Url if s.url => open_url_safe(e.url.as_deref().unwrap_or_default()),
                OpenItem::ShortenedUrl if s.shortened_url => {
                    open_url_safe(e.shortened_url.as_deref().unwrap_or_default())
                }
                OpenItem::ThumbnailUrl if s.thumbnail_url => {
                    open_url_safe(e.thumbnail_url.as_deref().unwrap_or_default())
                }
                OpenItem::DeletionUrl if s.deletion_url => {
                    open_url_safe(e.deletion_url.as_deref().unwrap_or_default())
                }
                OpenItem::File => {
                    crate::flow_diagnostics::open_existing_file(store, &entry_path(e));
                }
                OpenItem::Folder if s.file_exists => show_in_explorer_safe(&entry_path(e)),
                OpenItem::ThumbnailFile if s.thumbnail_file_exists => {
                    if let Some(ref tf) = e.thumbnail_file {
                        open_path_safe(Path::new(tf));
                    }
                }
                _ => {}
            }
        }
        Command::TryOpen => {
            if let Some((e, s)) = first {
                if s.shortened_url {
                    open_url_safe(e.shortened_url.as_deref().unwrap_or_default());
                } else if s.url {
                    open_url_safe(e.url.as_deref().unwrap_or_default());
                } else if s.file_path_valid {
                    crate::flow_diagnostics::open_existing_file(store, &entry_path(e));
                }
            }
        }
        Command::Copy(what) => copy_items(store, what, entries, &statuses, parser),
        Command::TryCopy => {
            if let Some((_, s)) = first {
                if s.shortened_url {
                    copy_items(store, CopyItem::ShortenedUrl, entries, &statuses, parser);
                } else if s.url {
                    copy_items(store, CopyItem::Url, entries, &statuses, parser);
                } else if s.file_path_valid {
                    copy_items(store, CopyItem::FilePath, entries, &statuses, parser);
                }
            }
        }
        Command::Upload => {
            if let Some((e, _)) = first.filter(|(_, s)| s.file_exists) {
                store.upload_file_path(entry_path(e), store.default_task_settings());
            }
        }
        Command::Download => {
            if let Some((e, _)) = first.filter(|(_, s)| s.file_url) {
                let url = e.url.clone().unwrap_or_default();
                store.download_url_to_screenshots(url);
            }
        }
        Command::EditImage => {
            if let Some((e, _)) = first.filter(|(_, s)| s.image_file) {
                store.open_editor_from_file(&entry_path(e));
            }
        }
        Command::PhotoEditor => {
            let files: Vec<PathBuf> = entries
                .iter()
                .zip(&statuses)
                .filter(|(_, s)| s.image_file)
                .map(|(e, _)| entry_path(e))
                .collect();
            if let Some(path) = files.first() {
                store.open_photo_editor_from_file(path);
            }
        }
        Command::ResizeImage => {
            store.open_tool(ActiveTool::ImageResizer);
        }
        Command::ImageEffects => {
            store.open_tool(ActiveTool::ImageEffects);
        }
        Command::PinToScreen => {
            if let Some(entry) = entries.first() {
                if let Some(ref p) = entry.path {
                    crate::flow_quick_actions::pin_file(store, Path::new(p));
                } else {
                    crate::flow_quick_actions::open_pin_startup(store);
                }
            }
        }
        Command::AnalyzeImage => {
            if let Some(p) = entries.first().and_then(|e| e.path.as_ref()) {
                store
                    .tools
                    .analyze_image_initial_file
                    .set(Some(PathBuf::from(p)));
            }
            store.open_tool(ActiveTool::AnalyzeImage);
        }
        Command::EditVideo => {
            // Every video that is selected goes on one timeline.
            let files: Vec<_> = entries
                .iter()
                .filter_map(|e| e.path.as_ref())
                .map(PathBuf::from)
                .filter(|p| crate::video_editor::is_video(p))
                .collect();
            crate::video_editor::open(store, files);
        }
        Command::EditAudio => {
            if let Some(p) = entries.first().and_then(|e| e.path.as_ref()) {
                crate::audio_editor::open(store, PathBuf::from(p));
            }
        }
        Command::TrimVideo => {
            if let Some(p) = entries.first().and_then(|e| e.path.as_ref()) {
                store
                    .tools
                    .video_trimmer_initial_file
                    .set(Some(PathBuf::from(p)));
            }
            store.open_tool(ActiveTool::VideoTrimmer);
        }
        Command::TrimGif => {
            if let Some(p) = entries.first().and_then(|e| e.path.as_ref()) {
                store
                    .tools
                    .gif_trimmer_initial_file
                    .set(Some(PathBuf::from(p)));
            }
            store.open_tool(ActiveTool::AnimatedGifTrimmer);
        }
        Command::BeautifyImage => {
            let path = entries
                .first()
                .and_then(|e| e.path.as_ref())
                .map(PathBuf::from);
            store.open_editor_beautifier(path);
        }
        Command::DeleteItem => {
            if !ids.is_empty() {
                store.remove_tasks(&ids);
            }
        }
        Command::DeleteFile => {
            if ids.is_empty() {
                return;
            }
            let app_cfg = crate::store_settings::load_app_config();
            if app_cfg.show_file_delete_confirmation && !crate::store_settings::headless() {
                store.delete_confirm_ids.set(ids);
                store.delete_confirm_file.set(None);
                store.delete_confirm_dont_remind.set(false);
                store.delete_confirm_open.set(true);
            } else {
                execute_delete_files(store, &ids);
            }
        }
        Command::DeleteRemotely => {
            let uploaders = crate::uploaders_views::load_uploaders_config();
            if let Some((e, _)) =
                first.filter(|(e, _)| can_delete_remotely(e) && s3_configured(&uploaders))
            {
                let url = e.url.clone().unwrap_or_default();
                if !crate::store_settings::headless() {
                    store.delete_remote_url.set(Some(url));
                    store.delete_remote_confirm_open.set(true);
                } else {
                    store
                        .status_line
                        .set(format!("Remote delete requested: {url}"));
                }
            }
        }
        Command::Shorten(name) | Command::Share(name) => {
            let Some((e, _)) = first.filter(|(_, s)| s.url) else {
                return;
            };
            let url = e
                .shortened_url
                .as_deref()
                .filter(|s| !s.is_empty())
                .or(e.url.as_deref())
                .unwrap_or_default()
                .to_owned();
            let mut task = store.default_task_settings();
            if let Command::Shorten(_) = command {
                task.url_shortener_destination = name.to_owned();
                store.shorten_url_value(url, task);
            } else {
                task.url_sharing_service_destination = name.to_owned();
                store.share_url_value(url, task);
            }
        }
        Command::GoogleLens | Command::BingVisualSearch => {
            let Some((e, _)) = first.filter(|(_, s)| s.url) else {
                return;
            };
            let service = if command == Command::GoogleLens {
                "GoogleImageSearch"
            } else {
                "BingVisualSearch"
            };
            if let Some(link) = sharex_uploaders::services::simple_share_url(
                service,
                e.url.as_deref().unwrap_or_default(),
            ) {
                open_url_safe(&link);
            }
        }
        Command::ShowResponse => {
            if let Some(e) = entries.first() {
                crate::flow_diagnostics::open_entry_response(store, e);
            }
        }
        Command::ClearTasks => store.request_clear_view(),
        Command::SwitchView => store.toggle_view_mode(),
        Command::RunAction(index) => {
            let action = crate::store_settings::load_app_config()
                .default_task_settings
                .external_programs
                .and_then(|list| list.get(index).cloned());
            if let (Some(action), Some(path)) =
                (action, entries.first().and_then(|e| e.path.clone()))
            {
                let name = action.name.clone();
                if !crate::store_settings::headless() {
                    std::thread::spawn(move || {
                        action.run(&path);
                    });
                }
                store.status_line.set(format!("Ran action {name}"));
            }
        }
        Command::ClipboardUpload => {
            store.upload_clipboard_with_task(store.default_task_settings());
        }
        Command::QrCode => {
            if let Some((e, _)) = first.filter(|(_, s)| s.url) {
                let url = e.url.clone().unwrap_or_default();
                store.open_tool(ActiveTool::QrCode);
                store.status_line.set(format!("QR code: {url}"));
            }
        }
        Command::Ocr => {
            if let Some((e, _)) = first.filter(|(_, s)| s.image_file) {
                let path = entry_path(e);
                store.run_ocr_on_file(path);
            }
        }
        Command::CombineImages(orientation) => {
            let files: Vec<PathBuf> = entries
                .iter()
                .zip(&statuses)
                .filter(|(_, s)| s.image_file)
                .map(|(e, _)| entry_path(e))
                .collect();
            if files.len() > 1 {
                store.combine_image_files(files, orientation);
            }
        }
    }
}

fn copy_items(
    store: AppStore,
    what: CopyItem,
    entries: &[CaptureEntry],
    statuses: &[Status],
    parser: &mut NameParser,
) {
    let first = entries.first().zip(statuses.first().copied());
    let entry_path = |e: &CaptureEntry| e.path.as_deref().map(PathBuf::from).unwrap_or_default();
    let texts = |show: fn(&Status) -> bool,
                 value: &mut dyn FnMut(&CaptureEntry) -> String|
     -> Vec<String> {
        entries
            .iter()
            .zip(statuses)
            .filter(|(_, s)| show(s))
            .map(|(e, _)| value(e))
            .collect()
    };
    let mut parsed = |show: fn(&Status) -> bool, format: &str| {
        texts(show, &mut |e| upload_info(parser, format, e))
    };

    let lines = match what {
        CopyItem::Url => texts(|s| s.url, &mut |e| e.url.clone().unwrap_or_default()),
        CopyItem::ShortenedUrl => texts(|s| s.shortened_url, &mut |e| {
            e.shortened_url.clone().unwrap_or_default()
        }),
        CopyItem::ThumbnailUrl => texts(|s| s.thumbnail_url, &mut |e| {
            e.thumbnail_url.clone().unwrap_or_default()
        }),
        CopyItem::DeletionUrl => texts(|s| s.deletion_url, &mut |e| {
            e.deletion_url.clone().unwrap_or_default()
        }),
        CopyItem::HtmlLink => parsed(|s| s.url, pattern::HTML_LINK),
        CopyItem::HtmlImage => parsed(|s| s.image_url, pattern::HTML_IMAGE),
        CopyItem::HtmlLinkedImage => parsed(
            |s| s.image_url && s.thumbnail_url,
            pattern::HTML_LINKED_IMAGE,
        ),
        CopyItem::ForumLink => parsed(|s| s.url, pattern::FORUM_LINK),
        CopyItem::ForumImage => parsed(|s| s.image_url, pattern::FORUM_IMAGE),
        CopyItem::ForumLinkedImage => parsed(
            |s| s.image_url && s.thumbnail_url,
            pattern::FORUM_LINKED_IMAGE,
        ),
        CopyItem::MarkdownLink => parsed(|s| s.url, pattern::MARKDOWN_LINK),
        CopyItem::MarkdownImage => parsed(|s| s.image_url, pattern::MARKDOWN_IMAGE),
        CopyItem::MarkdownLinkedImage => parsed(
            |s| s.image_url && s.thumbnail_url,
            pattern::MARKDOWN_LINKED_IMAGE,
        ),
        CopyItem::FilePath => texts(|s| s.file_path_valid, &mut |e| {
            e.path.clone().unwrap_or_default()
        }),
        CopyItem::FileName => texts(|s| s.file_path_valid, &mut |e| {
            file_stem(e.path.as_deref().unwrap_or_default())
        }),
        CopyItem::FileNameWithExtension => texts(|s| s.file_path_valid, &mut |e| {
            file_name(e.path.as_deref().unwrap_or_default())
        }),
        CopyItem::Folder => texts(|s| s.file_path_valid, &mut |e| {
            entry_path(e)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        }),
        CopyItem::Custom(index) => {
            let format = crate::store_settings::load_app_config()
                .clipboard_content_formats
                .get(index)
                .map(|f| f.format.clone())
                .unwrap_or_default();
            if format.is_empty() {
                return;
            }
            parsed(|s| s.url, &format)
        }
        CopyItem::File => {
            if let Some((e, _)) = first.filter(|(_, s)| s.file_exists)
                && !crate::store_settings::headless()
            {
                let _ = sharex_core::clipboard::copy_file(&entry_path(e));
            }
            store.status_line.set("Copied file to clipboard".to_owned());
            return;
        }
        CopyItem::Image => {
            if let Some((e, _)) = first.filter(|(_, s)| s.image_file)
                && !crate::store_settings::headless()
            {
                let _ = sharex_core::clipboard::copy_image_from_file(&entry_path(e));
            }
            store
                .status_line
                .set("Copied image to clipboard".to_owned());
            return;
        }
        CopyItem::ImageDimensions => {
            if let Some((e, _)) = first.filter(|(_, s)| s.image_file)
                && let Ok((w, h)) = image::image_dimensions(entry_path(e))
                && w > 0
                && h > 0
            {
                let text = format!("{w} x {h}");
                if !crate::store_settings::headless() {
                    let _ = sharex_core::clipboard::copy_text(&text);
                }
                store.status_line.set(format!("Copied dimensions: {text}"));
            }
            return;
        }
        CopyItem::Text => {
            if let Some((e, _)) = first.filter(|(_, s)| s.text_file)
                && !crate::store_settings::headless()
            {
                let _ = sharex_core::clipboard::copy_text_from_file(&entry_path(e));
            }
            store
                .status_line
                .set("Copied text file to clipboard".to_owned());
            return;
        }
        CopyItem::ThumbnailFile | CopyItem::ThumbnailImage => {
            if let Some((e, _)) = first.filter(|(_, s)| s.thumbnail_file_exists)
                && let Some(ref tf) = e.thumbnail_file
                && !crate::store_settings::headless()
            {
                let p = Path::new(tf);
                let _ = if what == CopyItem::ThumbnailFile {
                    sharex_core::clipboard::copy_file(p)
                } else {
                    sharex_core::clipboard::copy_image_from_file(p)
                };
            }
            return;
        }
    };

    if let Some(text) = join_texts(&lines) {
        if !crate::store_settings::headless() {
            let _ = sharex_core::clipboard::copy_text(&text);
        }
        store.status_line.set(format!(
            "Copied: {}",
            text.lines().next().unwrap_or_default()
        ));
    }
}

pub fn execute_delete_files(store: AppStore, ids: &[u64]) {
    let tasks = store.entries.with_untracked(|entries| {
        entries
            .iter()
            .filter(|entry| ids.contains(&entry.id))
            .map(|entry| (entry.id, entry.path.clone()))
            .collect::<Vec<_>>()
    });
    let job = blocking(move || {
        let mut removed = Vec::new();
        let mut failed = Vec::new();
        for (id, path) in tasks {
            if let Some(path) = path
                && Path::new(&path).is_file()
                && let Err(error) = send_to_recycle_bin(Path::new(&path))
            {
                log::warn!("{path} was not deleted: {error}");
                failed.push(path);
            } else {
                removed.push(id);
            }
        }
        (removed, failed)
    });
    store.spawn_history(async move {
        if let Ok((removed, failed)) = job.await {
            store.forget_trashed_tasks(&removed);
            if !failed.is_empty() {
                store.status_line.set(format!(
                    "{} {}",
                    tr(m::MainWindow_DeleteFilesNotTrashed),
                    failed.join(", ")
                ));
            }
        }
    });
}

/// Deletes a file from the toast (`ConfirmFileDelete`): asked first while the setting is on.
pub(crate) fn request_delete_file(store: AppStore, path: PathBuf) {
    if crate::store_settings::load_app_config().show_file_delete_confirmation
        && !crate::store_settings::headless()
    {
        store.delete_confirm_ids.set(Vec::new());
        store.delete_confirm_file.set(Some(path));
        store.delete_confirm_dont_remind.set(false);
        store.delete_confirm_open.set(true);
    } else {
        delete_file(store, path);
    }
}

/// Sends a file to the Recycle Bin or the trash, and its task rows with it.
pub(crate) fn delete_file(store: AppStore, path: PathBuf) {
    let text = path.to_string_lossy().into_owned();
    let ids = store.entries.with_untracked(|entries| {
        entries
            .iter()
            .filter(|e| e.path.as_deref() == Some(text.as_str()))
            .map(|e| e.id)
            .collect::<Vec<_>>()
    });
    if !ids.is_empty() {
        execute_delete_files(store, &ids);
        return;
    }
    let job = blocking(move || {
        !path.is_file()
            || send_to_recycle_bin(&path)
                .inspect_err(|e| log::warn!("{} was not deleted: {e}", path.display()))
                .is_ok()
    });
    store.spawn_history(async move {
        if !matches!(job.await, Ok(true)) {
            store.status_line.set(format!(
                "{} {text}",
                tr(m::MainWindow_DeleteFilesNotTrashed)
            ));
        }
    });
}

pub fn send_to_recycle_bin(path: &Path) -> std::io::Result<()> {
    let path = std::path::absolute(path)?;
    #[cfg(target_os = "macos")]
    {
        let Some(text) = path.to_str() else {
            return Err(std::io::Error::other("non-UTF-8 path"));
        };
        let script = "function run(argv) { ObjC.import('Foundation'); \
                      return $.NSFileManager.defaultManager.trashItemAtURLResultingItemURLError($.NSURL.fileURLWithPath(argv[0]), null, null); }";
        let out = std::process::Command::new("osascript")
            .args(["-l", "JavaScript", "-e", script])
            .arg(text)
            .output()?;
        if out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "true" {
            Ok(())
        } else {
            Err(std::io::Error::other("trash refused file"))
        }
    }
    #[cfg(target_os = "linux")]
    {
        let out = std::process::Command::new("gio")
            .arg("trash")
            .arg(&path)
            .output()?;
        if out.status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(format!(
                "gio trash: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )))
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::{
            FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT, FOF_WANTNUKEWARNING,
            SHFILEOPSTRUCTW, SHFileOperationW,
        };
        // A list of paths, each ended by a null, and the list by another one.
        let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
        from.extend([0, 0]);
        // `FOF_WANTNUKEWARNING`: the shell asks before it deletes for good a file the bin cannot take.
        let mut op = SHFILEOPSTRUCTW {
            wFunc: FO_DELETE,
            pFrom: from.as_ptr(),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_WANTNUKEWARNING) as u16,
            ..Default::default()
        };
        // SAFETY: `op` is fully initialised and `from` outlives the call.
        let result = unsafe { SHFileOperationW(&mut op) };
        if result == 0 && op.fAnyOperationsAborted == 0 {
            Ok(())
        } else {
            Err(std::io::Error::other(format!(
                "SHFileOperationW returned {result:#x}"
            )))
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        Err(std::io::Error::other(format!(
            "no trash for {}",
            path.display()
        )))
    }
}

pub fn open_url_safe(url: &str) {
    if !crate::store_settings::headless() {
        sharex_core::shell::open_url(url);
    }
}

fn open_path_safe(path: &Path) {
    if !crate::store_settings::headless() {
        sharex_core::shell::open_path(path);
    }
}

fn show_in_explorer_safe(path: &Path) {
    if !crate::store_settings::headless() {
        sharex_core::shell::show_in_explorer(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry() -> CaptureEntry {
        CaptureEntry {
            id: 1,
            label: "shot.png".to_owned(),
            dimensions: "800×600".to_owned(),
            status: "Done".to_owned(),
            task_status: TaskStatus::Completed,
            path: Some("/tmp/shot.png".to_owned()),
            url: Some("https://i.example/shot.png".to_owned()),
            shortened_url: Some("https://s.example/1".to_owned()),
            thumbnail_url: Some("https://i.example/shot_t.png".to_owned()),
            deletion_url: Some("https://i.example/del/1".to_owned()),
            thumbnail_file: Some("/tmp/shot_t.png".to_owned()),
            error: None,
            host: "Amazon S3".to_owned(),
            data_kind: sharex_uploaders::DataKind::Image,
            started: chrono::Local::now(),
            progress: None,
            upload_cancel: None,
            downloading: false,
            upload_result: Some(sharex_uploaders::UploadResult {
                response: "{\"ok\":true}".to_owned(),
                ..Default::default()
            }),
            image_preview: None,
        }
    }

    #[test]
    fn task_menu_exposes_all_expected_entries_and_submenus() {
        let s = Status {
            url: true,
            shortened_url: true,
            thumbnail_url: true,
            deletion_url: true,
            file_url: true,
            image_url: true,
            file_path_valid: true,
            file_exists: true,
            thumbnail_file_exists: true,
            image_file: true,
            video_file: true,
            audio_file: true,
            text_file: true,
            gif_file: true,
            working: false,
            error: true,
            response: true,
        };
        let formats = vec!["Custom format".to_owned()];
        let actions = vec![(0, "Open in GIMP".to_owned())];
        let nodes = task_menu(&MenuInput {
            selected: &[s, s],
            list_view: true,
            task_count: 2,
            disable_upload: false,
            clipboard_formats: &formats,
            external_actions: &actions,
            remote_delete: false,
        });
        let dump = format!("{nodes:?}");
        for expected in [
            tr(m::MainWindow_ShowErrors),
            tr(m::MainWindow_Open),
            tr(m::MainWindow_Copy),
            tr(m::MainWindow_UploadSelectedFile),
            tr(m::MainWindow_DownloadSelectedUrl),
            tr(m::MainWindow_EditImage),
            tr(m::MainWindow_EditImageInPhotoEditor),
            tr(m::MainWindow_ResizeImage),
            tr(sharex_l10n::video_editor::EditVideo),
            tr(sharex_l10n::audio_editor::EditAudio),
            tr(m::MainWindow_TrimVideo),
            tr(m::MainWindow_TrimAnimatedGif),
            tr(m::MainWindow_BeautifyImage),
            tr(m::MainWindow_AddImageEffects),
            tr(m::MainWindow_PinToScreen),
            tr(m::MainWindow_RunAction),
            tr(m::MainWindow_DeleteSelectedItem),
            tr(m::MainWindow_DeleteSelectedFile),
            tr(m::MainWindow_ShortenSelectedUrl),
            tr(m::MainWindow_ShareSelectedUrl),
            tr(m::MainWindow_AnalyzeImage),
            tr(m::MainWindow_SearchWithGoogleLens),
            tr(m::MainWindow_SearchWithBingVisualSearch),
            tr(m::MainWindow_ShowQRCode),
            tr(m::MainWindow_OCRImage),
            tr(m::MainWindow_CombineImagesDialog),
            tr(m::MainWindow_ShowResponse),
            tr(m::MainWindow_ClearTaskList),
            tr(m::MainWindow_SwitchToThumbnailView),
            tr(m::MainWindow_HtmlLinkedImage),
            tr(m::MainWindow_ForumLinkedImage),
            tr(m::MainWindow_MarkdownLinkedImage),
            tr(m::MainWindow_FileNameWithExtension),
            tr(m::MainWindow_Horizontally),
            tr(m::MainWindow_Vertically),
        ] {
            assert!(dump.contains(expected), "missing {expected:?} in task menu");
        }
    }

    #[test]
    fn working_tasks_show_stop_upload_and_hide_idle_actions() {
        let s = Status {
            working: true,
            url: true,
            ..Default::default()
        };
        let nodes = task_menu(&MenuInput {
            selected: &[s],
            list_view: false,
            task_count: 1,
            disable_upload: false,
            clipboard_formats: &[],
            external_actions: &[],
            remote_delete: false,
        });
        let dump = format!("{nodes:?}");
        assert!(dump.contains(tr(m::MainWindow_StopUpload)));
        assert!(dump.contains(tr(m::MainWindow_ClearThumbnailView)));
        assert!(dump.contains(tr(m::MainWindow_SwitchToListView)));
        assert!(!dump.contains(tr(m::MainWindow_DeleteSelectedItem)));
    }

    #[test]
    fn shortcuts_and_upload_info_formatting_match_gpui() {
        assert_eq!(
            shortcut("c", true, true, false),
            Some(Command::Copy(CopyItem::FilePath))
        );
        assert_eq!(
            shortcut("c", false, true, false),
            Some(Command::Copy(CopyItem::File))
        );
        assert_eq!(
            shortcut("c", false, false, true),
            Some(Command::Copy(CopyItem::Image))
        );
        assert_eq!(
            shortcut("v", true, false, false),
            Some(Command::ClipboardUpload)
        );
        assert_eq!(shortcut("u", true, false, false), Some(Command::Upload));
        assert_eq!(shortcut("d", true, false, false), Some(Command::Download));
        assert_eq!(shortcut("e", true, false, false), Some(Command::EditImage));
        assert_eq!(
            shortcut("p", true, false, false),
            Some(Command::PinToScreen)
        );
        assert_eq!(
            shortcut("delete", false, true, false),
            Some(Command::DeleteFile)
        );

        let entry = sample_entry();
        let mut parser = NameParser::new(NameParserType::Default);
        assert_eq!(
            upload_info(&mut parser, pattern::MARKDOWN_LINK, &entry),
            "[https://i.example/shot.png](https://i.example/shot.png)"
        );
        assert_eq!(
            upload_info(&mut parser, pattern::HTML_LINKED_IMAGE, &entry),
            "<a href=\"https://i.example/shot.png\"><img src=\"https://i.example/shot_t.png\"></a>"
        );
        assert_eq!(file_delete_answer(true, true), (true, true));
        assert_eq!(file_delete_answer(false, true), (false, false));
        assert_eq!(
            route_key("escape", false, false, false, true, false),
            KeyRoute::CloseMenu
        );
        assert_eq!(
            route_key("escape", false, false, false, false, false),
            KeyRoute::CloseWindow
        );
        assert_eq!(
            route_key("u", true, false, false, false, true),
            KeyRoute::Ignore
        );
    }
}
