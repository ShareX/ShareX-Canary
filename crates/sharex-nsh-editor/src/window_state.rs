//! Where the editor window opens and what it remembers, without a window: `EditorWindow.ApplySavedWindowState`,
//! `DesktopServices.PlaceOnMainWindowScreen`, `SaveWindowState` / `SaveNormalWindowSize`, `TryAutoSize`, and the
//! last used annotation tool (`MainViewModel.GetInitialAnnotationTool`, `RememberAnnotationToolIfEligible`).

use sharex_annotate::{EditorOptions, EditorTool};
use std::sync::Mutex;

/// The client size the window restores to when nothing is remembered (`EditorWindow.axaml`'s 1280 by 720 design
/// size, which `CenterScreen` centres).
pub const DEFAULT_SIZE: (f32, f32) = (1280.0, 720.0);
/// The smallest client size (`MinWidth`, `MinHeight`).
pub const MIN_SIZE: (f32, f32) = (640.0, 360.0);

/// Where and how the window opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenState {
    /// The client size it is normal at (or restores to).
    pub size: (f32, f32),
    /// The remembered position (`WindowStartupLocation.Manual`); `None` centres the window on `screen`.
    pub position: Option<(i32, i32)>,
    /// The screen it opens on, by index into the screens given; `None` for the system's choice (the primary).
    pub screen: Option<usize>,
    pub maximized: bool,
}

/// `EditorWindow(options)` up to `Show`: the window is maximized and centred (`WindowState="Maximized"`,
/// `WindowStartupLocation="CenterScreen"`); with `RememberWindowState` on and `AutoSizeWindow` off,
/// `ApplySavedWindowState` gives it the remembered size (when both sides are above 0), position (when both are set)
/// and maximized state. Then `PlaceOnMainWindowScreen` keeps a remembered position only when it is on `target`, the
/// main window's or the pointer's screen (on any connected screen without one), and otherwise centres the window on
/// `target`. `screens` are (x, y, width, height) in the unit the position is remembered in.
pub fn open_state(
    options: &EditorOptions,
    screens: &[(f32, f32, f32, f32)],
    target: Option<usize>,
) -> OpenState {
    let mut state = OpenState {
        size: DEFAULT_SIZE,
        position: None,
        screen: target,
        maximized: true,
    };
    if !options.remember_window_state || options.auto_size_window {
        return state;
    }
    if options.window_width > 0.0 && options.window_height > 0.0 {
        state.size = (options.window_width as f32, options.window_height as f32);
    }
    if let (Some(x), Some(y)) = (options.window_x, options.window_y) {
        // `Screens.ScreenFromPoint`: the right and bottom edges are outside.
        let (px, py) = (x as f32, y as f32);
        let saved_screen = screens
            .iter()
            .position(|&(sx, sy, sw, sh)| px >= sx && py >= sy && px < sx + sw && py < sy + sh);
        if saved_screen.is_some() && (target.is_none() || saved_screen == target) {
            state.position = Some((x, y));
            state.screen = saved_screen;
        }
    }
    state.maximized = options.is_window_maximized;
    state
}

/// `SaveWindowState` when the window closes: the last normal placement seen (`SaveNormalWindowSize` on each resize
/// while the window is normal; `None` when it never was, which keeps the remembered one), as its position and client
/// size, and whether it is maximized now. Nothing changes unless `RememberWindowState` is on.
pub fn save_window_state(
    options: &mut EditorOptions,
    normal: Option<((i32, i32), (f32, f32))>,
    maximized: bool,
) {
    if !options.remember_window_state {
        return;
    }
    if let Some(((x, y), (w, h))) = normal {
        if w > 0.0 && h > 0.0 {
            options.window_width = w as f64;
            options.window_height = h as f64;
        }
        options.window_x = Some(x);
        options.window_y = Some(y);
    }
    options.is_window_maximized = maximized;
}

/// What `TryAutoSize` measures of the editor once it shows an image, in GPUI pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoSizeInput {
    /// The shown image's size in image pixels, before the zoom (`PreviewFrame.Bounds`).
    pub image: (f32, f32),
    /// The widest toolbar, and the most a toolbar reaches into the view from its edge (`editor-toolbar-host`).
    pub toolbar: (f32, f32),
    /// The client area less the canvas viewport (`ClientSize - CanvasScrollViewer.Viewport`).
    pub chrome: (f32, f32),
    /// The window's scale (`Screen.Scaling`).
    pub scale: f32,
}

/// `TryAutoSize`'s client size: room for the image (`PreviewFrame.Bounds / Scaling`, as the reference divides it) or
/// the widest toolbar, with the toolbars above and below it, a 24 pixel margin and the space around the viewport, no
/// smaller than the window's minimum. Whether it fits the work area is the window's own check.
pub fn auto_size(input: AutoSizeInput) -> (f32, f32) {
    const MARGIN: f32 = 24.0;
    let scale = if input.scale > 0.0 { input.scale } else { 1.0 };
    let (iw, ih) = (input.image.0 / scale, input.image.1 / scale);
    let width = iw.max(input.toolbar.0) + MARGIN + input.chrome.0;
    let height = ih + input.toolbar.1 * 2.0 + MARGIN + input.chrome.1;
    (width.max(MIN_SIZE.0), height.max(MIN_SIZE.1))
}

