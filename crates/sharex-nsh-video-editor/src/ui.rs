//! What the panels of the window are made of: the editor behind signals, and the controls in the photo editor's look.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nsh_base::{ScrollbarLook, ScrollbarMode, ScrollbarTheme, SliderValue};
use nsh_core::element::{ElementRef, ImageSrc, Memo, Owner, View, dynamic};
use nsh_core::element::desktop::{MenuItem, popup_menu};
use nsh_core::geometry::px;
use nsh_core::keymap::Modifiers;
use nsh_core::prelude::*;
use nsh_core::Checked;
use sharex_l10n::{tr, video_editor as v};
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme, styled_tooltip};
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;

use crate::editor::VideoEditor;
use crate::timeline::Place;

/// The strip above a panel, and its height.
pub(crate) const STRIP: Rgba8 = Rgba8::rgb(0x282828);
pub(crate) const STRIP_HEIGHT: f32 = 26.0;

/// The editor in its window. Everything drawn reads it through [`Self::see`]; the panels are built again only when what
/// they are made of changes.
#[derive(Clone, Copy)]
pub(crate) struct Handle {
    pub ed: Stored<RefCell<VideoEditor>>,
    /// Goes up when the panels have to be built again.
    pub rev: Signal<u64>,
    /// Goes up with every change.
    pub paint: Signal<u64>,
    pub t: ShareXTheme,
    pub close: Stored<Rc<dyn Fn()>>,
    /// The keyboard is in a text box.
    pub typing: Signal<bool>,
    /// The whole window, which hears the keys.
    pub root: ElementRef,
    /// Lives as long as the window, unlike a panel, which can be built again at any time.
    pub owner: Stored<Owner>,
}

impl Handle {
    /// Reads or changes the editor without telling anyone.
    pub fn edit<R>(self, f: impl FnOnce(&mut VideoEditor) -> R) -> R {
        self.ed.with(|cell| f(&mut cell.borrow_mut()))
    }

    /// Reads the editor for something drawn, which follows its changes.
    pub fn see<R>(self, f: impl FnOnce(&mut VideoEditor) -> R) -> R {
        self.paint.get();
        self.edit(f)
    }

    /// Lets the user change the editor.
    pub fn run(self, f: impl FnOnce(&mut VideoEditor)) {
        let (rebuild, asks, closing) = self.edit(|e| {
            f(e);
            (std::mem::take(&mut e.rebuild), std::mem::take(&mut e.asks), std::mem::take(&mut e.closing))
        });
        self.paint.set(self.paint.get_untracked().wrapping_add(1));
        if rebuild {
            self.rev.set(self.rev.get_untracked().wrapping_add(1));
        }
        for ask in asks {
            crate::window::pick(self, ask);
        }
        if closing {
            self.close.with(|close| close.clone())();
        }
    }

    /// Runs `f` for the window: what it starts outlives the panel that asked for it.
    pub fn for_window<R>(self, f: impl FnOnce() -> R) -> R {
        self.owner.with(|owner| owner.clone()).run(f)
    }

    /// Opens a menu at the pointer. It stays open when a preview arrives and the panel under it is built again.
    pub fn popup(self, items: Vec<MenuItem>) {
        self.for_window(|| {
            let _ = popup_menu(items);
        });
    }

    /// Ends a slider's step to undo. The panels stay as they are, so the slider keeps the keyboard focus.
    pub fn commit(self) {
        self.run(|e| e.history.close());
    }

    /// A panel, built again when what it is made of changes. `build` must not hold the editor while it makes elements.
    pub fn region(self, build: impl Fn(Self) -> View + 'static) -> impl IntoElement {
        dynamic(move || {
            self.rev.get();
            build(self)
        })
    }

    /// Something worked out from the editor, that tells who reads it only when it changes.
    pub fn memo<R: PartialEq + 'static>(self, f: impl Fn(&mut VideoEditor) -> R + 'static) -> Memo<R> {
        computed(move || self.see(&f))
    }
}

pub(crate) fn themed_icon_source(key: &str, color: Rgba8) -> ImageSrc {
    let markup = sharex_icons::svg_source(key, sharex_icons::IconPack::Modern, false)
        .and_then(|source| std::str::from_utf8(source).ok())
        .unwrap_or("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'></svg>");
    let foreground = format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b);
    ImageSrc::svg_markup(&markup.replace("currentColor", &foreground))
}

pub(crate) fn icon(key: &'static str, size: f32, color: Rgba8) -> impl IntoElement {
    svg(themed_icon_source(key, color)).size(px(size))
}

/// Text on one line, cut where it doesn't fit.
pub(crate) fn label(label: impl IntoReactive<SharedString> + 'static, color: Rgba8) -> Text {
    text(label).text_size(px(12.0)).number_of_lines(1).text_color(color.to_hsla())
}

