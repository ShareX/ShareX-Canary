//! The frame of a multi-line `TextBox` ([`text_area_box`]), and where its text sits when the box is taller than the
//! text: the box's `VerticalContentAlignment` ([`VerticalContent`]).
//!
//! What the C# app does (Avalonia 12.1.6 and Fluent, decompiled): the `TextBox` template's `PART_ScrollViewer` fills
//! the box inside its padding, and holds a panel with the `TextPresenter` (and the placeholder), whose
//! `VerticalAlignment` is bound to the box's `VerticalContentAlignment`. The presenter is as tall as its lines
//! (`MeasureOverride` returns the `TextLayout`'s height, one line for empty text), so:
//! - `Top` puts the first line at the top of the box. Most of ShareX's multi-line boxes set it, by attribute or class.
//! - `Center`, ShareX's `TextBox` style's default (`ControlStyles.axaml`), puts the lines in the middle of the room
//!   inside the padding, and an empty box's caret in the middle too. As lines are added the text grows evenly up and
//!   down. Once the lines are taller than that room the presenter fills it, the first line is at the top, and the
//!   scroll viewer scrolls. A box with a `MinHeight` and no `Height` in a scroll viewer (Custom uploader settings'
//!   Request data) grows with its lines instead, and its section scrolls.
//! - The scroll viewer, not the presenter, takes a press in the room above or below centred lines: `TextBox` places
//!   the caret at the nearest point of the text (`TextLayout.HitTestPoint` takes the first or last line), as a press
//!   beside a short line does. A press in the padding focuses the box and leaves the caret ([`crate::text_menu`]).
//! - A caret that moves out of view is brought into it (`TextPresenter` asks its ancestors to bring the caret's line
//!   into view), so typing past the bottom of a box that grew scrolls its section along.
//!
//! Measured on the reference (#650), Request data (MinHeight 300, padding 7,4, Cascadia Mono 14, 16.27px lines): one
//! line's caret at y=439..455 in a 290px room from y=303, the text centred up to 17 lines, and the box 303, 320, 336
//! and 499 high for 18, 19, 20 and 30 lines.
//!
//! A box that doesn't wrap (`TextWrapping="NoWrap"`, Request data) scrolls sideways in that `PART_ScrollViewer`, so its
//! horizontal bar lies along the bottom of the room inside the padding, under the centred lines, not under the last
//! line ([`SidewaysBar`]). With "Always expand scroll bars" off it lies over the room's bottom 16px and the lines stay
//! centred in the whole room; with it on, the bar takes a 16px row of its own (`AllowAutoHide=False`), so the lines are
//! centred above it and a box that grew is 16px taller. The wheel over the room scrolls sideways as over the lines:
//! a horizontal wheel, or the wheel with Shift and no other modifier, when the lines are wider than the room
//! (`ScrollContentPresenter` swaps the delta only when `KeyModifiers == Shift`); the plain wheel, Ctrl+wheel and
//! Ctrl+Shift+wheel go on to the section, 50px a notch ([`sideways_wheel`], #918). Measured on the reference (#673): with lines
//! wider than the room, the collapsed thumb at y=589..590 in the box 298..597, and the expanded row at y=577..592.
//!
//! Every box clips its text at that `PART_ScrollViewer`, inside its padding, and draws its bars there too, so a line
//! that runs off sideways stops at the padding ([`clipped`], #726). Measured on the reference: History statistics
//! (padding 8) clips at x=358..940 in the box 349..950, the Debug log (padding 9) at 23..826 in 13..836, and the
//! syntax test's Response text (padding 7) at 225..890, its horizontal bar 225..890 and its thumb at the end reaching
//! the end of its track.

use crate::fields::text_box_for;
use gpui::base::input::EditorScrollbarContext;
use gpui::component::input::TextareaState;
use gpui::component::scroll::ScrollbarHandle;
use gpui::{
    div, point, prelude::FluentBuilder as _, px, size, AnyElement, App, AvailableSpace, Bounds, Context, Div, Element, ElementId,
    Entity, EntityId, Focusable as _, GlobalElementId, InspectorElementId, InteractiveElement as _, IntoElement, LayoutId,
    ParentElement as _, Pixels, Point, Size, Styled as _, Window,
};
use sharex_theme::Palette;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Where a multi-line `TextBox`'s text sits when the box is taller than its lines: its `VerticalContentAlignment`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerticalContent {
    /// The first line at the top of the box, and the text area filling it.
    #[default]
    Top,
    /// The lines in the middle of the box, and the box growing with them once they are taller than it.
    Center,
}

