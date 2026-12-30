//! The toast (`NotificationWindow`): the small card in the corner of the screen after a task, ported from
//! ShareX-GPUI's `notification.rs`. It follows the task's notification settings (corner, monitor, size, time, fade,
//! click actions and hover buttons), and never takes the keyboard focus.
//!
//! Windows and macOS show it as a small transparent window. Wayland does not let an application place a window, so
//! there it is a click-through layer over the monitor with the card in its corner. Where neither works (X11, GNOME)
//! the desktop's own notification service shows it, without the preview, the buttons and the click actions.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use image::RgbaImage;
use nsh_base::button;
use nsh_core::{
    LineHeight, ResizeMode,
    desktop::{
        Display, WindowAttributes, WindowFrameStyle, WindowKind, WindowLevel, WindowMode,
        WindowPointerEvents, WindowPosition, Workspaces,
    },
    element::{
        ImageSrc,
        desktop::{displays, window as app_window},
        image as nsh_image,
    },
    geometry::{point, px, size},
    prelude::*,
};
use sharex_core::{
    AfterCaptureTasks, ContentAlignment, ToastClickAction, ToastWindowMonitor,
    name_parser::{NameParser, NameParserType},
    settings::task::{NotificationActionButton, TaskSettingsGeneral},
    text::enum_description,
};
use sharex_icons::app as i;
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{Rgba8Ext, icon, styled_tooltip};
use sharex_theme::Rgba8;

use crate::{
    capture_service,
    store::{AppStore, CaptureEntry},
    store_settings::headless,
};

/// Room for the card's shadow around it.
const SHADOW_MARGIN: f32 = 14.0;
/// The card's distance from the edge of the work area, in device pixels.
const SCREEN_OFFSET: f32 = 5.0;
const ICON_BOX: f32 = 34.0;
const ICON_GAP: f32 = 12.0;
const TEXT_MARGIN_X: f32 = 18.0;
const TEXT_MARGIN_TOP: f32 = 16.0;
const LINE_HEIGHT: f32 = 19.0;
const TITLE_BODY_GAP: f32 = 3.0;
const BODY_MAX_LINES: u32 = 6;
const MIN_TEXT_WIDTH: f32 = 240.0;
const MAX_TEXT_WIDTH: f32 = 520.0;
const HOVER_TICK: Duration = Duration::from_millis(40);
const FADE_TICK: Duration = Duration::from_millis(16);
/// A press this soon after the card appears was meant for what was there before it.
const PRESS_GUARD: Duration = Duration::from_millis(150);
/// Time for the screen to drop a closed toast before a capture.
pub(crate) const NOTIFICATION_GONE: Duration = Duration::from_millis(50);

const CARD_BG: Rgba8 = Rgba8::rgb(0x323232);
const TEXT_COLOR: Rgba8 = Rgba8::rgb(0xD2D2D2);
const TITLE_COLOR: Rgba8 = Rgba8::rgb(0xF0F0F0);
const WHITE: Rgba8 = Rgba8::rgb(0xFFFFFF);
const fn argb(alpha: u8, rgb: u32) -> Rgba8 {
    let c = Rgba8::rgb(rgb);
    Rgba8 {
        r: c.r,
        g: c.g,
        b: c.b,
        a: alpha,
    }
}
const PANEL_BG: Rgba8 = argb(0xC0, 0x1B1B1B);
const BUTTON_BG: Rgba8 = argb(0xCC, 0x383838);
const BUTTON_BORDER: Rgba8 = argb(0x33, 0xFFFFFF);
const BUTTON_ICON: Rgba8 = argb(0xF2, 0xFFFFFF);
const CAPTION_TEXT: Rgba8 = argb(0xD9, 0xFFFFFF);
const SHADOW: Rgba8 = argb(0x80, 0x000000);

/// Where, how large and how long: the task's notification settings.
#[derive(Clone, Debug, PartialEq)]
pub struct ToastStyle {
    pub duration_ms: u32,
    pub fade_ms: u32,
    pub placement: ContentAlignment,
    pub monitor: ToastWindowMonitor,
    pub monitor_device_name: String,
    pub size: (i32, i32),
    pub button_size: f32,
}

impl ToastStyle {
    pub fn from_general(g: &TaskSettingsGeneral) -> Self {
        Self {
            duration_ms: seconds_to_ms(g.toast_window_duration),
            fade_ms: seconds_to_ms(g.toast_window_fade_duration),
            placement: g.toast_window_placement,
            monitor: g.toast_window_monitor,
            monitor_device_name: g.toast_window_monitor_device_name.clone(),
            size: (g.toast_window_size.width, g.toast_window_size.height),
            button_size: g.toast_window_button_size.clamp(16, 128) as f32,
        }
    }

    /// `IsValid`: something to show, for some time.
    pub fn is_valid(&self) -> bool {
        (self.duration_ms > 0 || self.fade_ms > 0) && self.size.0 > 0 && self.size.1 > 0
    }
}

fn seconds_to_ms(seconds: f32) -> u32 {
    (seconds.max(0.0) * 1000.0) as u32
}

#[derive(Clone)]
pub struct ToastSession {
    pub title: String,
    pub text: String,
    pub url: Option<String>,
    pub file_path: Option<PathBuf>,
    /// The picture to show and the size it stands for (the picture itself may be a smaller copy).
    pub preview: Option<(ImageSrc, u32, u32)>,
    /// An image that has no file, such as one only copied to the clipboard.
    pub image: Option<Arc<RgbaImage>>,
    pub is_error: bool,
    pub left_click: ToastClickAction,
    pub right_click: ToastClickAction,
    pub middle_click: ToastClickAction,
    pub buttons: Vec<NotificationActionButton>,
    pub style: ToastStyle,
}

impl ToastSession {
    /// A tip: text only, closed by any click.
    fn tip(general: &TaskSettingsGeneral, title: String, text: String) -> Self {
        Self {
            title,
            text,
            url: None,
            file_path: None,
            preview: None,
            image: None,
            is_error: false,
            left_click: ToastClickAction::CloseNotification,
            right_click: ToastClickAction::CloseNotification,
            middle_click: ToastClickAction::CloseNotification,
            buttons: Vec::new(),
            style: ToastStyle::from_general(general),
        }
    }

    /// A finished task's toast: the task's click actions and buttons too.
    fn task(general: &TaskSettingsGeneral, title: String, text: String) -> Self {
        Self {
            left_click: general.toast_window_left_click_action,
            right_click: general.toast_window_right_click_action,
            middle_click: general.toast_window_middle_click_action,
            buttons: with_copy_path(general.toast_window_buttons.clone()),
            ..Self::tip(general, title, text)
        }
    }

    fn file(&self) -> Option<&Path> {
        self.file_path
            .as_deref()
            .filter(|p| !p.as_os_str().is_empty())
    }

    fn url(&self) -> Option<&str> {
        self.url.as_deref().filter(|u| !u.trim().is_empty())
    }

    fn memory_image(&self) -> Option<&Arc<RgbaImage>> {
        if self.file().is_some() {
            None
        } else {
            self.image.as_ref()
        }
    }

