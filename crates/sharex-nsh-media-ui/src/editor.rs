//! An editor without its window, and the handle by which its window reads and changes it.

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nsh_core::element::desktop::{MenuItem, popup_menu, popup_menu_at};
use nsh_core::element::{ElementRef, Memo, Owner, View, dynamic};
use nsh_core::prelude::*;
use sharex_l10n::{tr, video_editor as v};
use sharex_media::time::Time;
use sharex_nsh_ui::ShareXTheme;

use crate::transport::Loudness;

/// How often the picture and the playhead move while something runs.
const TICK: Duration = Duration::from_millis(16);

/// What an editor wants of its window.
pub struct Requests<Ask> {
    /// The panels have to be built again, not only drawn.
    pub rebuild: bool,
    /// The window may close.
    pub closing: bool,
    /// File dialogs to show.
    pub asks: VecDeque<Ask>,
}

/// An editor of video or sound: the project, the player and every command. It knows nothing of its window, so all of it
/// can be tested without one.
pub trait Editor: Sized + 'static {
    /// A file dialog the window has to show.
    type Ask: 'static;
    /// What the threads of the editor report to it.
    type Event: 'static;

    /// What it wants of its window since the last time.
    fn take_requests(&mut self) -> Requests<Self::Ask>;
    /// Shows the file dialog that the editor asks for, and gives it the answer.
    fn pick(h: Handle<Self>, ask: Self::Ask);
    fn events(&self) -> async_channel::Receiver<Self::Event>;
    fn take(&mut self, event: Self::Event);
    /// Whether something runs that has to be drawn all the time.
    fn is_running(&self) -> bool;
    /// Takes in what the player has new.
    fn poll(&mut self) {}

    /// Has the panels built again.
    fn rebuild(&mut self);
    /// The groups of properties that are folded.
    fn folded(&mut self) -> &mut HashSet<&'static str>;
    /// Ends the step to undo that a slider keeps open.
    fn end_step(&mut self);
    /// Where the playhead is.
    fn position(&self) -> Time;
    fn is_playing(&self) -> bool;
    /// Gives the player how loud the preview is.
    fn apply_volume(&self, volume: f32);
    fn loudness(&mut self) -> &mut Loudness;
    fn toggle_play(&mut self);

    /// Files that were let go at `at` in the window, where the system says so.
    fn drop_files(&mut self, files: Vec<PathBuf>, _at: Option<crate::Place>) {
        self.open_files(files);
    }

    /// Goes up with every time the window closes: what was asked for before is not for the window opened next.
    fn closes(&self) -> u64;
    /// Whether something over the editor takes the input.
    fn is_blocked(&self) -> bool;
    /// Does what a key is for. Whether it is for anything. `command` is Ctrl, and Cmd on macOS.
    fn shortcut(&mut self, key: &str, command: bool, shift: bool) -> bool;
    fn open_files(&mut self, files: Vec<PathBuf>);
    /// The close button.
    fn close(&mut self);

    fn set_volume(&mut self, volume: f32, muted: bool) {
        *self.loudness() = Loudness { volume, muted };
        self.apply_volume(if muted { 0.0 } else { volume });
    }

    /// Mutes the preview, or gives it the volume back that it had.
    fn toggle_mute(&mut self) {
        let Loudness { volume, .. } = *self.loudness();
        let on = self.volume() > 0.0;
        self.set_volume(if volume > 0.0 { volume } else { 1.0 }, on);
    }

    fn volume(&mut self) -> f32 {
        let Loudness { volume, muted } = *self.loudness();
        if muted { 0.0 } else { volume }
    }
}

/// The editor in its window. Everything drawn reads it through [`Self::see`]; the panels are built again only when what
/// they are made of changes.
pub struct Handle<E: Editor> {
    ed: Stored<RefCell<E>>,
    /// Goes up when the panels have to be built again.
    rev: Signal<u64>,
    /// Goes up with every change.
    paint: Signal<u64>,
    pub t: ShareXTheme,
    close: Stored<Rc<dyn Fn()>>,
    /// The keyboard is in a text box.
    pub typing: Signal<bool>,
    /// The whole window, which hears the keys.
    pub root: ElementRef,
    /// The buttons of the menu bar.
    pub menus: [ElementRef; 5],
    /// Lives as long as the window, unlike a panel, which can be built again at any time.
    owner: Stored<Owner>,
}

impl<E: Editor> Clone for Handle<E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E: Editor> Copy for Handle<E> {}