/// The scroll range GPUI Kit last laid out for each [`centred`] state, by the state's entity: the frame draws the
/// box's bar ([`SidewaysBar`]), as the text area is only as tall as its lines.
#[derive(Default)]
struct CentredBars(HashMap<EntityId, Slot>);

impl gpui::Global for CentredBars {}

type Slot = Rc<RefCell<Option<EditorScrollbarContext>>>;

/// A text area state for a [`VerticalContent::Center`] box: as tall as its lines (wrapped lines too), so the box can
/// centre it and grow with it. Make it inside the state's `cx.new`. It never scrolls up and down (it grows), and a
/// box that doesn't wrap (`soft_wrap(false)`) gets its horizontal bar from [`text_area_box`], at the bottom of the
/// box's room, so don't also give it [`crate::scroll_bar::text_area`].
pub fn centred(state: TextareaState, cx: &mut Context<TextareaState>) -> TextareaState {
    let slot = Slot::default();
    let id = cx.entity_id();
    cx.default_global::<CentredBars>().0.insert(id, slot.clone());
    cx.on_release(move |_, cx| {
        if cx.has_global::<CentredBars>() {
            cx.global_mut::<CentredBars>().0.remove(&id);
        }
    })
    .detach();
    let mut state = state.auto_grow(1, usize::MAX);
    state.set_scrollbar_renderer(Some(Rc::new(move |bars: EditorScrollbarContext, _: &mut Window, _: &mut App| {
        *slot.borrow_mut() = Some(bars);
        gpui::Empty.into_any_element()
    })));
    state
}

/// A multi-line `TextBox` frame ([`text_box_for`], with its focused look and its padding as a press target) holding
/// `text_area`, the [`crate::text_menu::textarea`] of `state`, laid out as `alignment` says. Set the box's padding
/// and size on what this returns.
///
/// - [`VerticalContent::Top`]: give the text area `h_full`, and the box a height; the text area scrolls inside it,
///   [`clipped`] at its text's edges. `size` is the text area's GPUI Kit size.
/// - [`VerticalContent::Center`]: make `state` with [`centred`], give the text area no height, and the box a
///   `min_h` (no `h`): the lines sit in the middle, and the box grows with them past its minimum height. `size` is
///   the text area's GPUI Kit size, whose editor padding at the left and right of the text is padding too, so a
///   press above or below it there focuses the box and leaves the caret as a press in the box's padding does. Use
///   `Size::XSmall`, which pads no editor above or below the text, and put the box's padding on the frame.
///   The text area is clipped at the text's edges (inside that editor padding), and so are the hitboxes the
///   [`crate::text_menu`] wrapper adds; a right press anywhere in the box still opens its menu through the frame, but a
///   code menu's open on a left release counts only presses on the lines.
///
/// `wraps` says whether the text area wraps its lines (`soft_wrap`): then they wrap at the room's edge inside the
/// editor padding, as C#'s lines wrap at its scroll viewer's edge ([`wrap_room`], #1636), while its text reads left to
/// right ([`overhang`]).
#[allow(clippy::too_many_arguments)]
pub fn text_area_box(
    state: &Entity<TextareaState>,
    alignment: VerticalContent,
    size: gpui::component::Size,
    wraps: bool,
    enabled: bool,
    p: &Palette,
    text_area: impl IntoElement,
    cx: &App,
) -> Div {
    let frame = text_box_for(&state.focus_handle(cx), enabled, p);
    let overhang = if wraps { overhang(state, cx) } else { 0.0 };
    match alignment {
        VerticalContent::Top => frame.items_start().child(clip_frame(size, overhang, text_area)),
        VerticalContent::Center => {
            let inset = size.input_px();
            // Above and below the text: the room a press places the caret from, at the nearest point of the text.
            // They are the text area's siblings, so a press on the text area (its editor padding too) isn't theirs.
            let room = move || crate::text_menu::beside_text(div().flex_1().flex_basis(px(0.0)).mx(inset).when(enabled, |d| d.cursor_text()));
            let bars = cx.try_global::<CentredBars>().and_then(|b| b.0.get(&state.entity_id()).cloned());
            // The last frame's overflow: the bar's own row while it always stays expanded.
            let overflows = bars.as_ref().is_some_and(|b| b.borrow().as_ref().is_some_and(Sideways::overflows));
            let reserved = crate::scroll_bar::reserved_space(crate::Theme::get(cx).always_expand_scroll_bars, overflows);
            let wheel_state = state.clone();
            let wheel_bars = bars.clone();
            frame
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .self_stretch()
                        .relative()
                        .flex()
                        .flex_col()
                        .pb(px(reserved))
                        .child(room())
                        // Clipped at the text's own edges, inside the editor padding, as the C# scroll viewer clips a
                        // line that runs off sideways at the box's padding; a press on that padding is the frame's.
                        // A text area that wraps runs GPUI Kit's wrap margin past the clip too ([`wrap_room`]).
                        .child(div().flex_none().mx(inset).overflow_hidden().child(div().ml(-inset).mr(-inset - px(overhang)).child(text_area)))
                        .child(room())
                        .when_some(bars, |d, bars| d.child(SidewaysBar { state: state.clone(), bars, inset, reserved: reserved > 0.0 }))
                        .child(vertical_notch_mark())
                        // Over the room too, as the scroll viewer fills it; over the lines GPUI Kit takes it first.
                        .on_scroll(move |e, _, cx| {
                            let Some(bars) = wheel_bars.as_ref().and_then(|b| b.borrow().clone()) else { return };
                            let Some(line_height) = wheel_state.read(cx).line_height() else { return };
                            let delta = e.delta.pixel_delta(line_height);
                            let step = WheelStep {
                                delta: (f32::from(delta.x), f32::from(delta.y)),
                                lines: matches!(e.delta, gpui::ScrollDelta::Lines(_)),
                                shift: e.modifiers.shift,
                                shift_only: e.modifiers == gpui::Modifiers::shift(),
                            };
                            // On the live offset, as GPUI Kit's own wheel and the bar do, so the steps of one frame add up.
                            let offset = bars.offset();
                            if let Some(x) = sideways_wheel(f32::from(offset.x), step, Sideways::range(&bars)) {
                                cx.stop_propagation();
                                bars.set_offset(point(px(x), offset.y));
                                wheel_state.update(cx, |_, cx| cx.notify());
                            }
                        }),
                )
                .child(CaretReveal { state: state.clone() })
        }
    }
}