    /// The hover buttons that have something to act on, in their order.
    fn visible_buttons(&self) -> Vec<NotificationActionButton> {
        self.buttons
            .iter()
            .filter(|b| can_execute(b.action, self))
            .cloned()
            .collect()
    }
}

/// The task's buttons plus the toast's own "Copy file path", after "Copy image" when that is there. A list that has the
/// button already, or an empty one (no toolbar at all), stays as it is.
fn with_copy_path(mut buttons: Vec<NotificationActionButton>) -> Vec<NotificationActionButton> {
    let place = |action| buttons.iter().position(|b| b.action == action);
    if !buttons.is_empty() && place(ToastClickAction::CopyFilePath).is_none() {
        let at = place(ToastClickAction::CopyImageToClipboard).map_or(buttons.len(), |n| n + 1);
        buttons.insert(
            at,
            NotificationActionButton {
                action: ToastClickAction::CopyFilePath,
                ..Default::default()
            },
        );
    }
    buttons
}

/// `CanExecute`: whether an action has something to act on.
fn can_execute(action: ToastClickAction, session: &ToastSession) -> bool {
    let file = session.file();
    let in_memory = session.memory_image().is_some();
    match action {
        ToastClickAction::AnnotateImage
        | ToastClickAction::CopyImageToClipboard
        | ToastClickAction::PinToScreen => {
            in_memory || file.is_some_and(sharex_core::files::is_image_file)
        }
        ToastClickAction::Upload => in_memory || file.is_some(),
        ToastClickAction::CopyFile
        | ToastClickAction::OpenFile
        | ToastClickAction::OpenFolder
        | ToastClickAction::DeleteFile => file.is_some(),
        // A path is only worth copying while something is there.
        ToastClickAction::CopyFilePath => file.is_some_and(Path::exists),
        ToastClickAction::CopyUrl | ToastClickAction::OpenUrl => {
            file.is_some() || session.url().is_some()
        }
        ToastClickAction::CloseNotification => true,
    }
}

/// `NotificationActionButton.GetDefaultIcon`.
pub(crate) fn default_icon(action: ToastClickAction) -> &'static str {
    match action {
        ToastClickAction::AnnotateImage => i::ANNOTATE,
        ToastClickAction::CopyImageToClipboard => i::COPY,
        ToastClickAction::CopyFile => i::FILES,
        ToastClickAction::CopyFilePath => i::CLIPBOARD,
        ToastClickAction::CopyUrl => i::LINK,
        ToastClickAction::OpenFile | ToastClickAction::OpenUrl => i::EXTERNAL_LINK,
        ToastClickAction::OpenFolder => i::FOLDER_OPEN,
        ToastClickAction::Upload => i::UPLOAD,
        ToastClickAction::PinToScreen => i::PIN,
        ToastClickAction::DeleteFile => i::TRASH,
        ToastClickAction::CloseNotification => i::CLOSE,
    }
}

/// A button's icon: a saved icon that is not an icon key, such as one from an older version, falls back to the default.
fn button_icon(b: &NotificationActionButton) -> &'static str {
    match b.icon.as_deref().filter(|key| sharex_icons::exists(key)) {
        Some(key) => intern_icon_key(key),
        None => default_icon(b.action),
    }
}

/// Icon keys are `'static`; a saved key is kept once for the life of the app (there are only so many icons).
fn intern_icon_key(key: &str) -> &'static str {
    static KEYS: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = keys.iter().find(|k| **k == key) {
        return k;
    }
    let k: &'static str = Box::leak(key.to_string().into_boxed_str());
    keys.push(k);
    k
}

fn button_label(b: &NotificationActionButton) -> String {
    match b.label.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        Some(label) => label.to_owned(),
        None => enum_description("ToastClickAction", b.action.name()).to_owned(),
    }
}

/// The preview size: the image scaled down, never up, to fit `max` (`LoadPreview`).
fn preview_size(image: (u32, u32), max: (i32, i32)) -> (f32, f32) {
    let (w, h) = (image.0.max(1) as f32, image.1.max(1) as f32);
    let (mw, mh) = (max.0.max(1) as f32, max.1.max(1) as f32);
    let scale = (mw / w).min(mh / h).min(1.0);
    ((w * scale).round().max(1.0), (h * scale).round().max(1.0))
}

fn text_card_width(size_width: i32) -> f32 {
    (size_width as f32).clamp(MIN_TEXT_WIDTH, MAX_TEXT_WIDTH)
}

/// The most height the text column may take.
fn text_max_height(size_height: i32) -> f32 {
    (size_height as f32).max(96.0)
}

/// The space under the text: room for the hover buttons, or the plain margin without them.
fn text_bottom_margin(buttons: Option<f32>) -> f32 {
    buttons.map_or(TEXT_MARGIN_TOP, |b| b + 20.0)
}

/// The tallest a text card can get. The card itself grows with its text.
fn text_card_max_height(size_height: i32, buttons: Option<f32>) -> f32 {
    let text = LINE_HEIGHT + TITLE_BODY_GAP + BODY_MAX_LINES as f32 * LINE_HEIGHT;
    2.0 + TEXT_MARGIN_TOP + text.min(text_max_height(size_height)) + text_bottom_margin(buttons)
}

/// Where the window goes in a work area (x, y, width, height). `inset` is the card's distance from the edge; the
/// shadow margin lies outside the card, so it is taken off.
fn window_origin(
    placement: ContentAlignment,
    area: (f32, f32, f32, f32),
    window: (f32, f32),
    inset: f32,
    margin: f32,
) -> (f32, f32) {
    let offset = inset.max(0.0) - margin;
    let (ax, ay, aw, ah) = area;
    let x = match horizontal(placement) {
        Edge::Start => ax + offset,
        Edge::Center => ax + ((aw - window.0) / 2.0).floor(),
        Edge::End => ax + aw - window.0 - offset,
    };
    let y = match vertical(placement) {
        Edge::Start => ay + offset,
        Edge::Center => ay + ((ah - window.1) / 2.0).floor(),
        Edge::End => ay + ah - window.1 - offset,
    };
    (x, y)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    Start,
    Center,
    End,
}

fn horizontal(placement: ContentAlignment) -> Edge {
    use ContentAlignment::*;
    match placement {
        TopLeft | MiddleLeft | BottomLeft => Edge::Start,
        TopCenter | MiddleCenter | BottomCenter => Edge::Center,
        TopRight | MiddleRight | BottomRight => Edge::End,
    }
}

fn vertical(placement: ContentAlignment) -> Edge {
    use ContentAlignment::*;
    match placement {
        TopLeft | TopCenter | TopRight => Edge::Start,
        MiddleLeft | MiddleCenter | MiddleRight => Edge::Center,
        BottomLeft | BottomCenter | BottomRight => Edge::End,
    }
}

/// The fade's opacity after `elapsed` of `fade`, or `None` once it has faded out (`OnFadeTick`).
fn fade_opacity(elapsed: Duration, fade_ms: u32) -> Option<f32> {
    if fade_ms == 0 {
        return None;
    }
    let progress = elapsed.as_secs_f32() * 1000.0 / fade_ms as f32;
    (progress < 1.0).then_some(1.0 - progress)
}