impl<E: Editor> Handle<E> {
    /// The editor behind signals, and what drives it as long as the window is there.
    pub fn new(t: ShareXTheme, editor: E, close: Rc<dyn Fn()>) -> Self {
        let events = editor.events();
        let h = Self {
            ed: stored(RefCell::new(editor)),
            rev: signal(0),
            paint: signal(0),
            t,
            close: stored(close),
            typing: signal(false),
            root: element_ref(),
            menus: std::array::from_fn(|_| element_ref()),
            owner: stored(Owner::current()),
        };
        spawn(async move {
            while let Ok(event) = events.recv().await {
                h.run(|e| e.take(event));
            }
        });
        let ran = stored(Cell::new(false));
        set_interval(TICK, move || {
            let runs = h.edit(|e| e.is_running());
            // Once more after it stopped, to show where.
            if runs || ran.with(|r| r.get()) {
                h.run(|e| {
                    if runs {
                        e.poll();
                    }
                });
            }
            ran.with(|r| r.set(runs));
        });
        h
    }

    /// Reads or changes the editor without telling anyone.
    pub fn edit<R>(self, f: impl FnOnce(&mut E) -> R) -> R {
        self.ed.with(|cell| f(&mut cell.borrow_mut()))
    }

    /// Reads the editor for something drawn, which follows its changes.
    pub fn see<R>(self, f: impl FnOnce(&mut E) -> R) -> R {
        self.paint.get();
        self.edit(f)
    }

    /// Lets the user change the editor.
    pub fn run(self, f: impl FnOnce(&mut E)) {
        let wants = self.edit(|e| {
            f(e);
            e.take_requests()
        });
        self.paint.set(self.paint.get_untracked().wrapping_add(1));
        if wants.rebuild {
            self.rev.set(self.rev.get_untracked().wrapping_add(1));
        }
        for ask in wants.asks {
            E::pick(self, ask);
        }
        if wants.closing {
            self.close.with(|close| close.clone())();
        }
    }

    /// Runs `f` for the window: what it starts outlives the panel that asked for it.
    pub fn for_window<R>(self, f: impl FnOnce() -> R) -> R {
        self.owner.with(|owner| *owner).run(f)
    }

    /// Opens a menu at the pointer. It stays open when a preview arrives and the panel under it is built again.
    pub fn popup(self, items: Vec<MenuItem>) {
        self.for_window(|| {
            let _ = popup_menu(items);
        });
    }

    /// Opens a menu under its button in the menu bar: the pointer may be anywhere when a key opens it.
    pub fn popup_menu_bar(self, menu: usize, items: Vec<MenuItem>) {
        self.for_window(|| {
            spawn(async move {
                match self.menus[menu].measure().await {
                    Some(button) => {
                        let under = point(button.page.x, button.page.y + button.frame.size.height);
                        self.for_window(|| {
                            let _ = popup_menu_at(items, under);
                        });
                    }
                    None => self.popup(items),
                }
            });
        });
    }

    /// Ends a slider's step to undo. The panels stay as they are, so the slider keeps the keyboard focus.
    pub fn commit(self) {
        self.run(|e| e.end_step());
    }

    /// A panel, built again when what it is made of changes. `build` must not hold the editor while it makes elements.
    pub fn region(self, build: impl Fn(Self) -> View + 'static) -> impl IntoElement {
        dynamic(move || {
            self.rev.get();
            build(self)
        })
    }

    /// Something worked out from the editor, that tells who reads it only when it changes.
    pub fn memo<R: PartialEq + 'static>(self, f: impl Fn(&mut E) -> R + 'static) -> Memo<R> {
        computed(move || self.see(&f))
    }
}

/// Wakes an editor from another thread, once for all that is new.
#[derive(Clone, Default)]
pub struct Waker(Arc<AtomicBool>);

impl Waker {
    /// What a thread calls: it sends `event` unless the last one was not taken yet.
    pub fn wakes<T: Send + 'static>(
        &self,
        send: async_channel::Sender<T>,
        event: fn() -> T,
    ) -> impl Fn() + Send + Sync + 'static {
        let woken = self.0.clone();
        move || {
            if !woken.swap(true, Ordering::AcqRel) {
                let _ = send.try_send(event());
            }
        }
    }

    /// The event was taken: what comes now is new.
    pub fn taken(&self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Reading files and exporting need more stack than a thread gets.
pub fn thread(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new()
        .name(name.into())
        .stack_size(8 << 20)
        .spawn(work)
    {
        log::error!("the thread {name} could not be started: {e}");
    }
}

/// The dialogs of some desktops give the name as typed.
pub fn with_extension(path: PathBuf, extension: &str) -> PathBuf {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
    {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(extension);
    name.into()
}

/// Why a file could not be opened, for the user. `libraries` says that FFmpeg's libraries are missing.
pub fn describe_failure(path: &Path, e: &anyhow::Error, libraries: &str) -> String {
    let missing = e.chain().any(|c| {
        c.downcast_ref::<sharex_ffmpeg::Error>()
            .is_some_and(sharex_ffmpeg::Error::is_missing_library)
    });
    if missing {
        return libraries.replace("{0}", &format!("{e:#}"));
    }
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    tr(v::CannotOpen)
        .replace("{0}", &name)
        .replace("{1}", &format!("{e:#}"))
}
