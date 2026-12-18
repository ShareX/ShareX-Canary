//! Native Shell desktop integration: system tray icon/menu and global shortcuts.

use nsh_core::element::desktop::{
    MenuItem, main_window, quit, register_global_shortcut, set_tray, tray,
};

use crate::store::AppStore;

/// Registers the ShareX Canary system tray menu and global capture shortcuts.
pub(crate) fn install(store: AppStore) {
    let menu = vec![
        MenuItem::new("Show ShareX Canary").on_select(move || {
            let w = main_window();
            w.show();
            w.focus();
        }),
        MenuItem::separator(),
        MenuItem::new("Capture Region (Print)").on_select(move || {
            store.open_region_capture();
        }),
        MenuItem::new("Capture Fullscreen (Shift+Print)").on_select(move || {
            store.trigger_fullscreen_capture();
        }),
        MenuItem::separator(),
        MenuItem::new("Quit ShareX Canary").on_select(move || {
            quit();
        }),
    ];

    set_tray(Some(
        tray()
            .menu(menu)
            .on_click(move |_| {
                let w = main_window();
                w.show();
                w.focus();
            }),
    ));

    let _ = register_global_shortcut("Print", move || {
        store.open_region_capture();
    });
    let _ = register_global_shortcut("Shift+Print", move || {
        store.trigger_fullscreen_capture();
    });
}
