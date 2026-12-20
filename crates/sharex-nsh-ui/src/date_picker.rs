//! A date range picker with the Accept and Dismiss buttons of `sharex-ui/src/date_picker.rs`: the calendar edits a
//! copy of the range, and only Accept changes the range it stands for.

use chrono::NaiveDate;
use nsh_base::{DatePickerEvent, DateTime, PickedDate, button, date_picker};
use nsh_core::prelude::*;
use std::rc::Rc;

use crate::{ShareXTheme, icon};

/// The two ends of a range as a picker value, or none.
fn range_value(from: NaiveDate, to: NaiveDate) -> DateTime {
    DateTime::from((from, to))
}

/// The dates of a complete range the calendar reports, else none (the first press of a range is only its start).
pub fn picked_range(value: DateTime) -> Option<(NaiveDate, NaiveDate)> {
    match value {
        DateTime::Range(Some(a), Some(b)) => Some((a.date(), b.date())),
        _ => None,
    }
}

/// A button showing `from → to`, which opens a calendar to pick both days. The calendar keeps its picks pending:
/// Accept hands them to `on_apply` and closes it, Dismiss (or Escape, or a press outside) drops them.
pub fn date_range_picker(
    t: ShareXTheme,
    from: impl Fn() -> NaiveDate + Copy + 'static,
    to: impl Fn() -> NaiveDate + Copy + 'static,
    on_apply: impl Fn(NaiveDate, NaiveDate) + Copy + 'static,
) -> impl IntoElement {
    let (accept_label, dismiss_label) = crate::controls::date_picker_labels();
    let open = signal(false);
    // What the calendar shows: the range, then what is picked in it until Accept.
    let pending = signal(range_value(from(), to()));
    let reset = move || pending.set(range_value(from(), to()));

    let flyout_button = move |label: &'static str, key: &'static str, on_press: Rc<dyn Fn()>| {
        button()
            .accessibility_label(label)
            .on_press(move || on_press())
            .flex_row()
            .items_center()
            .justify_center()
            .flex_1()
            .h(px(32.0))
            .rounded(px(4.0))
            .bg(move || t.control_bg())
            .border_1()
            .border_color(move || t.control_border())
            .child(view().text_color(move || t.text()).child(icon(key, 14.0)))
    };
    let accept: Rc<dyn Fn()> = Rc::new(move || {
        if let Some((a, b)) = picked_range(pending.get_untracked()) {
            on_apply(a, b);
        }
        open.set(false);
    });
    let dismiss: Rc<dyn Fn()> = Rc::new(move || {
        reset();
        open.set(false);
    });

    date_picker()
        .range(true)
        .accessibility_label(move || Some(SharedString::from(format!("{} → {}", from(), to()))))
        .value(move || pending.get())
        .open(move || Some(open.get()))
        .trigger(
            view()
                .flex_row()
                .items_center()
                .h(px(32.0))
                .px_3()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .child(text(move || format!("{} → {}", from(), to())).text_size(px(12.0)).text_color(move || t.text())),
        )
        .on_change(move |v: &PickedDate| pending.set(v.value))
        .on_open_change(move |e: &DatePickerEvent| {
            if let DatePickerEvent::OpenChange(next, reason) = e {
                // A pick asks to close it, which it does not: only Accept and Dismiss do.
                if *reason == nsh_base::OpenChangeReason::Select {
                    return;
                }
                if *next {
                    reset();
                }
                open.set(*next);
            }
        })
        .footer(
            view()
                .flex_row()
                .gap_2()
                .p_2()
                .child(flyout_button(accept_label, sharex_icons::app::CHECK, accept))
                .child(flyout_button(dismiss_label, sharex_icons::app::CLOSE, dismiss)),
        )
}