thread_local! {
    /// The editor padding (left and right, above and below) of the text area being prepainted inside a [`clipped`]
    /// frame, so [`crate::scroll_bar::text_area`] draws its bars inside the clip.
    static CLIP: Cell<Option<(Pixels, Pixels)>> = const { Cell::new(None) };
    /// How far the text area being prepainted inside a [`wrap_room`] runs past it at the right (0 outside one), so
    /// [`crate::scroll_bar::text_area`] draws its vertical bar at the room's edge.
    static OVERHANG: Cell<f32> = const { Cell::new(0.0) };
}

/// The editor padding of the [`clipped`] frame being prepainted, if any.
pub(crate) fn current_clip() -> Option<(Pixels, Pixels)> {
    CLIP.with(Cell::get)
}

/// How far the text area being prepainted runs past its [`wrap_room`] at the right, 0 outside one.
pub(crate) fn current_overhang() -> f32 {
    OVERHANG.with(Cell::get)
}

/// A multi-line text area of GPUI Kit `size` (its `with_size`), clipped at its text's edges: inside the editor
/// padding GPUI Kit keeps at its left and right (`input_px`) and above and below (`input_py`), as C#'s `TextBox` clips
/// at its `PART_ScrollViewer`, which sits inside the box's padding. A line that runs off, or a line scrolled half out
/// at the top or bottom, stops there instead of running on through the padding to the frame, and the bars of
/// [`crate::scroll_bar::text_area`] lie along the clip's edges, as the C# bars lie inside the padding.
///
/// Put it where the text area went: it fills its parent (`size_full`), as a `h_full` text area does. Give the text
/// area `h_full`. Presses and the wheel over the editor padding go to the frame (a press there focuses the box and
/// leaves the caret, [`crate::text_menu::frame`]), as over the C# padding. Every text area that doesn't wrap must be
/// drawn through this or [`text_area_box`] (`tests/no_wrap_text_clipped.rs`).
pub fn clipped(size: gpui::component::Size, text_area: impl IntoElement) -> TextClip {
    clip_frame(size, 0.0, text_area)
}