/// The duration, the hover state and the fade of a toast, apart from its window. The duration keeps running under the
/// pointer; the fade does not, and starts over whenever the pointer leaves the card.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ToastClock {
    duration: Duration,
    fade_ms: u32,
    shown: Instant,
    fade_started: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ClockStep {
    /// It shows at this opacity; the next step is due after `next`.
    Show {
        opacity: f32,
        next: Duration,
    },
    Close,
}

impl ToastClock {
    fn new(duration_ms: u32, fade_ms: u32, now: Instant) -> Self {
        Self {
            duration: Duration::from_millis(u64::from(duration_ms)),
            fade_ms,
            shown: now,
            fade_started: None,
        }
    }

    fn step(&mut self, now: Instant, hovered: bool) -> ClockStep {
        let left = self
            .duration
            .saturating_sub(now.saturating_duration_since(self.shown));
        if !left.is_zero() || hovered {
            self.fade_started = None;
            return ClockStep::Show {
                opacity: 1.0,
                next: left.max(HOVER_TICK),
            };
        }
        let started = *self.fade_started.get_or_insert(now);
        match fade_opacity(now.saturating_duration_since(started), self.fade_ms) {
            Some(opacity) => ClockStep::Show {
                opacity,
                next: FADE_TICK,
            },
            None => ClockStep::Close,
        }
    }
}

/// A monitor a toast can go on: its name, whether it is the primary one, whether the pointer is on it.
#[derive(Clone, Debug, PartialEq)]
struct MonitorChoice {
    name: String,
    primary: bool,
    has_cursor: bool,
}

/// `GetTargetScreen`: the monitor under the pointer, the primary one, or one by name. A specific monitor that is no
/// longer connected falls back to the primary monitor.
fn target_monitor(
    monitors: &[MonitorChoice],
    monitor: ToastWindowMonitor,
    device_name: &str,
) -> Option<usize> {
    let primary = monitors
        .iter()
        .position(|m| m.primary)
        .or((!monitors.is_empty()).then_some(0));
    let chosen = match monitor {
        ToastWindowMonitor::SpecificMonitor if !device_name.is_empty() => monitors
            .iter()
            .position(|m| m.name.eq_ignore_ascii_case(device_name)),
        ToastWindowMonitor::ActiveMonitor => monitors.iter().position(|m| m.has_cursor),
        _ => None,
    };
    chosen.or(primary)
}

/// How a toast is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToastPresentation {
    /// A small window of its own (Windows, macOS).
    Window,
    /// The card on a click-through layer over the monitor (Wayland).
    Layer,
    /// The desktop's notification service.
    Desktop,
}

/// `overlay` and `notifications` are the first backends the session plan gives; `forced` is whether
/// `SHAREX_BACKEND_NOTIFICATIONS` chose the second one.
fn toast_presentation(
    os: &str,
    overlay: Option<sharex_session::Backend>,
    notifications: Option<sharex_session::Backend>,
    forced: bool,
) -> ToastPresentation {
    use sharex_session::Backend;
    if os != "linux" {
        return ToastPresentation::Window;
    }
    let desktop = notifications == Some(Backend::FreedesktopNotifications);
    match (overlay == Some(Backend::LayerShell), desktop) {
        (_, true) if forced => ToastPresentation::Desktop,
        (true, _) => ToastPresentation::Layer,
        (false, true) => ToastPresentation::Desktop,
        (false, false) => ToastPresentation::Window,
    }
}

/// The presentation the session and the environment give, decided once.
fn presentation() -> ToastPresentation {
    use sharex_session::Feature;
    static BASE: std::sync::OnceLock<ToastPresentation> = std::sync::OnceLock::new();
    *BASE.get_or_init(|| {
        let os = std::env::consts::OS;
        if os != "linux" {
            return ToastPresentation::Window;
        }
        let overrides = sharex_session::Overrides::from_process();
        let plan = sharex_session::plan(&sharex_session::SessionProfile::detect(), &overrides);
        let forced = overrides.forced.contains_key(&Feature::Notifications)
            && plan.get(Feature::Notifications).len() == 1;
        let presentation = toast_presentation(
            os,
            plan.get(Feature::Overlay).first().copied(),
            plan.get(Feature::Notifications).first().copied(),
            forced,
        );
        log::info!("notifications: {presentation:?}");
        presentation
    })
}

// ---------------------------------------------------------------------------------------------------------------
// What the tasks show

/// "ShareX - " and a title, as ShareX titles its notifications.
fn sharex_title(title: &str) -> String {
    format!("ShareX - {title}")
}

/// `DisableNotificationsOnFullscreen`: a finished or failed task says nothing while a full screen application is in
/// front.
fn task_toast_allowed(general: &TaskSettingsGeneral) -> bool {
    general.show_toast_notification_after_task_completed
        && !(general.disable_notifications_on_fullscreen
            && !headless()
            && sharex_tools::inspect_window::is_active_window_fullscreen())
}

/// The completed toast body: `BalloonTipContentFormat` expanded with the upload-info variables, falling back to
/// the result link, the file path or the label when the format is empty or expands to nothing.
fn completed_toast_body(content_format: &str, entry: &CaptureEntry, has_picture: bool) -> String {
    if !content_format.is_empty() {
        let mut parser = NameParser::new(NameParserType::Default);
        let expanded = crate::main_task_menu::upload_info(&mut parser, content_format, entry);
        if !expanded.is_empty() {
            return expanded;
        }
    }
    entry
        .shortened_url
        .clone()
        .filter(|url| !url.is_empty())
        .or_else(|| entry.url.clone().filter(|url| !url.is_empty()))
        .or_else(|| entry.path.clone())
        .unwrap_or_else(|| {
            if has_picture {
                String::new()
            } else {
                entry.label.clone()
            }
        })
}

/// A finished task: its URL or its file, the picture, and the task's click actions and buttons. `image` is the
/// captured picture when it was not saved to a file.
pub fn show_task_completed_toast(
    store: AppStore,
    general: &TaskSettingsGeneral,
    content_format: &str,
    entry: &CaptureEntry,
    image: Option<Arc<RgbaImage>>,
) {
    if !task_toast_allowed(general) {
        return;
    }
    let url = entry.shortened_url.clone().or_else(|| entry.url.clone());
    let has_picture = image.is_some() || entry.image_preview.is_some();
    let body = completed_toast_body(content_format, entry, has_picture);
    if body.is_empty() && !has_picture {
        return;
    }
    show_toast_session(
        store,
        ToastSession {
            url,
            // The task may have deleted the file after the upload; then no file action has anything to act on.
            file_path: entry
                .path
                .as_deref()
                .map(PathBuf::from)
                .filter(|p| p.is_file()),
            preview: entry.image_preview.clone(),
            image,
            ..ToastSession::task(
                general,
                sharex_title(tr(
                    m::TaskManager_task_UploadCompleted_ShareX___Task_completed,
                )),
                body,
            )
        },
    );
}

