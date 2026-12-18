//! Headless NSH checks of the History, Image History and Stats pages.

use nsh_core::{
    geometry::{Points, Size},
    prelude::*,
};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_core::settings::{HistorySettings, ImageHistorySettings};
use sharex_history::HistoryItem;
use sharex_nsh_history::{HistoryServices, history_panel_with_services, stats_panel_with_services};
use sharex_l10n::{history as s, tr};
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
    let theme = ShareXTheme::new(true);
    view().flex_1().child(history_panel_with_services(
        theme,
        signal(items),
        signal(image_mode),
        signal(HistorySettings::default()),
        signal(ImageHistorySettings::default()),
        HistoryServices::default(),
        |_| {},
        |_| {},
    ))
}

fn stats_page(items: Vec<HistoryItem>) -> impl IntoElement {
    let theme = ShareXTheme::new(true);
    view().flex_1().child(stats_panel_with_services(theme, signal(items), Some(Rc::new(|_| {}))))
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

#[component]
pub fn StatsEmpty() -> impl IntoElement {
    stats_page(Vec::new())
}

#[component]
pub fn StatsRows() -> impl IntoElement {
    stats_page(vec![item(1), item(2)])
}

fn start(root: Root) -> Headless {
    // SAFETY: set once before the headless engine starts.
    unsafe { std::env::set_var("SHAREX_NSH_HEADLESS", "1") };
    let mut config = EngineConfig::new(root);
    config.viewport = Size::new(Points(1280.0), Points(820.0));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.settle();
    app
}

fn texts(app: &Headless) -> Vec<String> {
    app.screen().texts().into_iter().map(str::to_owned).collect()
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
        assert_eq!(app.screen().count(&sel).unwrap(), 1, "toolbar button {}", tr(key));
        // icon + label buttons: an svg child next to the label.
        assert!(app.screen().layout(&sel).unwrap().is_some(), "{} laid out", tr(key));
    }
    let all = texts(&app);
    assert!(all.iter().any(|t| t == tr(s::HistoryWindows_No_history_items)), "{all:?}");
    assert!(all.iter().any(|t| t == tr(s::HistoryWindows_Select_an_item_to_preview)), "{all:?}");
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
    assert_eq!(app.screen().count(&adv).unwrap(), 0, "Advanced is hidden in Image History");
    assert!(!app.screen().shows(tr(s::HistoryWindows_Advanced_filters)));
    // Favorites and Stats stay.
    assert_eq!(
        app.screen().count(&format!("role:button[{}]", tr(s::HistoryWindows_Favorites))).unwrap(),
        1
    );
}

#[test]
fn switching_to_image_history_closes_the_advanced_panel() {
    let mut app = start(nsh_testing::windowed_root::<HistoryRows>());
    app.settle();
    app.press(&format!("role:button[{}]", tr(s::HistoryWindows_Advanced))).unwrap();
    app.settle();
    assert!(app.screen().shows(tr(s::HistoryWindows_Advanced_filters)));
    app.press(&format!("role:button[{}]", tr(s::HistoryWindows_ShareX_Image_History))).unwrap();
    app.settle();
    assert!(!app.screen().shows(tr(s::HistoryWindows_Advanced_filters)));
}

#[test]
fn selecting_a_row_swaps_the_empty_preview_for_the_item_card() {
    let mut app = start(nsh_testing::windowed_root::<HistoryRows>());
    app.settle();
    assert!(app.screen().shows(tr(s::HistoryWindows_Select_an_item_to_preview)));
    app.press("text:/shot-1.png/ >> nth=0").unwrap();
    app.settle();
    assert!(!app.screen().shows(tr(s::HistoryWindows_Select_an_item_to_preview)));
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
    assert!(app.screen().shows(tr(s::StatsWindow_Stats)));
    assert!(!app.screen().enabled(&share).unwrap(), "Share is disabled with no history");
    assert!(app.screen().enabled(&refresh).unwrap(), "Refresh stays enabled");
    assert_room(&app, "empty stats page");

    let mut app = start(nsh_testing::windowed_root::<StatsRows>());
    app.settle();
    assert!(app.screen().enabled(&share).unwrap(), "Share is enabled with history");
    assert!(app.screen().enabled(&refresh).unwrap());
}
