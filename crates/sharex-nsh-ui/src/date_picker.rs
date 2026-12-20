//! A date range picker with the Accept and Dismiss buttons of `sharex-ui/src/date_picker.rs`: the calendar edits a
//! copy of the range, and only Accept changes the range it stands for.

use chrono::NaiveDate;
use nsh_base::{CalendarEntry, CalendarItemKind, DatePickerEvent, DateTime, PickedDate, button, date_picker};
use nsh_core::prelude::*;
use std::rc::Rc;

use crate::{ShareXTheme, icon};

const WEEKDAY_SHORT: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const MONTH_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn rgba_hex(c: sharex_theme::Rgba8) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

/// Human-readable label for a calendar cell (`render_item`).
pub fn calendar_item_label(entry: &CalendarEntry) -> String {
    match entry.kind {
        CalendarItemKind::Previous => "‹".to_owned(),
        CalendarItemKind::Next => "›".to_owned(),
        CalendarItemKind::MonthToggle => MONTH_NAMES
            .get((entry.value - 1) as usize)
            .copied()
            .unwrap_or("")
            .to_owned(),
        CalendarItemKind::YearToggle => entry.year.to_string(),
        CalendarItemKind::Weekday => WEEKDAY_SHORT
            .get(entry.value.rem_euclid(7) as usize)
            .copied()
            .unwrap_or("")
            .to_owned(),
        CalendarItemKind::Day | CalendarItemKind::Year => entry.value.to_string(),
        CalendarItemKind::Month => MONTH_SHORT
            .get((entry.value - 1) as usize)
            .copied()
            .unwrap_or("")
            .to_owned(),
    }
}

/// State-aware Tailwind classes for calendar items in the active light or dark palette.
pub fn calendar_item_class(palette: &sharex_theme::Palette) -> String {
    let accent = rgba_hex(palette.accent);
    let accent_fg = rgba_hex(palette.accent_foreground);
    let hover_bg = rgba_hex(palette.control_background_hover);
    let text = rgba_hex(palette.text);
    let border = rgba_hex(palette.accent_border);
    format!(
        "hover:bg-[{hover_bg}] \
         selected:bg-[{accent}] selected:text-[{accent_fg}] selected:font-semibold \
         data-range-middle:bg-[{accent}]/25 data-range-middle:text-[{text}] data-range-middle:font-normal data-range-middle:rounded-none \
         data-range-start:bg-[{accent}] data-range-start:text-[{accent_fg}] data-range-start:font-semibold data-range-start:rounded-l-[6px] data-range-start:rounded-r-none \
         data-range-end:bg-[{accent}] data-range-end:text-[{accent_fg}] data-range-end:font-semibold data-range-end:rounded-r-[6px] data-range-end:rounded-l-none \
         data-range-start:data-range-end:rounded-[6px] \
         data-range-preview-start:bg-[{accent}]/35 data-range-preview-end:bg-[{accent}]/35 data-range-preview-middle:bg-[{accent}]/20 \
         data-today:border data-today:border-[{accent}] data-today:font-semibold \
         data-outside:opacity-40 \
         focus-visible:border focus-visible:border-[{border}]"
    )
}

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
        .offset(px(4.0))
        .popup_style(move |s| {
            s.bg(t.bg_popup())
                .border_1()
                .border_color(t.border())
                .rounded(px(8.0))
                .p_3()
                .min_w(px(280.0))
        })
        .header_style(move |s| s.flex_row().items_center().justify_between().gap_1().mb_2())
        .month_style(move |s| s.gap_1())
        .row_style(move |s| s.gap_1())
        .item_style(move |s| {
            s.items_center()
                .justify_center()
                .min_w(px(34.0))
                .h(px(30.0))
                .rounded(px(6.0))
                .text_size(px(12.0))
                .text_color(t.text())
        })
        .item_class(move || Some(SharedString::from(calendar_item_class(&t.palette()))))
        .render_item(move |e: &CalendarEntry| {
            let label = calendar_item_label(e);
            match e.kind {
                CalendarItemKind::Weekday => text(label)
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || t.text_secondary())
                    .into_element(),
                CalendarItemKind::MonthToggle | CalendarItemKind::YearToggle => text(label)
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .into_element(),
                CalendarItemKind::Previous | CalendarItemKind::Next => {
                    text(label).text_size(px(15.0)).into_element()
                }
                CalendarItemKind::Day | CalendarItemKind::Month | CalendarItemKind::Year => {
                    text(label).into_element()
                }
            }
        })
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
                .pt_2()
                .mt_2()
                .border_t_1()
                .border_color(move || t.separator())
                .child(flyout_button(accept_label, sharex_icons::app::CHECK, accept))
                .child(flyout_button(dismiss_label, sharex_icons::app::CLOSE, dismiss)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: CalendarItemKind, value: i32, year: i32) -> CalendarEntry {
        let mut e = CalendarEntry::default();
        e.kind = kind;
        e.value = value;
        e.year = year;
        e
    }

    #[test]
    fn calendar_item_labels_format_weekdays_months_and_navigation() {
        let weekdays: Vec<String> = (0..7)
            .map(|d| calendar_item_label(&entry(CalendarItemKind::Weekday, d, 0)))
            .collect();
        assert_eq!(weekdays, vec!["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]);
        assert_eq!(calendar_item_label(&entry(CalendarItemKind::MonthToggle, 12, 2026)), "December");
        assert_eq!(calendar_item_label(&entry(CalendarItemKind::MonthToggle, 1, 2026)), "January");
        assert_eq!(calendar_item_label(&entry(CalendarItemKind::Month, 12, 2026)), "Dec");
        assert_eq!(calendar_item_label(&entry(CalendarItemKind::YearToggle, 0, 2026)), "2026");
        assert_eq!(calendar_item_label(&entry(CalendarItemKind::Day, 18, 2026)), "18");
        assert_eq!(calendar_item_label(&entry(CalendarItemKind::Previous, 0, 0)), "‹");
        assert_eq!(calendar_item_label(&entry(CalendarItemKind::Next, 0, 0)), "›");
    }

    #[test]
    fn calendar_item_class_includes_range_selected_and_today_tokens_in_both_themes() {
        for palette in [sharex_theme::Palette::dark(), sharex_theme::Palette::light()] {
            let class = calendar_item_class(&palette);
            for token in [
                "selected:bg-",
                "data-range-start:bg-",
                "data-range-middle:bg-",
                "data-range-end:bg-",
                "data-today:border",
                "data-outside:opacity-40",
            ] {
                assert!(class.contains(token), "missing {token} in {class}");
            }
        }
    }
}