pub(crate) fn heading(name: impl IntoReactive<SharedString> + 'static, color: Rgba8) -> Text {
    label(name, color).font_weight(FontWeight::SEMIBOLD)
}

/// A button with only an icon.
pub(crate) struct Tool {
    pub icon: &'static str,
    pub tip: &'static str,
    pub size: (f32, f32),
    pub icon_size: f32,
}

impl Tool {
    pub fn new(icon: &'static str, tip: &'static str) -> Self {
        Self { icon, tip, size: (28.0, 24.0), icon_size: 16.0 }
    }

    pub fn size(mut self, width: f32, height: f32, icon: f32) -> Self {
        (self.size, self.icon_size) = ((width, height), icon);
        self
    }

    pub fn build(self, h: Handle, enabled: impl Fn(&mut VideoEditor) -> bool + 'static, on_press: impl Fn(&mut VideoEditor) + 'static) -> View {
        self.active(h, enabled, |_| false, on_press)
    }

    /// `active` keeps it pressed.
    pub fn active(
        self,
        h: Handle,
        enabled: impl Fn(&mut VideoEditor) -> bool + 'static,
        active: impl Fn(&mut VideoEditor) -> bool + 'static,
        on_press: impl Fn(&mut VideoEditor) + 'static,
    ) -> View {
        let state = h.memo(move |e| (enabled(e), active(e)));
        let (key, size) = (self.icon, self.icon_size);
        let color = move || match state.get() {
            (false, _) => c::TEXT_DISABLED,
            (_, true) => c::WHITE,
            _ => c::TEXT,
        };
        let button = nsh_base::button()
            .accessibility_label(self.tip)
            .tooltip(styled_tooltip(h.t, self.tip))
            .disabled(move || !state.get().0)
            .on_press(move || h.run(&on_press))
            .w(px(self.size.0))
            .h(px(self.size.1))
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded(px(3.0))
            .bg(move || if state.get() == (true, true) { c::SELECTED.to_hsla() } else { Hsla::transparent_black() })
            .hover(|s| s.bg(c::HOVER.to_hsla()))
            .active(|s| s.bg(c::PRESSED.to_hsla()))
            .child(svg(move || themed_icon_source(key, color())).size(px(size)));
        view().flex_shrink_0().child(button)
    }
}

/// A button with a name, in the accent when it is what the window is for.
pub(crate) fn text_button(h: Handle, name: &'static str, accent: bool, enabled: impl Fn(&mut VideoEditor) -> bool + 'static, on_press: impl Fn(&mut VideoEditor) + 'static) -> View {
    let enabled = h.memo(enabled);
    let button = nsh_base::button()
        .accessibility_label(name)
        .disabled(move || !enabled.get())
        .on_press(move || h.run(&on_press))
        .h(px(if accent { 22.0 } else { 26.0 }))
        .px(px(12.0))
        .items_center()
        .justify_center()
        .rounded(px(3.0))
        .border_1()
        .border_color(move || if accent { h.t.accent_border() } else { c::BUTTON_BORDER.to_hsla() })
        .bg(move || if accent { h.t.accent() } else { c::CHROME.to_hsla() })
        .opacity(move || if enabled.get() { 1.0_f32 } else { 0.35 })
        .hover(|s| s.opacity(0.88))
        .child(text(name).text_size(px(12.0)).font_weight(FontWeight::SEMIBOLD).text_color(move || if accent { h.t.accent_fg() } else { c::TEXT.to_hsla() }));
    view().flex_shrink_0().child(button)
}

/// The strip above a panel with its name, as the only tab, and what is on its right.
pub(crate) fn panel_strip(title: &'static str, trailing: Option<View>) -> View {
    let strip = view()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .h(px(STRIP_HEIGHT))
        .bg(STRIP.to_hsla())
        .child(view().h_full().px(px(10.0)).justify_center().bg(c::CHROME.to_hsla()).child(heading(title, c::WHITE)))
        .child(view().flex_1());
    match trailing {
        Some(trailing) => strip.child(trailing),
        None => strip,
    }
}

/// What a panel holds, with a scroll bar at its right while it is higher than the panel.
pub(crate) fn scrolled(content: impl IntoElement) -> View {
    let mut look = ScrollbarLook::default();
    look.class = Some("absolute inset-y-0 right-0 w-2 p-0.5".into());
    look.thumb_class = Some("rounded-full".into());
    look.thumb_style = nsh_core::element::StyleRefinement::default().bg(c::TEXT_DISABLED.to_hsla()).into();
    let mut bar = ScrollbarTheme::default();
    (bar.mode, bar.min_thumb_length, bar.vertical) = (ScrollbarMode::Always, px(24.0), Some(look));
    view().flex_1().min_h(px(0.0)).child(scroll().flex_1().scrollbar(bar).child(content))
}