/// [`clipped`] for a text area that wraps its lines (`soft_wrap`): they wrap at the clip's right edge, as C#'s lines
/// wrap at its `PART_ScrollViewer`'s ([`wrap_room`], #1636), and its vertical bar lies along that edge. `state` is the
/// text area's ([`overhang`]).
pub fn clipped_wrapping(size: gpui::component::Size, state: &Entity<TextareaState>, text_area: impl IntoElement, cx: &App) -> TextClip {
    clip_frame(size, overhang(state, cx), text_area)
}

/// [`clipped`], with the text area running `overhang` past the clip at the right ([`clipped_wrapping`]).
fn clip_frame(size: gpui::component::Size, overhang: f32, text_area: impl IntoElement) -> TextClip {
    let (x, y) = (size.input_px(), size.input_py());
    let text = div().absolute().top(-y).bottom(-y).left(-x).right(-x - px(overhang)).flex().child(text_area);
    let clip = div().absolute().top(y).bottom(y).left(x).right(x).overflow_hidden().child(text);
    TextClip { inset: Some((x, y)), overhang, child: div().size_full().relative().child(clip).child(vertical_notch_mark()).into_any_element() }
}

/// A multi-line text area that wraps (`soft_wrap`, GPUI Kit's default) at the width of the room it is given, as C#'s
/// `TextBox` wraps at the width of its `PART_ScrollViewer`, inside the box's padding.
///
/// GPUI Kit wraps a text area's lines at its text's width less its `RIGHT_MARGIN` (10px, `gpui-base`
/// `input/base/element.rs`: `wrap_width = text_width - RIGHT_MARGIN`), the room it keeps past a line for the caret
/// when the text scrolls sideways, which a text that wraps never does. Its lines broke up to 10px earlier than the C#
/// lines, so a word that fits at the end of a C# line went on to the next one, and every line after it wrapped
/// differently (#1636). Here the text area runs that margin past the room at the right, so its lines end at the
/// room's edge, and its vertical bar ([`crate::scroll_bar::text_area`]) still lies at the room's edge, where it was.
///
/// Put it where the text area went, with the text area's editor padding (`input_px`) counted in the room as before,
/// and `state` the text area's: it fills its parent (`size_full`), as a `h_full` text area does, and a text area
/// without a height (one that grows with its lines) keeps its own. The text area keeps its full width (GPUI Kit's
/// default). It is clipped at the room, so the margin past it neither shows nor takes presses: they go to the box
/// around it ([`crate::text_menu`]). A text area that doesn't wrap goes through [`clipped`] instead, and one in a
/// clip of its own through [`clipped_wrapping`].
pub fn wrap_room(state: &Entity<TextareaState>, text_area: impl IntoElement, cx: &App) -> TextClip {
    let overhang = overhang(state, cx);
    // Block layout: a child without a width fills its parent less its margins, so a negative one widens it.
    let text = div().h_full().mr(px(-overhang)).child(text_area);
    TextClip { inset: None, overhang, child: div().size_full().overflow_x_hidden().child(text).into_any_element() }
}

/// How far a wrapping text area runs past its room ([`wrap_room`]): GPUI Kit's [`WRAP_MARGIN`], or nothing while its
/// text has a paragraph that reads right to left. GPUI Kit lines such a paragraph up with the right edge of the
/// text area, which would then be past the room, so the box keeps GPUI Kit's margin (its lines wrap up to 10px early)
/// rather than draw them into its padding or cut them off.
fn overhang(state: &Entity<TextareaState>, cx: &App) -> f32 {
    // By bidi class, read in place: a block range took the byte-order mark (U+FEFF) for Arabic, and `value()` copies
    // the whole text on every frame.
    if state.read(cx).text().chunks().any(crate::bidi::has_right_to_left) { 0.0 } else { WRAP_MARGIN }
}

/// Whether GPUI moved a vertical wheel notch onto x although Avalonia keeps it vertical: a line step with Shift and
/// another modifier (Ctrl+Shift). GPUI reports a horizontal wheel with those modifiers the same way, so that one goes
/// vertical too.
fn vertical_notch_on_x(delta: gpui::ScrollDelta, modifiers: gpui::Modifiers) -> bool {
    matches!(delta, gpui::ScrollDelta::Lines(p) if p.y == 0.0 && p.x != 0.0) && modifiers.shift && modifiers != gpui::Modifiers::shift()
}