/// A file made without a task row, such as a screen recording.
pub fn show_file_completed_toast(
    store: AppStore,
    general: &TaskSettingsGeneral,
    title: &str,
    path: PathBuf,
) {
    if task_toast_allowed(general) {
        let text = path.display().to_string();
        show_toast_session(
            store,
            ToastSession {
                file_path: Some(path),
                ..ToastSession::task(general, sharex_title(title), text)
            },
        );
    }
}

/// A task's tip: a short "ShareX" toast, shown only when the task shows notifications.
pub fn show_task_tip(store: AppStore, general: &TaskSettingsGeneral, text: &str) {
    if general.show_toast_notification_after_task_completed {
        show_toast_session(
            store,
            ToastSession::tip(general, "ShareX".to_owned(), text.to_owned()),
        );
    }
}

/// A task that failed: its first error, for five seconds.
pub fn show_task_error_toast(store: AppStore, general: &TaskSettingsGeneral, error: &str) {
    if error.is_empty() || !task_toast_allowed(general) {
        return;
    }
    let mut session = ToastSession::tip(
        general,
        sharex_title(tr(m::TaskManager_task_UploadCompleted_Error)),
        error.to_owned(),
    );
    session.is_error = true;
    session.style.duration_ms = 5000;
    show_toast_session(store, session);
}

/// Shows a toast in place of the one on screen. A picture that only exists as a file or a full-size capture is made
/// small in the background first; a newer toast, or [`close_before_capture`], in the meantime wins.
fn show_toast_session(store: AppStore, session: ToastSession) {
    if !session.style.is_valid() {
        return;
    }
    let flow = store.flow;
    let generation = flow.toast_gen.get_untracked().wrapping_add(1);
    flow.toast_gen.set(generation);
    if headless() {
        present(store, session);
        return;
    }
    if presentation() == ToastPresentation::Desktop {
        send_desktop_notification(&session);
        return;
    }
    let file = session
        .file()
        .filter(|p| sharex_core::files::is_image_file(p))
        .map(Path::to_path_buf);
    if session.preview.is_some() || (session.image.is_none() && file.is_none()) {
        present(store, session);
        return;
    }
    let image = session.image.clone();
    // Twice the size it shows at, for displays with a high scale.
    let max = (
        session.style.size.0 as u32 * 2,
        session.style.size.1 as u32 * 2,
    );
    let job = blocking(move || {
        let picture = match (&image, &file) {
            (Some(image), _) => Arc::clone(image),
            (None, Some(path)) => match capture_service::load_rgba_image(path) {
                Ok(image) => Arc::new(image),
                Err(error) => {
                    log::warn!("notification preview failed: {error:#}");
                    return None;
                }
            },
            (None, None) => return None,
        };
        let (w, h) = picture.dimensions();
        let scale = (max.0 as f32 / w.max(1) as f32).min(max.1 as f32 / h.max(1) as f32);
        let small = if scale < 1.0 {
            let fit = |v: u32| ((v as f32 * scale).round() as u32).max(1);
            image::imageops::thumbnail(&*picture, fit(w), fit(h))
        } else {
            (*picture).clone()
        };
        Some((small, w, h))
    });
    store.spawn_on_app_owner(async move {
        let small = job.await.ok().flatten();
        if flow.toast_gen.get_untracked() != generation {
            return;
        }
        let mut session = session;
        session.preview = small.map(|(img, w, h)| {
            (
                ImageSrc::rgba(img.width(), img.height(), img.into_raw()),
                w,
                h,
            )
        });
        present(store, session);
    });
}

fn present(store: AppStore, session: ToastSession) {
    let flow = store.flow;
    flow.toast_hovered.set(false);
    flow.toast_slot.set(Some(session));
    flow.toast_rev.update(|n| *n += 1);
    flow.toast_open.set(true);
}

/// Closes the toast before a capture, when the task hides it (`ToastWindowAutoHide`). Returns whether one was on
/// screen, so the capture can give the screen [`NOTIFICATION_GONE`] to drop it.
pub(crate) fn close_before_capture(store: AppStore, general: &TaskSettingsGeneral) -> bool {
    if !general.toast_window_auto_hide {
        return false;
    }
    let open = store.flow.toast_open.get_untracked();
    store.flow.close_toast();
    open && !headless()
}

/// The desktop's own notification, with the saved picture as its icon.
fn send_desktop_notification(session: &ToastSession) {
    let mut command = std::process::Command::new("notify-send");
    command.args(["--app-name", "ShareX"]);
    if let Some(path) = session
        .file()
        .filter(|p| sharex_core::files::is_image_file(p))
    {
        command.arg("--icon").arg(path);
    }
    command.arg("--").arg(&session.title).arg(&session.text);
    drop(blocking(move || match command.status() {
        Ok(status) if status.success() => {}
        Ok(status) => log::warn!("notify-send ended with {status}"),
        Err(error) => log::warn!("notify-send could not start: {error}"),
    }));
}

// ---------------------------------------------------------------------------------------------------------------
// Running actions

/// `ExecuteAction`: runs a click or button action. An action with nothing to act on does nothing.
fn run_action(store: AppStore, action: ToastClickAction, session: &ToastSession) {
    if action == ToastClickAction::CloseNotification || !can_execute(action, session) {
        return;
    }
    let file = session.file().map(Path::to_path_buf);
    let in_memory = session.memory_image().cloned();
    let report = |result: anyhow::Result<()>| {
        if let Err(error) = result {
            log::warn!("notification action {} failed: {error:#}", action.name());
            store.status_line.set(error.to_string());
        }
    };
    match (action, in_memory, file) {
        (ToastClickAction::AnnotateImage, Some(image), _) => {
            store.open_editor_with_image((*image).clone())
        }
        (ToastClickAction::AnnotateImage, None, Some(path)) => store.open_editor_from_file(&path),
        (ToastClickAction::PinToScreen, Some(image), _) => {
            crate::flow_quick_actions::pin_image(store, (*image).clone())
        }
        (ToastClickAction::PinToScreen, None, Some(path)) => {
            crate::flow_quick_actions::pin_file(store, &path)
        }
        (ToastClickAction::Upload, Some(image), _) => {
            let mut task = store.default_task_settings();
            task.after_capture_job = AfterCaptureTasks::UploadImageToHost;
            store.record_captured_image_with_task((*image).clone(), "Toast", task, false);
        }
        (ToastClickAction::Upload, None, Some(path)) => {
            store.upload_file_path(path, store.default_task_settings())
        }
        (ToastClickAction::DeleteFile, _, Some(path)) => {
            crate::main_task_menu::request_delete_file(store, path)
        }
        (ToastClickAction::OpenUrl, _, file) => match (session.url(), file) {
            (Some(url), _) => store.open_external_url(url),
            (None, Some(path)) => {
                crate::flow_diagnostics::open_existing_file(store, &path);
            }
            _ => {}
        },
        (ToastClickAction::OpenFile, _, Some(path)) => {
            crate::flow_diagnostics::open_existing_file(store, &path);
        }
        _ if headless() => {}
        (ToastClickAction::OpenFolder, _, Some(path)) => {
            sharex_core::shell::show_in_explorer(&path)
        }
        (ToastClickAction::CopyImageToClipboard, Some(image), _) => {
            report(sharex_core::clipboard::copy_image(&image))
        }
        (ToastClickAction::CopyImageToClipboard, None, Some(path)) => {
            report(sharex_core::clipboard::copy_image_from_file(&path))
        }
        (ToastClickAction::CopyFile, _, Some(path)) => {
            report(sharex_core::clipboard::copy_file(&path))
        }
        (ToastClickAction::CopyFilePath, _, Some(path)) => {
            report(sharex_core::clipboard::copy_text(&path.to_string_lossy()))
        }
        (ToastClickAction::CopyUrl, _, file) => {
            if let Some(text) = session
                .url()
                .map(str::to_owned)
                .or_else(|| file.map(|p| p.to_string_lossy().into_owned()))
            {
                report(sharex_core::clipboard::copy_text(&text));
            }
        }
        _ => {}
    }
}