/// A group of properties under a header that folds it. `id` keeps it folded when the panel is built again.
pub(crate) fn section(h: Handle, id: &'static str, title: &'static str, trailing: Option<View>, body: Vec<View>) -> View {
    let open = !h.edit(|e| e.folded.contains(id));
    let header = nsh_base::button()
        .accessibility_label(title)
        .on_press(move || {
            h.run(|e| {
                if !e.folded.remove(id) {
                    e.folded.insert(id);
                }
                e.rebuild = true;
            })
        })
        .flex_1()
        .h_full()
        .pl(px(6.0))
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .hover(|s| s.bg(Rgba8::rgb(0x373737).to_hsla()))
        .child(icon(if open { sharex_icons::app::CHEVRON_DOWN } else { sharex_icons::app::CHEVRON_RIGHT }, 12.0, c::TEXT_DIM))
        .child(heading(title, c::HEADER_TEXT));
    let mut head = view().flex_row().items_center().h(px(STRIP_HEIGHT + 2.0)).pr(px(6.0)).child(header);
    if let Some(trailing) = trailing {
        head = head.child(trailing);
    }
    let mut all = view().flex_col().flex_shrink_0().border_b_1().border_color(c::GUTTER.to_hsla()).child(head);
    if open && !body.is_empty() {
        let mut inside = view().flex_col().px(px(10.0)).pt(px(2.0)).pb(px(10.0)).gap(px(4.0));
        for part in body {
            inside = inside.child(part);
        }
        all = all.child(inside);
    }
    all
}

/// The width of the names in front of the sliders.
const LABEL_WIDTH: f32 = 92.0;

/// What a property's slider does.
pub(crate) struct Slide {
    pub label: &'static str,
    pub range: (f64, f64),
    pub step: f64,
    /// The value a double click on the name goes back to.
    pub rest: f64,
}

pub(crate) fn slide(label: &'static str, range: (f64, f64), step: f64, rest: f64) -> Slide {
    Slide { label, range, step, rest }
}

impl Slide {
    /// On one line: the name, the slider and the value as `show` writes it. `get` gives nothing when what it is about is gone.
    pub fn build(self, h: Handle, get: impl Fn(&mut VideoEditor) -> Option<f64> + 'static, show: impl Fn(f64) -> String + 'static, set: impl Fn(&mut VideoEditor, f64) + 'static) -> View {
        let Self { label: name, range, step, rest } = self;
        let value = h.memo(move |e| get(e).unwrap_or(rest));
        let set = Rc::new(set);
        let reset = set.clone();
        let changed = move || (value.get() - rest).abs() > 1e-9;
        let title = view()
            .w(px(LABEL_WIDTH))
            .flex_shrink_0()
            .overflow_hidden()
            .tooltip(styled_tooltip(h.t, move || SharedString::from(if changed() { format!("{name}\n{}", tr(v::DoubleClickToReset)) } else { name.to_owned() })))
            .on_press(move |e: &PressEvent| {
                if e.clicks == 2 && (value.get_untracked() - rest).abs() > 1e-9 {
                    h.run(|e| reset(e, rest));
                    h.commit();
                }
            })
            .child(text(name).text_size(px(12.0)).number_of_lines(1).text_color(move || if changed() { c::TEXT.to_hsla() } else { c::TEXT_DIM.to_hsla() }));
        view()
            .flex_row()
            .items_center()
            .h(px(24.0))
            .gap(px(6.0))
            .child(title)
            .child(view().flex_1().min_w(px(0.0)).child(slider(h, name, range, step, move || value.get(), move |e, v| set(e, v), Handle::commit)))
            .child(view().w(px(46.0)).flex_shrink_0().items_end().child(label(move || SharedString::from(show(value.get())), c::TEXT)))
    }
}

/// Only the slider. `done` is called when it is let go.
pub(crate) fn slider(
    h: Handle,
    name: &'static str,
    range: (f64, f64),
    step: f64,
    value: impl Fn() -> f64 + 'static,
    set: impl Fn(&mut VideoEditor, f64) + 'static,
    done: impl Fn(Handle) + 'static,
) -> impl IntoElement {
    let t = h.t;
    nsh_base::slider()
        .accessibility_label(name)
        .min(range.0)
        .max(range.1)
        .step(step)
        .value(move || Some(SliderValue::Single(value())))
        .on_change(move |v: &SliderValue| h.run(|e| set(e, v.end())))
        .on_change_end(move |_: &SliderValue| done(h))
        .track_class("h-6 justify-center")
        .indicator_class("h-1 rounded-full")
        .indicator_style(|s| s.bg(c::FIELD_BORDER.to_hsla()))
        .range_class("rounded-full")
        .range_style(move |s| s.bg(t.accent()))
        .thumb_class("size-3 rounded-full")
        .thumb_style(|s| s.bg(c::TEXT.to_hsla()))
}