/// Over a text box: marks a Ctrl+Shift notch over it ([`vertical_notch_on_x`]) passed on, as GPUI Kit's text area takes
/// it sideways and keeps it from the viewers around it even where its text can't move that way. The box's own bar, or
/// else a viewer around it, then takes the notch vertically ([`crate::scroll_bar::pass_on_wheel`], #918).
fn vertical_notch_mark() -> impl IntoElement {
    gpui::canvas(
        |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
        |_, hitbox, window, _| {
            window.on_mouse_event(move |e: &gpui::ScrollEvent, phase, window, cx| {
                if phase.capture() && vertical_notch_on_x(e.delta, e.modifiers) && hitbox.should_handle_scroll(window) {
                    crate::scroll_bar::pass_on_wheel(e, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// See [`clipped`] and [`wrap_room`]: lays its child out and paints it as it is, and tells the text area's bar renderer
/// the clip and the overhang while the child is prepainted (GPUI Kit draws its bar as a child of the text area).
pub struct TextClip {
    inset: Option<(Pixels, Pixels)>,
    overhang: f32,
    child: AnyElement,
}

impl Element for TextClip {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        let outer = CLIP.with(|c| c.replace(self.inset));
        let outer_overhang = OVERHANG.with(|c| c.replace(self.overhang));
        self.child.prepaint(window, cx);
        CLIP.with(|c| c.set(outer));
        OVERHANG.with(|c| c.set(outer_overhang));
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        self.child.paint(window, cx);
    }
}

/// A wheel step as GPUI hands it out: its pixels (x then y, from its lines or a touchpad's pixels), whether it came in
/// lines (a wheel's notches), and the modifiers held.
#[derive(Clone, Copy, Debug)]
struct WheelStep {
    delta: (f32, f32),
    lines: bool,
    shift: bool,
    shift_only: bool,
}

/// The sideways offset after a wheel `step` over a centred box whose text scrolls `range` pixels sideways, scrolled by
/// `offset` (0 or less); none when the step isn't the box's and goes on to the section around it.
///
/// The box's `PART_ScrollViewer` never scrolls up and down (the box grows), so it takes only a sideways step that moves
/// its text (`ScrollContentPresenter.OnPointerWheelChanged`): a horizontal wheel, or the wheel with Shift and no other
/// modifier, which Avalonia turns sideways. GPUI moves every vertical notch made with Shift onto x, other modifiers held
/// or not, so a line step on x with Shift and another modifier (Ctrl+Shift) is a vertical notch, which the section
/// takes. A notch at the end of the text, or any step over text that fits, leaves the event unhandled, and the section
/// takes it. A touchpad's step at the end stays the box's, as GPUI Kit keeps it over the lines: the section would take
/// its sideways pixels as up or down. The step is GPUI's pixels; the box's bar then makes a notch 50px
/// ([`crate::scroll_bar`]).
fn sideways_wheel(offset: f32, step: WheelStep, range: f32) -> Option<f32> {
    let (dx, dy) = step.delta;
    // GPUI's Ctrl+Shift notch on x ([`vertical_notch_on_x`]).
    if step.lines && step.shift && !step.shift_only && dy == 0.0 {
        return None;
    }
    if range <= 0.0 || dy.abs() >= dx.abs() {
        return None;
    }
    let next = (offset + dx).clamp(-range, 0.0);
    (next != offset || !step.lines).then_some(next)
}

/// A centred box's horizontal scroll: the text area's own range (GPUI Kit's), with the bar along the bottom of the
/// box's room inside its padding rather than of the text area. The C# `ScrollViewer` is inside the box's padding,
/// which the frame's padding and the editor padding (`inset`, at each side) make up together.
#[derive(Clone)]
struct Sideways {
    bars: EditorScrollbarContext,
    room: Bounds<Pixels>,
    inset: Pixels,
}

impl Sideways {
    /// How far the text scrolls sideways (GPUI Kit clamps its offset to this).
    fn range(bars: &EditorScrollbarContext) -> f32 {
        if !bars.axis().has_horizontal() {
            return 0.0;
        }
        editor_range(f32::from(bars.content_size().width), f32::from(bars.viewport_bounds().size.width))
    }

    fn overflows(bars: &EditorScrollbarContext) -> bool {
        Self::range(bars) > 0.0
    }
}

/// GPUI Kit's `RIGHT_MARGIN`, which its text area adds to the width it hands its bar on top of the 10px it already
/// keeps past a line that runs off (`EditorScrollbarLayout::new`).
const BAR_MARGIN: f32 = 10.0;

/// GPUI Kit's `RIGHT_MARGIN` again, which it takes off the text's width to wrap the lines ([`wrap_room`]).
pub const WRAP_MARGIN: f32 = BAR_MARGIN;

/// The text area's sideways range from the `content` width and `viewport` width it hands its bar: their difference less
/// [`BAR_MARGIN`], the scroll limit the text area itself clamps to.
pub(crate) fn editor_range(content: f32, viewport: f32) -> f32 {
    (content - viewport - BAR_MARGIN).max(0.0)
}

/// The bar's viewport: the room less `inset` at each side, down the whole room.
fn sideways_viewport(room: Bounds<Pixels>, inset: Pixels) -> Bounds<Pixels> {
    Bounds::new(point(room.origin.x + inset, room.origin.y), size((room.size.width - inset * 2.0).max(px(0.0)), room.size.height))
}

impl ScrollbarHandle for Sideways {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        sideways_viewport(self.room, self.inset)
    }

    fn offset(&self) -> Point<Pixels> {
        point(self.bars.offset().x, px(0.0))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.bars.set_offset(point(offset.x, self.bars.offset().y));
    }

    /// The bar's viewport and the text area's range, so the thumb maps onto GPUI Kit's offsets.
    fn content_size(&self) -> Size<Pixels> {
        let viewport = self.viewport_bounds().size;
        size(viewport.width + px(Self::range(&self.bars)), viewport.height)
    }
}

/// The horizontal bar of a [`VerticalContent::Center`] box, along the bottom of the room it fills (the frame inside
/// its padding), drawn over the lines and the room after the text area has laid out its scroll range this frame.
struct SidewaysBar {
    state: Entity<TextareaState>,
    bars: Slot,
    /// The editor padding at each side of the text, inside the room.
    inset: Pixels,
    /// Whether this frame's layout kept the bar's row (it always stays expanded and the text overflowed last frame).
    reserved: bool,
}

impl Element for SidewaysBar {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::NamedInteger("sharex-sideways-bar".into(), self.state.entity_id().as_u64()))
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        // The whole room, padding included (an absolute child's box is its parent's padding box).
        let style = crate::element::cover_style();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, room: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let bars = self.bars.borrow().clone()?;
        let overflows = Sideways::overflows(&bars);
        let always = crate::Theme::get(cx).always_expand_scroll_bars;
        if (crate::scroll_bar::reserved_space(always, overflows) > 0.0) != self.reserved {
            // The room was laid out with the last frame's overflow; lay it out again.
            let view = window.current_view();
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        if !bars.axis().has_horizontal() {
            return None;
        }
        // Drawn while the text fits too: the bar then shows nothing and forgets the pointer, as a bar that goes away does.
        let mut bar = crate::scroll_bar::horizontal(&Sideways { bars, room, inset: self.inset }).into_any_element();
        bar.prepaint_as_root(room.origin, size(AvailableSpace::MinContent, AvailableSpace::MinContent), window, cx);
        Some(bar)
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), bar: &mut Option<AnyElement>, window: &mut Window, cx: &mut App) {
        if let Some(bar) = bar {
            bar.paint(window, cx);
        }
    }
}

/// Where a text box's caret is, what is selected and how long its text is: a caret that moves (typing moves it too,
/// and Enter over a selected character moves it to the next line without changing its offset or the length) comes
/// into view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Caret {
    offset: usize,
    selection: (usize, usize),
    len: usize,
}

/// Whether the caret should come into view: it moved, or the text changed, since the last frame, in a box that has
/// the focus. The first frame a box is drawn in moves nothing.
fn reveals(last: Option<Caret>, now: Caret, focused: bool) -> bool {
    focused && last.is_some_and(|last| last != now)
}

/// The line the caret is on, `caret` being the bounds GPUI Kit gives for the empty range at the caret (its top left,
/// a line high): the whole width of the text area from the caret's line, as `TextBox` brings the caret's line into
/// view in its section.
fn caret_line(caret: Bounds<Pixels>, text_area: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(gpui::point(text_area.origin.x, caret.origin.y), gpui::size(text_area.size.width, caret.size.height))
}

/// Brings the caret of a growing text box into view in its [`crate::focus::scroll_viewer`] when it moves. Its last
/// child, so the text area has been laid out for this frame when it runs.
struct CaretReveal {
    state: Entity<TextareaState>,
}

impl Element for CaretReveal {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::NamedInteger("sharex-caret-reveal".into(), self.state.entity_id().as_u64()))
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let style = crate::element::absolute_style();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, id: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        let Some(id) = id else { return };
        let state = self.state.read(cx);
        let selection = state.selected_range();
        let now = Caret { offset: state.cursor(), selection: (selection.start, selection.end), len: state.text().len() };
        let focused = state.focus_handle(cx).is_focused(window);
        let last = window.with_element_state::<Option<Caret>, _>(id, |last, _| (last.flatten(), Some(now)));
        if !reveals(last, now, focused) {
            return;
        }
        let state = self.state.read(cx);
        // The text area's own bounds (`text_bounds` moves with a horizontal scroll).
        let text_area = state.input_bounds();
        if let Some(caret) = state.range_to_bounds(&(now.offset..now.offset))
            && text_area.size.width > px(0.0)
        {
            crate::focus::bring_into_view(caret_line(caret, text_area), window);
        }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), _: &mut Window, _: &mut App) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caret_comes_into_view_when_it_moves_in_a_focused_box() {
        let at = |offset, len| Caret { offset, selection: (offset, offset), len };
        // Typing moves the caret and lengthens the text.
        assert!(reveals(Some(at(3, 10)), at(4, 11), true));
        // An arrow key moves the caret only.
        assert!(reveals(Some(at(3, 10)), at(9, 10), true));
        // Delete changes the text under a caret that stays.
        assert!(reveals(Some(at(3, 10)), at(3, 9), true));
        // Nothing moved: the user may have scrolled the section away, and it stays there.
        assert!(!reveals(Some(at(3, 10)), at(3, 10), true));
        // A box without the focus, or the first frame it is drawn in, moves nothing.
        assert!(!reveals(Some(at(3, 10)), at(4, 11), false));
        assert!(!reveals(None, at(4, 11), true));
        // Enter over a selected character: the caret goes to the next line, at the same offset in a text as long.
        let selected = Caret { offset: 4, selection: (3, 4), len: 10 };
        assert!(reveals(Some(selected), at(4, 10), true));
    }

    #[test]
    fn the_caret_line_spans_the_text_area() {
        let caret = Bounds::new(point(px(400.0), px(700.0)), size(px(0.0), px(16.27)));
        let text_area = Bounds::new(point(px(297.0), px(303.0)), size(px(782.0), px(488.0)));
        assert_eq!(caret_line(caret, text_area), Bounds::new(point(px(297.0), px(700.0)), size(px(782.0), px(16.27))));
    }

    #[test]
    fn the_sideways_bar_lies_along_the_bottom_of_the_room() {
        // Request data: the room inside the frame's 3px padding is 293..1083 by 302..592, and the text sits 4px of
        // editor padding in from each side, so the bar spans 297..1079 as the C# scroll viewer does (inside 7px).
        let room = Bounds::new(point(px(293.0), px(302.0)), size(px(790.0), px(290.0)));
        let viewport = sideways_viewport(room, px(4.0));
        assert_eq!(viewport, Bounds::new(point(px(297.0), px(302.0)), size(px(782.0), px(290.0))));
        // The bar shows once the text scrolls, at the room's bottom, across the text without the padding.
        let [v, h, corner] = crate::scroll_bar::layout(viewport, size(px(782.0 + 800.0), px(290.0)), false, true);
        assert_eq!((v, corner), (None, None));
        assert_eq!(h, Some(Bounds::new(point(px(297.0), px(576.0)), size(px(782.0), px(16.0)))));
        assert_eq!(crate::scroll_bar::layout(viewport, size(px(782.0), px(290.0)), false, true)[1], None);
    }

    #[test]
    fn right_to_left_text_keeps_the_kits_margin() {
        use crate::bidi::has_right_to_left as has_rtl;
        assert!(!has_rtl("Two column layout, 12.5 \u{2014} caf\u{e9}"));
        assert!(has_rtl("Line\n\u{5E9}\u{5DC}\u{5D5}\u{5DD}"));
        assert!(has_rtl("\u{645}\u{631}\u{62D}\u{628}\u{627}"));
        // A byte-order mark at the start of pasted JSON is not Arabic.
        assert!(!has_rtl("\u{FEFF}{\"a\": 1}"));
    }

    #[test]
    fn the_range_is_the_text_areas_own_scroll_limit() {
        // A line 5px past the 782px viewport: GPUI Kit keeps 10px past it (797) and hands its bar 10px more (807).
        assert_eq!(editor_range(807.0, 782.0), 15.0);
        // A line that fits hands over its own width plus the margin, and doesn't scroll.
        assert_eq!(editor_range(792.0, 782.0), 0.0);
        assert_eq!(editor_range(700.0, 782.0), 0.0);
    }

    /// A wheel notch down as GPUI hands it out on Windows: 3 lines of 16px, moved onto x with Shift (3 characters).
    fn notch(shift: bool, ctrl: bool) -> WheelStep {
        let delta = if shift { (-48.0, 0.0) } else { (0.0, -48.0) };
        WheelStep { delta, lines: true, shift, shift_only: shift && !ctrl }
    }

    #[test]
    fn the_wheel_scrolls_sideways_over_the_room_only_when_the_text_is_wider() {
        // A horizontal step (or Shift, which GPUI turns into one) of 48px, with text that scrolls 819px.
        let tilt = |dx| WheelStep { delta: (dx, 0.0), lines: true, shift: false, shift_only: false };
        assert_eq!(sideways_wheel(0.0, tilt(-48.0), 819.0), Some(-48.0));
        assert_eq!(sideways_wheel(-48.0, tilt(48.0), 819.0), Some(0.0));
        assert_eq!(sideways_wheel(0.0, notch(true, false), 819.0), Some(-48.0));
        // Clamped at the end.
        assert_eq!(sideways_wheel(-800.0, tilt(-48.0), 819.0), Some(-819.0));
        // A step that moves nothing at either end goes on to the section, as Avalonia leaves it unhandled.
        assert_eq!(sideways_wheel(0.0, tilt(48.0), 819.0), None);
        assert_eq!(sideways_wheel(-819.0, notch(true, false), 819.0), None);
        // Any step while the text fits goes on to the section.
        assert_eq!(sideways_wheel(0.0, tilt(-48.0), 0.0), None);
        assert_eq!(sideways_wheel(0.0, notch(true, false), 0.0), None);
    }

    #[test]
    fn a_ctrl_shift_notch_is_marked_vertical() {
        use gpui::{Modifiers, ScrollDelta};
        let ctrl_shift = Modifiers { control: true, shift: true, ..Modifiers::default() };
        // GPUI's Ctrl+Shift notch, up or down, on x.
        assert!(vertical_notch_on_x(ScrollDelta::Lines(point(3.0, 0.0)), ctrl_shift));
        assert!(vertical_notch_on_x(ScrollDelta::Lines(point(-3.0, 0.0)), ctrl_shift));
        // Shift alone is sideways, and so are a touchpad's pixels; other modifiers leave a notch on y.
        assert!(!vertical_notch_on_x(ScrollDelta::Lines(point(3.0, 0.0)), Modifiers::shift()));
        assert!(!vertical_notch_on_x(ScrollDelta::Pixels(point(px(3.0), px(0.0))), ctrl_shift));
        assert!(!vertical_notch_on_x(ScrollDelta::Lines(point(0.0, 3.0)), Modifiers::control()));
        assert!(!vertical_notch_on_x(ScrollDelta::Lines(point(0.0, 3.0)), Modifiers::default()));
    }

    #[test]
    fn only_shift_alone_turns_the_wheel_sideways() {
        // Text that scrolls 819px, scrolled 100px: which of the box (Some) and the section (None) takes a notch down.
        // The plain wheel and Ctrl+wheel are vertical: the section.
        assert_eq!(sideways_wheel(-100.0, notch(false, false), 819.0), None);
        assert_eq!(sideways_wheel(-100.0, notch(false, true), 819.0), None);
        // Shift alone: the box, sideways.
        assert_eq!(sideways_wheel(-100.0, notch(true, false), 819.0), Some(-148.0));
        // Ctrl+Shift: GPUI put it on x, but `KeyModifiers == Shift` doesn't hold, so it stays vertical: the section
        // (#918).
        assert_eq!(sideways_wheel(-100.0, notch(true, true), 819.0), None);
        assert_eq!(sideways_wheel(0.0, notch(true, true), 819.0), None);
        // A touchpad's sideways swipe with Ctrl+Shift is still sideways: only a line step was moved by GPUI.
        let swipe = WheelStep { delta: (-30.0, 2.0), lines: false, shift: true, shift_only: false };
        assert_eq!(sideways_wheel(-100.0, swipe, 819.0), Some(-130.0));
        // At the end it stays the box's, so the section doesn't take its pixels as up or down.
        assert_eq!(sideways_wheel(-819.0, swipe, 819.0), Some(-819.0));
    }
}