/// `IsRememberableAnnotationTool`: the tools that draw an annotation and are kept as the last used one.
pub fn is_rememberable_tool(tool: EditorTool) -> bool {
    use EditorTool::*;
    matches!(
        tool,
        Rectangle
            | Ellipse
            | Line
            | Arrow
            | Freehand
            | Text
            | SpeechBalloon
            | Step
            | Cursor
            | Highlight
            | SmartEraser
            | Blur
            | Pixelate
            | Magnify
            | Spotlight
    )
}

/// `_sessionLastUsedAnnotationTool`: the last tool remembered in this run, for options that hold none.
static SESSION_TOOL: Mutex<Option<EditorTool>> = Mutex::new(None);

/// `GetInitialAnnotationTool`: the remembered tool, else the one last used in this run, else Rectangle.
pub fn initial_tool(options: &EditorOptions) -> EditorTool {
    let session = *SESSION_TOOL.lock().unwrap_or_else(|e| e.into_inner());
    initial_tool_with(options.last_used_annotation_tool, session)
}

fn initial_tool_with(remembered: EditorTool, session: Option<EditorTool>) -> EditorTool {
    let tool = match session {
        Some(s) if !is_rememberable_tool(remembered) => s,
        _ => remembered,
    };
    if is_rememberable_tool(tool) {
        tool
    } else {
        EditorTool::Rectangle
    }
}