/// A row with a name on the left and a control on the right.
pub(crate) fn row(name: impl IntoReactive<SharedString> + 'static, control: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .min_h(px(24.0))
        .gap(px(8.0))
        .child(view().flex_1().min_w(px(0.0)).child(label(name, c::TEXT_DIM)))
        .child(control)
}

/// A check box with its name.
pub(crate) fn check_row(h: Handle, name: &'static str, on: impl Fn(&mut VideoEditor) -> bool + 'static, enabled: impl Fn(&mut VideoEditor) -> bool + 'static, toggle: impl Fn(&mut VideoEditor) + 'static) -> View {
    let state = h.memo(move |e| (on(e), enabled(e)));
    let mark = move || if state.get().0 { themed_icon_source(sharex_icons::app::CHECK, c::WHITE) } else { ImageSrc::svg_markup("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'></svg>") };
    view().min_h(px(24.0)).flex_row().items_center().child(
        view()
            .role(AccessibilityRole::Checkbox)
            .label(name)
            .accessibility_state(move || AccessibilityState { checked: Some(if state.get().0 { Checked::True } else { Checked::False }), ..Default::default() })
            .disabled(move || !state.get().1)
            .on_press(move || h.run(&toggle))
            .flex_row()
            .items_center()
            .gap(px(7.0))
            .opacity(move || if state.get().1 { 1.0_f32 } else { 0.45 })
            .child(
                view()
                    .size(px(14.0))
                    .items_center()
                    .justify_center()
                    .rounded(px(2.0))
                    .border_1()
                    .border_color(move || if state.get().0 { h.t.accent_border() } else { c::BUTTON_BORDER.to_hsla() })
                    .bg(move || if state.get().0 { h.t.accent() } else { c::FIELD.to_hsla() })
                    .child(svg(mark).size(px(10.0))),
            )
            .child(label(name, c::TEXT)),
    )
}

/// A list of choices, shown by the name of the one that is on.
pub(crate) fn choice(h: Handle, name: &'static str, items: Vec<String>, current: impl Fn(&mut VideoEditor) -> usize + 'static, set: impl Fn(&mut VideoEditor, usize) + 'static) -> View {
    let current = h.memo(current);
    let shown: Rc<Vec<String>> = Rc::new(items);
    let names = shown.clone();
    let set = Rc::new(set);
    view().flex_shrink(1.0).child(
        nsh_base::button()
            .accessibility_label(name)
            .on_press(move || {
                let items = names.iter().enumerate().map(|(i, name)| {
                    let set = set.clone();
                    MenuItem::new(name.clone()).checked(current.get_untracked() == i).on_select(move || h.run(|e| set(e, i)))
                });
                h.popup(items.collect());
            })
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .h(px(24.0))
            .min_w(px(110.0))
            .px(px(8.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(c::FIELD_BORDER.to_hsla())
            .bg(c::FIELD.to_hsla())
            .hover(|s| s.bg(c::HOVER.to_hsla()))
            .child(label(move || SharedString::from(shown.get(current.get()).cloned().unwrap_or_default()), c::TEXT))
            .child(icon(sharex_icons::app::CHEVRON_DOWN, 10.0, c::TEXT_DIM)),
    )
}

pub(crate) fn place(point: Point<Points>) -> Place {
    (point.x.0, point.y.0)
}

/// Makes `over` take presses of the left button and follow them until they are let go, also outside it.
pub(crate) fn dragging(over: View, down: impl Fn(Place, Modifiers) + 'static, moved: impl Fn(Place) + 'static, up: impl Fn() + 'static) -> View {
    let from = stored(Cell::new((0.0, 0.0)));
    let up = Rc::new(up);
    let ended = up.clone();
    over.claim_touches(TouchClaim::on_start().ask(|request: &ClaimRequest| request.claim()))
        .keep_touches(true)
        .on_responder_grant(move |e: &ResponderEvent| {
            let at = place(e.location);
            from.with(|cell| cell.set(at));
            down(at, e.modifiers);
        })
        .on_responder_move(move |e: &ResponderEvent| {
            let from = from.with(|cell| cell.get());
            moved((from.0 + e.gesture.delta.x.0, from.1 + e.gesture.delta.y.0));
        })
        .on_responder_release(move |_: &ResponderEvent| up())
        .on_responder_terminate(move |_: &ResponderEvent| ended())
}
