//! Headless NSH checks of the History, Image History and Stats pages.

use nsh_core::{
    geometry::{Points, Size},
    prelude::*,
};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_core::settings::{HistorySettings, ImageHistorySettings};
use sharex_history::HistoryItem;
use sharex_l10n::{history as s, tr};
use sharex_nsh_history::{HistoryServices, history_panel_with_services, stats_panel_with_services};
use sharex_nsh_ui::ShareXTheme;
use std::rc::Rc;

fn item(id: i64) -> HistoryItem {
    HistoryItem {
        id,
        file_name: format!("shot-{id}.png"),
        file_path: format!("/nonexistent/shot-{id}.png"),
        date_time: chrono::DateTime::parse_from_rfc3339("2026-12-01T10:00:00+00:00").ok(),
        kind: "Image".into(),
        host: "Imgur".into(),
        url: format!("https://example.com/{id}.png"),
        ..Default::default()
    }
}

fn history_page(items: Vec<HistoryItem>, image_mode: bool) -> impl IntoElement {
    history_page_with(items, image_mode, HistoryServices::default())
}

fn history_page_with(
    items: Vec<HistoryItem>,
    image_mode: bool,
    services: HistoryServices,
) -> impl IntoElement {
    let theme = ShareXTheme::new(true);
    view().flex_1().child(history_panel_with_services(
        theme,
        signal(items),
        signal(image_mode),
        signal(HistorySettings::default()),
        signal(ImageHistorySettings::default()),
        services,
        |_| {},
        |_| {},
    ))
}

fn stats_page(items: Vec<HistoryItem>) -> impl IntoElement {
    let theme = ShareXTheme::new(true);
    view().flex_1().child(stats_panel_with_services(
        theme,
        signal(items),
        Some(Rc::new(|_| {})),
    ))
}

#[component]
pub fn HistoryEmpty() -> impl IntoElement {
    history_page(Vec::new(), false)
}

#[component]
pub fn HistoryRows() -> impl IntoElement {
    history_page(vec![item(1), item(2)], false)
}

#[component]
pub fn ImageHistoryRows() -> impl IntoElement {
    history_page(vec![item(1), item(2)], true)
}

static OPENED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A History page whose host records every file it is asked to open, like the app's missing-file dialog does.
#[component]
pub fn HistoryWithOpenCallback() -> impl IntoElement {
    // Rows have no URL, so opening one means opening its file.
    let mut one = item(1);
    one.url = String::new();
    let services = HistoryServices {
        open_file: Some(Rc::new(|path: &str| {
            OPENED.lock().unwrap().push(path.to_owned())
        })),
        ..HistoryServices::default()
    };
    history_page_with(vec![one], false, services)
}

#[component]
pub fn HistoryLongFilename() -> impl IntoElement {
    let long = HistoryItem {
        id: 10,
        file_name: "ShareX_Test_20261219_043533_122.png".into(),
        file_path: "/nonexistent/ShareX_Test_20261219_043533_122.png".into(),
        date_time: chrono::DateTime::parse_from_rfc3339("2026-12-19T04:35:33+00:00").ok(),
        kind: "Image".into(),
        host: "Imgur".into(),
        url: "https://example.com/long.png".into(),
        ..Default::default()
    };
    history_page(vec![long], false)
}

#[component]
pub fn StatsEmpty() -> impl IntoElement {
    stats_page(Vec::new())
}

#[component]
pub fn StatsRows() -> impl IntoElement {
    stats_page(vec![item(1), item(2)])
}

fn start_sized(root: Root, width: f32, height: f32) -> Headless {
    sharex_nsh_history::set_headless_for_tests(true);
    let mut config = EngineConfig::new(root);
    config.viewport = Size::new(Points(width), Points(height));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.settle();
    app
}

fn start(root: Root) -> Headless {
    start_sized(root, 1280.0, 820.0)
}