/// `RememberAnnotationToolIfEligible`, on every change of the active tool: a tool that draws an annotation becomes the
/// last used one, in the options and for this run.
pub fn remember_tool(options: &mut EditorOptions, tool: EditorTool) {
    if !is_rememberable_tool(tool) {
        return;
    }
    options.last_used_annotation_tool = tool;
    *SESSION_TOOL.lock().unwrap_or_else(|e| e.into_inner()) = Some(tool);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREENS: [(f32, f32, f32, f32); 2] =
        [(0.0, 0.0, 1920.0, 1080.0), (1920.0, 0.0, 2560.0, 1440.0)];

    fn saved(w: f64, h: f64, x: Option<i32>, y: Option<i32>, maximized: bool) -> EditorOptions {
        EditorOptions {
            window_width: w,
            window_height: h,
            window_x: x,
            window_y: y,
            is_window_maximized: maximized,
            ..EditorOptions::default()
        }
    }

    #[test]
    fn opens_maximized_and_centred_by_default() {
        let o = EditorOptions::default();
        assert!(o.remember_window_state && o.is_window_maximized && !o.auto_size_window);
        assert_eq!(
            open_state(&o, &SCREENS, None),
            OpenState {
                size: (1280.0, 720.0),
                position: None,
                screen: None,
                maximized: true
            }
        );
        assert_eq!(open_state(&o, &SCREENS, Some(1)).screen, Some(1));
    }

    #[test]
    fn opens_at_the_remembered_size_position_and_state() {
        let o = saved(1100.0, 700.0, Some(120), Some(80), false);
        assert_eq!(
            open_state(&o, &SCREENS, None),
            OpenState {
                size: (1100.0, 700.0),
                position: Some((120, 80)),
                screen: Some(0),
                maximized: false
            }
        );
        // On the main window's screen the position stays; on another screen the window is centred there.
        assert_eq!(open_state(&o, &SCREENS, Some(0)).position, Some((120, 80)));
        let elsewhere = open_state(&o, &SCREENS, Some(1));
        assert_eq!(
            (
                elsewhere.size,
                elsewhere.position,
                elsewhere.screen,
                elsewhere.maximized
            ),
            ((1100.0, 700.0), None, Some(1), false)
        );
        // (0,0) is a position like any other (`int?`), and one off every screen is centred.
        assert_eq!(
            open_state(
                &saved(1100.0, 700.0, Some(0), Some(0), false),
                &SCREENS,
                None
            )
            .position,
            Some((0, 0))
        );
        assert_eq!(
            open_state(
                &saved(1100.0, 700.0, Some(9000), Some(80), false),
                &SCREENS,
                None
            )
            .position,
            None
        );
        // Both coordinates or none; both sides or the default size.
        assert_eq!(
            open_state(
                &saved(1100.0, 700.0, Some(120), None, false),
                &SCREENS,
                None
            )
            .position,
            None
        );
        assert_eq!(
            open_state(&saved(0.0, 700.0, None, None, false), &SCREENS, None).size,
            DEFAULT_SIZE
        );
        // Maximized keeps the size it restores to.
        let max = open_state(
            &saved(1100.0, 700.0, Some(2000), Some(80), true),
            &SCREENS,
            None,
        );
        assert_eq!(
            max,
            OpenState {
                size: (1100.0, 700.0),
                position: Some((2000, 80)),
                screen: Some(1),
                maximized: true
            }
        );
    }

    #[test]
    fn forgetting_or_auto_sizing_ignores_what_is_remembered() {
        let mut o = saved(1100.0, 700.0, Some(120), Some(80), false);
        o.remember_window_state = false;
        assert_eq!(
            open_state(&o, &SCREENS, Some(1)),
            OpenState {
                size: DEFAULT_SIZE,
                position: None,
                screen: Some(1),
                maximized: true
            }
        );
        o.remember_window_state = true;
        o.auto_size_window = true;
        assert_eq!(
            open_state(&o, &SCREENS, None),
            OpenState {
                size: DEFAULT_SIZE,
                position: None,
                screen: None,
                maximized: true
            }
        );
    }

    #[test]
    fn saving_keeps_the_normal_placement_of_a_maximized_window() {
        let mut o = saved(1100.0, 700.0, Some(120), Some(80), false);
        save_window_state(&mut o, Some(((200, 150), (1000.0, 600.0))), false);
        assert_eq!(
            (
                o.window_x,
                o.window_y,
                o.window_width,
                o.window_height,
                o.is_window_maximized
            ),
            (Some(200), Some(150), 1000.0, 600.0, false)
        );
        // Maximized after being normal: the normal placement it had and that it is maximized.
        save_window_state(&mut o, Some(((210, 160), (1010.0, 610.0))), true);
        assert_eq!(
            (o.window_x, o.window_width, o.is_window_maximized),
            (Some(210), 1010.0, true)
        );
        // Never normal: the remembered placement stays.
        save_window_state(&mut o, None, true);
        assert_eq!(
            (o.window_x, o.window_y, o.window_width, o.window_height),
            (Some(210), Some(160), 1010.0, 610.0)
        );
        // A size of nothing keeps the size but not the position.
        save_window_state(&mut o, Some(((5, 6), (0.0, 0.0))), false);
        assert_eq!(
            (o.window_x, o.window_width, o.is_window_maximized),
            (Some(5), 1010.0, false)
        );
        o.remember_window_state = false;
        save_window_state(&mut o, Some(((1, 1), (800.0, 500.0))), true);
        assert_eq!(
            (o.window_x, o.window_width, o.is_window_maximized),
            (Some(5), 1010.0, false)
        );
    }

    #[test]
    fn auto_size_leaves_room_for_the_toolbars() {
        let input = AutoSizeInput {
            image: (800.0, 600.0),
            toolbar: (900.0, 60.0),
            chrome: (16.0, 16.0),
            scale: 1.0,
        };
        assert_eq!(
            auto_size(input),
            (900.0 + 24.0 + 16.0, 600.0 + 120.0 + 24.0 + 16.0)
        );
        // A small image gets the minimum size; the image is divided by the scale as the reference does.
        assert_eq!(
            auto_size(AutoSizeInput {
                image: (100.0, 50.0),
                toolbar: (300.0, 40.0),
                ..input
            }),
            MIN_SIZE
        );
        assert_eq!(
            auto_size(AutoSizeInput {
                image: (2000.0, 1200.0),
                scale: 2.0,
                ..input
            }),
            (1040.0, 760.0)
        );
    }

    #[test]
    fn the_initial_tool_is_the_last_rememberable_one() {
        assert_eq!(
            initial_tool_with(EditorTool::Arrow, None),
            EditorTool::Arrow
        );
        assert_eq!(
            initial_tool_with(EditorTool::Spotlight, Some(EditorTool::Blur)),
            EditorTool::Spotlight
        );
        // A tool that isn't kept (Select, Crop, Emoji ...) falls back to this run's, else Rectangle.
        assert_eq!(
            initial_tool_with(EditorTool::Crop, Some(EditorTool::Blur)),
            EditorTool::Blur
        );
        assert_eq!(
            initial_tool_with(EditorTool::Select, None),
            EditorTool::Rectangle
        );
        assert_eq!(
            initial_tool_with(EditorTool::Emoji, None),
            EditorTool::Rectangle
        );
    }

    #[test]
    fn only_drawing_tools_are_remembered() {
        let mut o = EditorOptions::default();
        remember_tool(&mut o, EditorTool::Highlight);
        assert_eq!(o.last_used_annotation_tool, EditorTool::Highlight);
        for tool in [
            EditorTool::Select,
            EditorTool::Crop,
            EditorTool::CutOut,
            EditorTool::Image,
            EditorTool::Clone,
            EditorTool::Emoji,
        ] {
            remember_tool(&mut o, tool);
            assert_eq!(o.last_used_annotation_tool, EditorTool::Highlight);
        }
        assert_eq!(initial_tool(&o), EditorTool::Highlight);
    }
}