/// Runs an action from the card. The toast closes first, and the action runs under the app's own owner, because the
/// card's owner ends with it.
fn run_from_card(store: AppStore, action: ToastClickAction, session: &ToastSession, dismiss: bool) {
    if dismiss {
        store.flow.close_toast();
    }
    let run = || run_action(store, action, session);
    match store.app_owner.filter(nsh_core::element::Owner::is_live) {
        Some(owner) => owner.run(run),
        None => run(),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The window

/// Where the card goes: the display, the window's place on it, and the space kept free around the card.
struct ToastPlace {
    display: Option<Display>,
    /// The window's top left corner and size; `None` covers the display.
    window: Option<((f32, f32), (f32, f32))>,
    /// Top, right, bottom, left, from the window's edges to the card.
    padding: (f32, f32, f32, f32),
}

/// The monitor the settings name, and its display.
fn target_display(style: &ToastStyle) -> Option<Display> {
    if headless() {
        return None;
    }
    let monitors = sharex_capture::monitors().unwrap_or_default();
    let cursor = sharex_capture::cursor_position();
    let choices: Vec<MonitorChoice> = monitors
        .iter()
        .map(|m| MonitorChoice {
            name: m.name.clone(),
            primary: m.primary,
            has_cursor: cursor.is_some_and(|(x, y)| {
                let b = m.bounds;
                x >= b.x && x < b.right() && y >= b.y && y < b.bottom()
            }),
        })
        .collect();
    let index = target_monitor(&choices, style.monitor, &style.monitor_device_name)?;
    crate::screen_recording::display_of_monitor(&monitors[index], &displays())
}

fn toast_place(style: &ToastStyle, card: (f32, f32), layer: bool) -> ToastPlace {
    let display = target_display(style);
    let scale = display.as_ref().map_or(1.0, |d| d.scale_factor.max(0.1));
    let inset = SCREEN_OFFSET / scale;
    if layer {
        // The panels' space, where the platform tells.
        let (top, right, bottom, left) = display.as_ref().map_or((0.0, 0.0, 0.0, 0.0), |d| {
            let (b, v) = (d.bounds, d.visible_bounds);
            let (top, left) = (v.origin.y.0 - b.origin.y.0, v.origin.x.0 - b.origin.x.0);
            (
                top,
                b.size.width.0 - v.size.width.0 - left,
                b.size.height.0 - v.size.height.0 - top,
                left,
            )
        });
        return ToastPlace {
            display,
            window: None,
            padding: (
                top.max(0.0) + inset,
                right.max(0.0) + inset,
                bottom.max(0.0) + inset,
                left.max(0.0) + inset,
            ),
        };
    }
    let window = (card.0 + 2.0 * SHADOW_MARGIN, card.1 + 2.0 * SHADOW_MARGIN);
    let area = display.as_ref().map_or((0.0, 0.0, 1920.0, 1080.0), |d| {
        let v = d.visible_bounds;
        (v.origin.x.0, v.origin.y.0, v.size.width.0, v.size.height.0)
    });
    ToastPlace {
        window: Some((
            window_origin(style.placement, area, window, inset, SHADOW_MARGIN),
            window,
        )),
        display,
        padding: (SHADOW_MARGIN, SHADOW_MARGIN, SHADOW_MARGIN, SHADOW_MARGIN),
    }
}

fn toast_attributes() -> WindowAttributes {
    let mut attrs = WindowAttributes::default();
    attrs.frame = Some(WindowFrameStyle::None);
    attrs.transparent = Some(true);
    attrs.shadow = Some(false);
    attrs.taskbar = Some(false);
    attrs.resizable = Some(false);
    attrs.movable = Some(false);
    attrs.level = Some(WindowLevel::AboveDock);
    attrs.workspaces = Some(Workspaces::All);
    // Only the card takes the pointer; the shadow and the empty part pass clicks through.
    attrs.pointer_events = Some(WindowPointerEvents::BoxNone);
    attrs.focusable = Some(false);
    attrs.activate = Some(false);
    attrs.close_on_escape = Some(false);
    attrs
}

/// The toast's window. Each toast gets a new one, so that its size and corner are its own.
pub fn toast_notification_window(store: AppStore) -> impl IntoElement {
    let flow = store.flow;
    each(
        move || {
            let revision = flow.toast_rev.get();
            if flow.toast_open.get() {
                vec![revision]
            } else {
                Vec::new()
            }
        },
        |revision| *revision,
        move |revision, _| {
            let revision = revision.get_untracked();
            let Some(session) = flow.toast_slot.get_untracked() else {
                return view().into_element();
            };
            let style = session.style.clone();
            let buttons = (!session.visible_buttons().is_empty()).then_some(style.button_size);
            let preview = session
                .preview
                .as_ref()
                .map(|(_, w, h)| preview_size((*w, *h), style.size));
            let card = match preview {
                Some((w, h)) => (w + 2.0, h + 2.0),
                None => (
                    text_card_width(style.size.0),
                    text_card_max_height(style.size.1, buttons),
                ),
            };
            let layer = !headless() && presentation() == ToastPresentation::Layer;
            let place = toast_place(&style, card, layer);
            let title = session.title.clone();
            let mut window = app_window()
                .id(format!("toast-notification-{revision}"))
                .kind(WindowKind::Overlay)
                .attributes(toast_attributes())
                .title(move || title.clone())
                .open(true)
                .on_close_press(move |_| flow.close_toast());
            if let Some(display) = &place.display {
                window = window.display(display.id);
            }
            match place.window {
                Some(((x, y), (w, h))) => {
                    window = window.default_size(size(px(w), px(h)));
                    if place.display.is_some() {
                        window = window.default_position(WindowPosition::At(point(px(x), px(y))));
                    }
                }
                None => {
                    window = window.default_mode(WindowMode::FullScreen);
                    if let Some(display) = &place.display {
                        window = window
                            .default_size(display.bounds.size)
                            .default_position(WindowPosition::At(display.bounds.origin));
                    }
                }
            }
            let padding = place.padding;
            window
                .content(move || toast_content(store, session.clone(), preview, card.0, padding))
                .into_element()
        },
    )
}

fn toast_content(
    store: AppStore,
    session: ToastSession,
    preview: Option<(f32, f32)>,
    card_width: f32,
    padding: (f32, f32, f32, f32),
) -> View {
    let flow = store.flow;
    let opacity = signal(1.0f32);
    let shown = Instant::now();
    if !headless() {
        let mut clock = ToastClock::new(session.style.duration_ms, session.style.fade_ms, shown);
        spawn(async move {
            loop {
                match clock.step(Instant::now(), flow.toast_hovered.get_untracked()) {
                    ClockStep::Show {
                        opacity: value,
                        next,
                    } => {
                        if opacity.get_untracked() != value {
                            opacity.set(value);
                        }
                        timer(next).await;
                    }
                    ClockStep::Close => {
                        flow.close_toast();
                        break;
                    }
                }
            }
        });
    }
    let root = view()
        .w_full()
        .h_full()
        .pointer_events(PointerEvents::BoxNone)
        .pt(px(padding.0))
        .pr(px(padding.1))
        .pb(px(padding.2))
        .pl(px(padding.3));
    let root = match vertical(session.style.placement) {
        Edge::Start => root.justify_start(),
        Edge::Center => root.justify_center(),
        Edge::End => root.justify_end(),
    };
    let root = match horizontal(session.style.placement) {
        Edge::Start => root.items_start(),
        Edge::Center => root.items_center(),
        Edge::End => root.items_end(),
    };
    root.child(
        toast_card(store, session, preview, card_width, shown).opacity(move || opacity.get()),
    )
}

fn toast_card(
    store: AppStore,
    session: ToastSession,
    preview: Option<(f32, f32)>,
    width: f32,
    shown: Instant,
) -> View {
    let t = store.theme;
    let flow = store.flow;
    let buttons = session.visible_buttons();
    let button_size = session.style.button_size;
    let (left, aux) = (session.clone(), session.clone());
    let hovered = flow.toast_hovered;

    let content = match (session.preview.clone(), preview) {
        (Some((source, ..)), Some((w, h))) => {
            let (title, body) = (session.title.clone(), session.text.clone());
            view()
                .w(px(w))
                .h(px(h))
                .child(
                    nsh_image(source)
                        .w(px(w))
                        .h(px(h))
                        .object_fit(ResizeMode::Stretch),
                )
                .child(when(
                    move || hovered.get(),
                    move || image_caption(&title, &body),
                ))
        }
        _ => text_content(t, &session, (!buttons.is_empty()).then_some(button_size)),
    };
    view()
        .w(px(width))
        .pointer_events(PointerEvents::Auto)
        .rounded(px(4.0))
        .bg(CARD_BG.to_hsla())
        .shadow([BoxShadow {
            offset_x: px(0.0),
            offset_y: px(0.0),
            blur: px(15.0),
            spread: px(0.0),
            color: SHADOW.to_hsla().into(),
            inset: false,
        }])
        .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
        .on_press(move |_: &PressEvent| {
            if shown.elapsed() >= PRESS_GUARD {
                run_from_card(store, left.left_click, &left, true);
            }
        })
        .on_aux_click(move |e: &AuxClickEvent| {
            let action = match e.button {
                AuxClickButton::Right => aux.right_click,
                AuxClickButton::Middle => aux.middle_click,
                _ => ToastClickAction::CloseNotification,
            };
            if shown.elapsed() >= PRESS_GUARD {
                run_from_card(store, action, &aux, true);
            }
        })
        .child(
            view()
                .w_full()
                .rounded(px(4.0))
                .border_1()
                .border_color(move || t.accent())
                .overflow_hidden()
                .child(content)
                .child(when(move || hovered.get() && !buttons.is_empty(), {
                    let buttons = session.visible_buttons();
                    move || button_bar(store, &session, &buttons, button_size)
                })),
        )
}

/// The text over the picture while the pointer is on the card.
fn image_caption(title: &str, body: &str) -> View {
    let line = |value: &str, size: f32, color: Rgba8| {
        text(value.to_owned())
            .text_size(px(size))
            .text_color(color.to_hsla())
            .number_of_lines(2u32)
            .text_overflow(nsh_core::EllipsizeMode::Tail)
    };
    let mut caption = view()
        .absolute()
        .left(px(0.0))
        .top(px(0.0))
        .w_full()
        .px(px(10.0))
        .py(px(7.0))
        .gap(px(2.0))
        .bg(PANEL_BG.to_hsla());
    if !title.is_empty() {
        caption = caption.child(line(title, 13.0, WHITE).font_weight(FontWeight::SEMIBOLD));
    }
    if !body.is_empty() {
        caption = caption.child(line(body, 12.0, CAPTION_TEXT));
    }
    caption
}

fn text_content(
    t: sharex_nsh_ui::ShareXTheme,
    session: &ToastSession,
    buttons: Option<f32>,
) -> View {
    let mut column = view().flex_1().min_w(px(0.0)).gap(px(TITLE_BODY_GAP));
    if !session.title.is_empty() {
        column = column.child(
            text(session.title.clone())
                .text_size(px(14.0))
                .line_height(LineHeight::Points(px(LINE_HEIGHT)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(TITLE_COLOR.to_hsla())
                .truncate(),
        );
    }
    if !session.text.is_empty() {
        column = column.child(
            text(session.text.clone())
                .text_size(px(13.0))
                .line_height(LineHeight::Points(px(LINE_HEIGHT)))
                .text_color(TEXT_COLOR.to_hsla())
                .number_of_lines(BODY_MAX_LINES)
                .text_overflow(nsh_core::EllipsizeMode::Tail),
        );
    }
    view()
        .w_full()
        .px(px(TEXT_MARGIN_X))
        .pt(px(TEXT_MARGIN_TOP))
        .pb(px(text_bottom_margin(buttons)))
        .child(
            view()
                .flex_row()
                .items_start()
                .gap(px(ICON_GAP))
                .max_h(px(text_max_height(session.style.size.1)))
                .overflow_hidden()
                .child(
                    view()
                        .size(px(ICON_BOX))
                        .rounded(px(9.0))
                        .bg(move || t.accent())
                        .items_center()
                        .justify_center()
                        .child(view().text_color(move || t.accent_fg()).child(icon(
                            if session.is_error {
                                i::WARNING
                            } else {
                                i::IMAGE
                            },
                            17.0,
                        ))),
                )
                .child(column),
        )
}

/// The buttons over the bottom of the card while the pointer is on it.
fn button_bar(
    store: AppStore,
    session: &ToastSession,
    buttons: &[NotificationActionButton],
    size: f32,
) -> View {
    let t = store.theme;
    let mut bar = view()
        .absolute()
        .left(px(0.0))
        .bottom(px(0.0))
        .w_full()
        .p(px(6.0))
        .flex_row()
        .flex_wrap()
        .justify_center()
        .bg(PANEL_BG.to_hsla());
    for config in buttons {
        let (action, dismiss) = (config.action, config.dismiss_notification);
        let session = session.clone();
        let label = button_label(config);
        let over = signal(false);
        bar = bar.child(
            button()
                .accessibility_label(label.clone())
                .tooltip(styled_tooltip(t, label))
                .on_mouse_enter(move |_: &MouseEvent| over.set(true))
                .on_mouse_leave(move |_: &MouseEvent| over.set(false))
                .on_press(move || run_from_card(store, action, &session, dismiss))
                .size(px(size))
                .m(px(3.0))
                .rounded(px(4.0))
                .items_center()
                .justify_center()
                .bg(move || {
                    if over.get() {
                        t.accent()
                    } else {
                        BUTTON_BG.to_hsla()
                    }
                })
                .border_1()
                .border_color(BUTTON_BORDER.to_hsla())
                .child(
                    view()
                        .text_color(BUTTON_ICON.to_hsla())
                        .child(icon(button_icon(config), size / 2.0)),
                ),
        );
    }
    bar
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn general() -> TaskSettingsGeneral {
        TaskSettingsGeneral::default()
    }

    fn tip() -> ToastSession {
        ToastSession::tip(&general(), "ShareX".into(), "Hotkeys disabled.".into())
    }

    fn task() -> ToastSession {
        ToastSession::task(&general(), String::new(), String::new())
    }

    fn actions(session: &ToastSession) -> Vec<ToastClickAction> {
        session.visible_buttons().iter().map(|b| b.action).collect()
    }

    #[test]
    fn the_style_follows_the_task_settings() {
        let style = tip().style;
        assert_eq!(
            (style.duration_ms, style.fade_ms, style.size),
            (3000, 1000, (400, 300))
        );
        assert_eq!(style.placement, ContentAlignment::BottomRight);
        assert_eq!(style.monitor, ToastWindowMonitor::ActiveMonitor);
        assert!(style.is_valid());
        assert!(
            ToastStyle {
                duration_ms: 0,
                ..style.clone()
            }
            .is_valid(),
            "a fade alone is enough"
        );
        assert!(
            !ToastStyle {
                duration_ms: 0,
                fade_ms: 0,
                ..style.clone()
            }
            .is_valid()
        );
        assert!(
            !ToastStyle {
                size: (0, 300),
                ..style
            }
            .is_valid()
        );
        assert_eq!(tip().left_click, ToastClickAction::CloseNotification);
        assert_eq!(task().left_click, ToastClickAction::OpenUrl);
        assert_eq!(task().middle_click, ToastClickAction::AnnotateImage);
    }

    #[test]
    fn actions_need_something_to_act_on() {
        assert!(can_execute(ToastClickAction::CloseNotification, &tip()));
        assert!(!can_execute(ToastClickAction::OpenUrl, &tip()));
        assert!(tip().visible_buttons().is_empty());

        let image = Some(Arc::new(RgbaImage::new(4, 4)));
        let memory = ToastSession {
            image: image.clone(),
            ..task()
        };
        use ToastClickAction::*;
        assert_eq!(
            actions(&memory),
            vec![CopyImageToClipboard, AnnotateImage, PinToScreen, Upload]
        );
        assert!(!can_execute(DeleteFile, &memory));

        let saved = ToastSession {
            image,
            file_path: Some("shot.png".into()),
            ..task()
        };
        assert!(
            [
                AnnotateImage,
                CopyFile,
                OpenFile,
                OpenUrl,
                CopyUrl,
                DeleteFile
            ]
            .iter()
            .all(|a| can_execute(*a, &saved))
        );
        assert!(saved.memory_image().is_none(), "the file is the image");

        let notes = ToastSession {
            file_path: Some("notes.txt".into()),
            ..task()
        };
        assert!(!can_execute(AnnotateImage, &notes) && can_execute(Upload, &notes));

        let url = ToastSession {
            url: Some("https://example.com/a.png".into()),
            ..task()
        };
        assert!(can_execute(OpenUrl, &url) && !can_execute(OpenFile, &url));
        assert!(!can_execute(
            OpenUrl,
            &ToastSession {
                url: Some(" ".into()),
                ..task()
            }
        ));
    }

    #[test]
    fn copy_file_path_shows_only_while_the_file_exists() {
        use ToastClickAction::*;
        let path =
            std::env::temp_dir().join(format!("sharex-toast-copy-path-{}.png", std::process::id()));
        std::fs::write(&path, b"x").unwrap();
        let saved = ToastSession {
            file_path: Some(path.clone()),
            ..task()
        };
        let shown = actions(&saved);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            shown,
            vec![
                CopyImageToClipboard,
                CopyFilePath,
                AnnotateImage,
                PinToScreen,
                Upload
            ]
        );
        assert!(!actions(&saved).contains(&CopyFilePath), "the file is gone");
    }

    #[test]
    fn copy_file_path_is_added_once_and_never_to_an_empty_toolbar() {
        use ToastClickAction::*;
        let add = |list: &[ToastClickAction]| -> Vec<ToastClickAction> {
            let list = list
                .iter()
                .map(|a| NotificationActionButton {
                    action: *a,
                    ..Default::default()
                })
                .collect();
            with_copy_path(list).iter().map(|b| b.action).collect()
        };
        assert_eq!(
            add(&[Upload, OpenFolder]),
            vec![Upload, OpenFolder, CopyFilePath]
        );
        assert_eq!(add(&[CopyFilePath, Upload]), vec![CopyFilePath, Upload]);
        assert!(add(&[]).is_empty());
    }

    #[test]
    fn buttons_fall_back_to_the_default_icon_and_label() {
        let mut b = NotificationActionButton {
            action: ToastClickAction::OpenFolder,
            label: Some("  ".into()),
            icon: Some("Folder24".into()),
            dismiss_notification: true,
        };
        assert_eq!(button_icon(&b), i::FOLDER_OPEN);
        assert_eq!(
            button_label(&b),
            enum_description("ToastClickAction", "OpenFolder")
        );
        b.label = Some("Folder".into());
        b.icon = Some(i::PIN.into());
        assert_eq!(
            (button_icon(&b), button_label(&b).as_str()),
            (i::PIN, "Folder")
        );
    }

    #[test]
    fn previews_shrink_to_fit_and_never_grow() {
        assert_eq!(preview_size((1920, 1080), (400, 300)), (400.0, 225.0));
        assert_eq!(preview_size((300, 1200), (400, 300)), (75.0, 300.0));
        assert_eq!(preview_size((200, 100), (400, 300)), (200.0, 100.0));
        assert_eq!(preview_size((0, 0), (400, 300)), (1.0, 1.0));
    }

    #[test]
    fn text_cards_have_bounded_sizes() {
        assert_eq!(
            (
                text_card_width(100),
                text_card_width(400),
                text_card_width(2000)
            ),
            (240.0, 400.0, 520.0)
        );
        assert_eq!(text_card_max_height(300, None), 2.0 + 16.0 + 136.0 + 16.0);
        assert_eq!(
            text_card_max_height(50, Some(40.0)),
            2.0 + 16.0 + 96.0 + 60.0
        );
    }

    #[test]
    fn windows_go_in_the_corner_of_the_work_area() {
        let area = (100.0, 50.0, 1000.0, 600.0);
        let w = (428.0, 128.0);
        let at = |placement, inset| window_origin(placement, area, w, inset, SHADOW_MARGIN);
        assert_eq!(
            at(ContentAlignment::BottomRight, 5.0),
            (1100.0 - 428.0 + 9.0, 650.0 - 128.0 + 9.0)
        );
        assert_eq!(at(ContentAlignment::TopLeft, 5.0), (91.0, 41.0));
        assert_eq!(at(ContentAlignment::MiddleCenter, 5.0), (386.0, 286.0));
        assert_eq!(at(ContentAlignment::TopLeft, 2.5), (88.5, 38.5));
    }

    #[test]
    fn the_clock_shows_fades_and_waits_for_the_pointer() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut clock = ToastClock::new(3000, 1000, start);
        assert_eq!(
            clock.step(at(1000), false),
            ClockStep::Show {
                opacity: 1.0,
                next: Duration::from_millis(2000)
            }
        );
        assert_eq!(
            clock.step(at(3000), false),
            ClockStep::Show {
                opacity: 1.0,
                next: FADE_TICK
            }
        );
        assert_eq!(
            clock.step(at(3500), false),
            ClockStep::Show {
                opacity: 0.5,
                next: FADE_TICK
            }
        );
        assert_eq!(
            clock.step(at(3600), true),
            ClockStep::Show {
                opacity: 1.0,
                next: HOVER_TICK
            }
        );
        assert_eq!(
            clock.step(at(9000), true),
            ClockStep::Show {
                opacity: 1.0,
                next: HOVER_TICK
            }
        );
        assert_eq!(
            clock.step(at(9100), false),
            ClockStep::Show {
                opacity: 1.0,
                next: FADE_TICK
            },
            "the fade starts over"
        );
        assert_eq!(clock.step(at(10100), false), ClockStep::Close);
        assert_eq!(
            ToastClock::new(0, 0, start).step(start, false),
            ClockStep::Close
        );
    }

    #[test]
    fn the_toast_goes_on_the_chosen_monitor() {
        let m = |name: &str, primary, has_cursor| MonitorChoice {
            name: name.into(),
            primary,
            has_cursor,
        };
        let list = [
            m("DP-1", false, true),
            m("DP-2", true, false),
            m("DP-3", false, false),
        ];
        assert_eq!(
            target_monitor(&list, ToastWindowMonitor::ActiveMonitor, ""),
            Some(0)
        );
        assert_eq!(
            target_monitor(&list, ToastWindowMonitor::PrimaryMonitor, "DP-3"),
            Some(1)
        );
        assert_eq!(
            target_monitor(&list, ToastWindowMonitor::SpecificMonitor, "dp-3"),
            Some(2)
        );
        assert_eq!(
            target_monitor(&list, ToastWindowMonitor::SpecificMonitor, "gone"),
            Some(1)
        );
        assert_eq!(
            target_monitor(&[], ToastWindowMonitor::ActiveMonitor, ""),
            None
        );
    }

    #[test]
    fn toasts_are_presented_by_session_and_override() {
        use sharex_session::Backend::{
            FreedesktopNotifications as Service, InAppFallback as InApp, LayerShell, XdgFullscreen,
        };
        assert_eq!(
            toast_presentation("windows", None, None, false),
            ToastPresentation::Window
        );
        assert_eq!(
            toast_presentation("macos", None, Some(Service), true),
            ToastPresentation::Window
        );
        assert_eq!(
            toast_presentation("linux", Some(LayerShell), Some(Service), false),
            ToastPresentation::Layer
        );
        assert_eq!(
            toast_presentation("linux", Some(LayerShell), Some(Service), true),
            ToastPresentation::Desktop
        );
        assert_eq!(
            toast_presentation("linux", Some(LayerShell), Some(InApp), true),
            ToastPresentation::Layer
        );
        assert_eq!(
            toast_presentation("linux", Some(XdgFullscreen), Some(Service), false),
            ToastPresentation::Desktop
        );
        assert_eq!(
            toast_presentation("linux", None, Some(InApp), true),
            ToastPresentation::Window
        );
    }

    #[test]
    fn the_window_never_takes_the_focus() {
        let attrs = toast_attributes();
        assert_eq!(
            (attrs.focusable, attrs.activate),
            (Some(false), Some(false))
        );
        assert_eq!(attrs.pointer_events, Some(WindowPointerEvents::BoxNone));
        assert_eq!(attrs.transparent, Some(true));
    }

    #[test]
    fn completed_toast_body_expands_the_content_format() {
        let mut entry = CaptureEntry {
            id: 1,
            label: "shot.png".to_owned(),
            dimensions: String::new(),
            status: String::new(),
            task_status: sharex_core::TaskStatus::Completed,
            path: Some("/tmp/shot.png".to_owned()),
            url: None,
            shortened_url: None,
            thumbnail_url: None,
            deletion_url: None,
            thumbnail_file: None,
            error: None,
            host: String::new(),
            data_kind: sharex_uploaders::DataKind::Image,
            started: chrono::Local::now(),
            progress: None,
            upload_cancel: None,
            downloading: false,
            upload_result: None,
            image_preview: None,
        };
        entry.url = Some("https://i.example/shot.png".into());
        entry.shortened_url = Some("https://sho.rt/abc".into());
        assert_eq!(
            completed_toast_body("$result", &entry, false),
            "https://sho.rt/abc"
        );
        assert_eq!(
            completed_toast_body("$filename: $url", &entry, false),
            format!("{}: https://i.example/shot.png", entry.label)
        );
        assert_eq!(
            completed_toast_body("", &entry, false),
            "https://sho.rt/abc"
        );
        entry.shortened_url = None;
        entry.url = None;
        assert_eq!(
            completed_toast_body("$result", &entry, false),
            entry.path.clone().unwrap_or_default()
        );
    }

    /// A screenshot that is not uploaded shows the toast too, with its picture to act on; errors and finished tasks
    /// stay quiet when the task shows no notifications.
    #[test]
    fn a_plain_capture_shows_the_toast() {
        static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

        #[component]
        fn CaptureProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let mut task = store.default_task_settings();
            task.after_capture_job = AfterCaptureTasks::CopyImageToClipboard;
            let mut out = Vec::new();
            let mut quiet = general();
            quiet.show_toast_notification_after_task_completed = false;
            show_task_error_toast(store, &quiet, "no");
            out.push(format!("quiet {}", store.flow.toast_open.get_untracked()));
            store.finish_captured_image_with_task(RgbaImage::new(6, 3), "Test", task, false, None);
            let session = store.flow.toast_slot.get_untracked();
            out.push(match session {
                Some(s) => format!(
                    "{:?} {:?}",
                    s.memory_image().map(|i| i.dimensions()),
                    s.preview.map(|(_, w, h)| (w, h))
                ),
                None => "no toast".into(),
            });
            *SEEN.lock().unwrap() = out;
            text("capture-toast-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app =
            nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<
                CaptureProbe,
            >()))
            .unwrap();
        app.wait_for("capture-toast-ready").unwrap();
        assert_eq!(
            *SEEN.lock().unwrap(),
            vec![
                "quiet false".to_owned(),
                "Some((6, 3)) Some((6, 3))".to_owned()
            ]
        );
    }
}
