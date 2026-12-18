//! What the window shows and where it opens, without a window: `ApplyVisibility`, `CycleScreenMode` and
//! `ApplySavedWindowState` / `SaveWindowState`.

use crate::settings::{DrawingPoint, DrawingSize, EditorSettings, WindowState};

/// `ScreenMode`: the toolbar's screen mode button and View menu cycle through them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScreenMode {
    #[default]
    Standard,
    FullWithMenu,
    Full,
}

impl ScreenMode {
    /// `CycleScreenMode`: Standard, then maximized with the menu, then full screen, then back.
    pub fn next(self) -> Self {
        match self {
            ScreenMode::Standard => ScreenMode::FullWithMenu,
            ScreenMode::FullWithMenu => ScreenMode::Full,
            ScreenMode::Full => ScreenMode::Standard,
        }
    }
}

/// Which parts of the window are shown (`ApplyVisibility`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Visibility {
    pub title_bar: bool,
    pub toolbar: bool,
    pub options: bool,
    pub dock: bool,
    pub tabs: bool,
    pub rulers: bool,
    pub start_screen: bool,
}

/// `ApplyVisibility`: Tab hides the toolbar, options bar and dock; full screen hides them and the title bar; the tabs
/// show only in the standard mode; the rulers only over a document; the start screen whenever no document is open.
pub fn visibility(mode: ScreenMode, panels_hidden: bool, settings: &EditorSettings, has_document: bool) -> Visibility {
    let panels = !panels_hidden && mode != ScreenMode::Full;
    Visibility {
        title_bar: mode != ScreenMode::Full,
        toolbar: panels && settings.toolbar_visible,
        options: panels && settings.options_visible,
        dock: panels && settings.right_dock_visible,
        tabs: mode == ScreenMode::Standard,
        rulers: settings.show_rulers && has_document,
        start_screen: !has_document,
    }
}

/// The window's size and where it opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub width: f32,
    pub height: f32,
    /// `None` centres the window on its screen (`WindowStartupLocation.CenterScreen`).
    pub origin: Option<(f32, f32)>,
    pub maximized: bool,
    /// The screen it opens on, by index into the screens given; `None` for the system's choice (the primary).
    pub screen: Option<usize>,
}

/// `ApplySavedWindowState` then `DesktopServices.PlaceOnScreen(window, target)`: the remembered size and maximized
/// state; the remembered position only when it is on `target` (on any connected screen without a target), else the
/// window is centred on `target`. The 1500 by 920 default size without a remembered one.
pub fn saved_placement(settings: &EditorSettings, screens: &[(f32, f32, f32, f32)], target: Option<usize>) -> Placement {
    use sharex_theme::photo_editor::metrics::{WINDOW_HEIGHT, WINDOW_WIDTH};
    placement(
        settings.remember_window_state,
        &settings.window_state,
        (WINDOW_WIDTH, WINDOW_HEIGHT),
        screens,
        target,
    )
}

/// [`saved_placement`] for any window that keeps a `WindowState` and a `RememberWindowState`,
/// with its default size.
pub fn placement(
    remember: bool,
    saved: &WindowState,
    default_size: (f32, f32),
    screens: &[(f32, f32, f32, f32)],
    target: Option<usize>,
) -> Placement {
    let mut p = Placement {
        width: default_size.0,
        height: default_size.1,
        origin: None,
        maximized: false,
        screen: target,
    };
    if !remember {
        return p;
    }
    if !saved.size.empty() {
        p.width = saved.size.width as f32;
        p.height = saved.size.height as f32;
    }
    if !saved.location.empty() {
        let (x, y) = (saved.location.x as f32, saved.location.y as f32);
        let saved_screen = screens
            .iter()
            .position(|&(sx, sy, sw, sh)| x >= sx && y >= sy && x < sx + sw && y < sy + sh);
        if saved_screen.is_some() && (target.is_none() || saved_screen == target) {
            p.origin = Some((x, y));
            p.screen = saved_screen;
        }
    }
    p.maximized = saved.is_maximized;
    p
}

/// The window's state as `SaveWindowState` sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowShown {
    /// Normal, with its bounds (x, y, width, height).
    Normal(f32, f32, f32, f32),
    /// Maximized; the bounds it restores to are kept from when it was normal.
    Maximized,
    /// Full screen or minimized: the last remembered state stays.
    Other,
}

/// `SaveWindowState`: a normal window remembers its size and position and that it isn't maximized; a maximized one
/// only that it is. Nothing changes unless `RememberWindowState` is on.
pub fn save_window_state(settings: &mut EditorSettings, shown: WindowShown) {
    save_state(settings.remember_window_state, &mut settings.window_state, shown);
}