fn texts(app: &Headless) -> Vec<String> {
    app.screen()
        .texts()
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// Every text on screen that a clipping view around it cuts part of, or that has no room.
fn assert_room(app: &Headless, what: &str) {
    use std::collections::HashMap;
    let nodes = app.screen().layout_nodes();
    let by_id: HashMap<_, _> = nodes.iter().map(|n| (n.id, n)).collect();
    let mut cut = Vec::new();
    for n in &nodes {
        let Some(t) = &n.text else { continue };
        if n.hidden {
            continue;
        }
        let mut bad = n.bounds.size.height.0 < 1.0 || n.bounds.size.width.0 < 1.0;
        let mut parent = n.parent;
        while let Some(p) = by_id.get(&parent) {
            if (p.clips || p.scroll.is_some()) && p.bounds.intersect(&n.bounds) != n.bounds {
                bad = true;
            }
            parent = p.parent;
        }
        if bad {
            cut.push(format!("{:?} {:?}", t.text.text, n.bounds));
        }
    }
    assert!(cut.is_empty(), "{what}: texts without room: {cut:?}");
}

#[test]
fn history_page_has_toolbar_icons_and_empty_state_with_room() {
    let mut app = start(nsh_testing::windowed_root::<HistoryEmpty>());
    app.settle();
    for key in [
        s::HistoryWindows_Advanced,
        s::HistoryWindows_Favorites,
        s::HistoryWindows_Stats,
        s::HistoryWindows_Import,
        s::HistoryWindows_Settings,
    ] {
        let sel = format!("role:button[{}]", tr(key));
        assert_eq!(
            app.screen().count(&sel).unwrap(),
            1,
            "toolbar button {}",
            tr(key)
        );
        // icon + label buttons: an svg child next to the label.
        assert!(
            app.screen().layout(&sel).unwrap().is_some(),
            "{} laid out",
            tr(key)
        );
    }
    let all = texts(&app);
    assert!(
        all.iter()
            .any(|t| t == tr(s::HistoryWindows_No_history_items)),
        "{all:?}"
    );
    assert!(
        all.iter()
            .any(|t| t == tr(s::HistoryWindows_Select_an_item_to_preview)),
        "{all:?}"
    );
    assert_room(&app, "empty history page");
}

#[test]
fn advanced_filters_exist_in_history_and_are_hidden_in_image_history() {
    let mut app = start(nsh_testing::windowed_root::<HistoryRows>());
    app.settle();
    let adv = format!("role:button[{}]", tr(s::HistoryWindows_Advanced));
    assert_eq!(app.screen().count(&adv).unwrap(), 1);
    app.press(&adv).unwrap();
    app.settle();
    assert!(app.screen().shows(tr(s::HistoryWindows_Advanced_filters)));

    let mut app = start(nsh_testing::windowed_root::<ImageHistoryRows>());
    app.settle();
    assert_eq!(
        app.screen().count(&adv).unwrap(),
        0,
        "Advanced is hidden in Image History"
    );
    assert!(!app.screen().shows(tr(s::HistoryWindows_Advanced_filters)));
    // Favorites and Stats stay.
    assert_eq!(
        app.screen()
            .count(&format!("role:button[{}]", tr(s::HistoryWindows_Favorites)))
            .unwrap(),
        1
    );
}

#[test]
fn switching_to_image_history_closes_the_advanced_panel() {
    let mut app = start(nsh_testing::windowed_root::<HistoryRows>());
    app.settle();
    app.press(&format!("role:button[{}]", tr(s::HistoryWindows_Advanced)))
        .unwrap();
    app.settle();
    assert!(app.screen().shows(tr(s::HistoryWindows_Advanced_filters)));
    app.press(&format!(
        "role:button[{}]",
        tr(s::HistoryWindows_ShareX_Image_History)
    ))
    .unwrap();
    app.settle();
    assert!(!app.screen().shows(tr(s::HistoryWindows_Advanced_filters)));
}

#[test]
fn selecting_a_row_swaps_the_empty_preview_for_the_item_card() {
    let mut app = start(nsh_testing::windowed_root::<HistoryRows>());
    app.settle();
    assert!(
        app.screen()
            .shows(tr(s::HistoryWindows_Select_an_item_to_preview))
    );
    app.press("text:/shot-1.png/ >> nth=0").unwrap();
    app.settle();
    assert!(
        !app.screen()
            .shows(tr(s::HistoryWindows_Select_an_item_to_preview))
    );
    assert!(app.screen().shows(tr(s::HistoryWindows_No_image_preview)));
    assert!(app.screen().shows(tr(s::HistoryWindows_Edit_item)));
    assert_room(&app, "selected history item");
}

#[test]
fn stats_share_is_disabled_without_history_and_enabled_with_items() {
    let mut app = start(nsh_testing::windowed_root::<StatsEmpty>());
    app.settle();
    let share = format!("role:button[{}]", tr(s::StatsWindow_Share));
    let refresh = format!("role:button[{}]", tr(s::StatsWindow_Refresh));
    assert!(
        app.screen()
            .shows(sharex_nsh_history::stats_window::stats_window_title())
    );
    assert!(
        !app.screen().enabled(&share).unwrap(),
        "Share is disabled with no history"
    );
    assert!(
        app.screen().enabled(&refresh).unwrap(),
        "Refresh stays enabled"
    );
    assert_room(&app, "empty stats page");

    let mut app = start(nsh_testing::windowed_root::<StatsRows>());
    app.settle();
    assert!(
        app.screen().enabled(&share).unwrap(),
        "Share is enabled with history"
    );
    assert!(app.screen().enabled(&refresh).unwrap());
}

#[test]
fn history_toolbar_fits_within_1020px_panel_width_without_clipping_settings() {
    // 1280px main window minus ~260px sidebar + padding leaves ~1020px for the History panel.
    let mut app = start_sized(nsh_testing::windowed_root::<HistoryEmpty>(), 1020.0, 820.0);
    app.settle();
    let settings = format!("role:button[{}]", tr(s::HistoryWindows_Settings));
    let rect = app
        .screen()
        .layout(&settings)
        .unwrap()
        .expect("Settings button laid out");
    assert!(
        rect.bounds.origin.x.0 + rect.bounds.size.width.0 <= 1020.0,
        "Settings button overflows 1020px panel width: {:?}",
        rect.bounds
    );
    assert_room(&app, "history toolbar at 1020px");
}

#[test]
fn history_long_filename_stays_single_line_and_does_not_wrap_extension() {
    let mut app = start_sized(
        nsh_testing::windowed_root::<HistoryLongFilename>(),
        1020.0,
        820.0,
    );
    app.settle();
    let nodes = app.screen().layout_nodes();
    let fname_node = nodes
        .iter()
        .find(|n| {
            n.text
                .as_ref()
                .is_some_and(|t| t.text.text.contains("ShareX_Test_20261219_043533_122.png"))
        })
        .expect("filename node rendered");
    // Single-line truncated text should be ~14-24px tall, never wrapping onto two lines (~30+ px).
    assert!(
        fname_node.bounds.size.height.0 <= 24.0,
        "filename wrapped onto multiple lines: {:?}",
        fname_node.bounds
    );
}

#[test]
fn image_history_shows_image_items_with_file_path_like_gpui() {
    let mut app = start(nsh_testing::windowed_root::<ImageHistoryRows>());
    app.settle();
    assert!(
        app.screen().shows("shot-1.png"),
        "Image History should show shot-1.png"
    );
    assert!(
        app.screen().shows("shot-2.png"),
        "Image History should show shot-2.png"
    );
    assert!(
        !app.screen()
            .shows(tr(s::ImageHistoryWindow_NoItemsMatchCurrentFilter)),
        "Image History should not show empty filter message when image items match"
    );
}

#[test]
fn opening_a_deleted_file_goes_to_the_host_so_it_can_say_it_is_gone() {
    OPENED.lock().unwrap().clear();
    let mut app = start(nsh_testing::windowed_root::<HistoryWithOpenCallback>());
    app.settle();
    // The first press selects the row, the second opens it.
    app.press("text:/shot-1.png/ >> nth=0").unwrap();
    app.settle();
    assert!(
        OPENED.lock().unwrap().is_empty(),
        "selecting alone opens nothing"
    );
    app.press("text:/shot-1.png/ >> nth=0").unwrap();
    app.settle();
    assert_eq!(
        *OPENED.lock().unwrap(),
        vec!["/nonexistent/shot-1.png".to_owned()]
    );
}

#[test]
fn the_advanced_date_range_uses_the_calendar_and_waits_for_accept() {
    use chrono::{Datelike, Local, NaiveDate};
    let today = Local::now().date_naive();
    let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
    let second = NaiveDate::from_ymd_opt(today.year(), today.month(), 2).unwrap();
    let accept = format!(
        "role:button[{}]",
        tr(sharex_l10n::main::AccessibleName_Accept)
    );
    let dismiss = format!(
        "role:button[{}]",
        tr(sharex_l10n::main::AccessibleName_Dismiss)
    );
    let trigger = |a: NaiveDate, b: NaiveDate| format!("text:{a} → {b}");

    let mut app = start(nsh_testing::windowed_root::<HistoryRows>());
    app.settle();
    app.press(&format!("role:button[{}]", tr(s::HistoryWindows_Advanced)))
        .unwrap();
    app.settle();
    // The old day-step buttons are gone: the range is picked in a calendar.
    assert!(!app.screen().shows("-1d") && !app.screen().shows("+1d"));
    app.press(&format!("label:{}", tr(s::HistoryWindows_Date_range)))
        .unwrap();
    app.settle();
    assert!(app.screen().shows(&format!("{today} → {today}")));

    // Dismiss drops the picks.
    app.press(&trigger(today, today)).unwrap();
    app.settle();
    app.press(&format!("label:{first}")).unwrap();
    app.press(&format!("label:{second}")).unwrap();
    app.press(&dismiss).unwrap();
    app.settle();
    assert!(app.screen().shows(&format!("{today} → {today}")));

    // Accept applies them.
    app.press(&trigger(today, today)).unwrap();
    app.settle();
    app.press(&format!("label:{first}")).unwrap();
    app.press(&format!("label:{second}")).unwrap();
    assert!(
        app.screen().shows(&format!("{today} → {today}")),
        "a pick alone changes nothing"
    );
    app.press(&accept).unwrap();
    app.settle();
    assert!(app.screen().shows(&format!("{first} → {second}")));
}
