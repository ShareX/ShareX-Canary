//! The date range picker: the calendar edits a copy, Accept applies it, Dismiss drops it.

use chrono::NaiveDate;
use nsh_core::{geometry::{Points, Size}, prelude::*};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{ShareXTheme, date_range_picker};

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

#[component]
pub fn Host() -> impl IntoElement {
    let t = ShareXTheme::new(true);
    let from = signal(d(2026, 10, 10));
    let to = signal(d(2026, 10, 12));
    view()
        .pt(px(20.0))
        .pl(px(20.0))
        .gap_2()
        .child(date_range_picker(t, move || from.get(), move || to.get(), move |a, b| {
            from.set(a);
            to.set(b);
        }))
        .child(text(move || format!("Applied {} to {}", from.get(), to.get())))
}

fn start() -> Headless {
    // SAFETY: set once before the headless engine starts; this binary has one test process.
    unsafe { std::env::set_var("SHAREX_NSH_HEADLESS", "1") };
    let mut config = EngineConfig::new(Root::of::<Host>());
    config.viewport = Size::new(Points(900.0), Points(700.0));
    Headless::start(config).unwrap()
}

const TRIGGER: &str = "text:2026-10-10 → 2026-10-12";

/// Picks `a` and `b` in the open calendar.
fn pick(app: &mut Headless, a: &str, b: &str) {
    app.press(&format!("label:{a}")).unwrap();
    app.press(&format!("label:{b}")).unwrap();
}

#[test]
fn accept_applies_the_picked_range() {
    let mut app = start();
    app.wait_for("Applied 2026-10-10 to 2026-10-12").unwrap();
    app.press(TRIGGER).unwrap();
    app.wait_for(tr(m::AccessibleName_Accept)).ok();
    pick(&mut app, "2026-10-20", "2026-10-22");
    // A pick alone changes nothing.
    assert!(app.shows("Applied 2026-10-10 to 2026-10-12"));
    app.press(&format!("role:button[{}]", tr(m::AccessibleName_Accept))).unwrap();
    app.wait_for("Applied 2026-10-20 to 2026-10-22").unwrap();
}

#[test]
fn dismiss_drops_the_picked_range() {
    let mut app = start();
    app.wait_for("Applied 2026-10-10 to 2026-10-12").unwrap();
    app.press(TRIGGER).unwrap();
    app.wait_for(tr(m::AccessibleName_Dismiss)).ok();
    pick(&mut app, "2026-10-14", "2026-10-15");
    app.press(&format!("role:button[{}]", tr(m::AccessibleName_Dismiss))).unwrap();
    assert!(app.shows("Applied 2026-10-10 to 2026-10-12"));
    // Opened again, it starts from the range it stands for.
    app.press(TRIGGER).unwrap();
    app.wait_for(tr(m::AccessibleName_Accept)).ok();
    app.press(&format!("role:button[{}]", tr(m::AccessibleName_Accept))).ok();
    assert!(app.shows("Applied 2026-10-10 to 2026-10-12"));
}