/// [`save_window_state`] for any window's `WindowState`.
pub fn save_state(remember: bool, ws: &mut WindowState, shown: WindowShown) {
    if !remember {
        return;
    }
    match shown {
        WindowShown::Normal(x, y, w, h) => {
            if w > 0.0 && h > 0.0 {
                ws.size = DrawingSize::new(w.round() as i32, h.round() as i32);
                ws.location = DrawingPoint::new(x.round() as i32, y.round() as i32);
            }
            ws.is_maximized = false;
        }
        WindowShown::Maximized => ws.is_maximized = true,
        WindowShown::Other => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_modes_cycle() {
        assert_eq!(ScreenMode::Standard.next(), ScreenMode::FullWithMenu);
        assert_eq!(ScreenMode::FullWithMenu.next(), ScreenMode::Full);
        assert_eq!(ScreenMode::Full.next(), ScreenMode::Standard);
    }

    #[test]
    fn visibility_follows_the_mode_the_panels_and_the_settings() {
        let s = EditorSettings::default();
        let v = visibility(ScreenMode::Standard, false, &s, false);
        assert_eq!(
            v,
            Visibility {
                title_bar: true,
                toolbar: true,
                options: true,
                dock: true,
                tabs: true,
                rulers: false,
                start_screen: true
            }
        );
        assert!(visibility(ScreenMode::Standard, false, &s, true).rulers);
        let hidden = visibility(ScreenMode::Standard, true, &s, true);
        assert!(!hidden.toolbar && !hidden.options && !hidden.dock && hidden.title_bar && hidden.tabs);
        let menu = visibility(ScreenMode::FullWithMenu, false, &s, true);
        assert!(menu.title_bar && menu.dock && !menu.tabs);
        let full = visibility(ScreenMode::Full, false, &s, true);
        assert!(!full.title_bar && !full.toolbar && !full.dock && !full.tabs && full.rulers);
        let mut off = EditorSettings::default();
        (off.toolbar_visible, off.options_visible, off.right_dock_visible, off.show_rulers) = (false, false, false, false);
        let v = visibility(ScreenMode::Standard, false, &off, true);
        assert!(!v.toolbar && !v.options && !v.dock && !v.rulers);
    }

    #[test]
    fn saved_placement_uses_what_is_remembered_and_on_screen() {
        let screens = [(0.0, 0.0, 2560.0, 1440.0), (2560.0, 0.0, 1920.0, 1080.0)];
        let mut s = EditorSettings::default();
        assert_eq!(
            saved_placement(&s, &screens, None),
            Placement {
                width: 1500.0,
                height: 920.0,
                origin: None,
                maximized: false,
                screen: None
            }
        );
        s.window_state = WindowState {
            location: DrawingPoint::new(100, 50),
            size: DrawingSize::new(1200, 800),
            is_maximized: true,
        };
        assert_eq!(
            saved_placement(&s, &screens, None),
            Placement {
                width: 1200.0,
                height: 800.0,
                origin: Some((100.0, 50.0)),
                maximized: true,
                screen: Some(0)
            }
        );
        // On the screen it opens on, the saved position stays; on another one the window is centred there.
        assert_eq!(saved_placement(&s, &screens, Some(0)).origin, Some((100.0, 50.0)));
        let elsewhere = saved_placement(&s, &screens, Some(1));
        assert_eq!((elsewhere.origin, elsewhere.screen, elsewhere.width), (None, Some(1), 1200.0));
        // A position on the second screen opens there.
        s.window_state.location = DrawingPoint::new(2600, 50);
        assert_eq!(saved_placement(&s, &screens, None).screen, Some(1));
        s.window_state.location = DrawingPoint::new(9000, 50);
        assert_eq!(saved_placement(&s, &screens, None).origin, None);
        s.remember_window_state = false;
        assert_eq!(
            saved_placement(&s, &screens, Some(1)),
            Placement {
                width: 1500.0,
                height: 920.0,
                origin: None,
                maximized: false,
                screen: Some(1)
            }
        );
    }

    #[test]
    fn saving_keeps_the_normal_bounds_of_a_maximized_window() {
        let mut s = EditorSettings::default();
        save_window_state(&mut s, WindowShown::Normal(10.4, 20.6, 1300.0, 700.0));
        assert_eq!(
            s.window_state,
            WindowState {
                location: DrawingPoint::new(10, 21),
                size: DrawingSize::new(1300, 700),
                is_maximized: false
            }
        );
        save_window_state(&mut s, WindowShown::Maximized);
        assert_eq!(
            (s.window_state.size, s.window_state.is_maximized),
            (DrawingSize::new(1300, 700), true)
        );
        save_window_state(&mut s, WindowShown::Other);
        assert!(s.window_state.is_maximized);
        s.remember_window_state = false;
        save_window_state(&mut s, WindowShown::Normal(0.0, 0.0, 900.0, 600.0));
        assert_eq!(s.window_state.size, DrawingSize::new(1300, 700));
    }
}
