//! What the commands do (`EditorCommand.Execute`, `CanExecute` and `IsChecked` of `EditorCommands.*.cs`): the
//! dispatch from a command id to the editor's behaviour, which lives in the modules named below.

use crate::editor::PhotoEditor;
use sharex_l10n::{photo_editor as s, tr};
use sharex_photo_editor::items::ChannelView;

/// The window's own commands (the document's are `doc_commands::PORTED`); every command C# registers has a port.
pub const PORTED: &[&str] = &[
    "edit.preferences",
    "edit.shortcuts",
    "edit.toolbar",
    "file.open",
    "file.newFromClipboard",
    "file.newFromRegion",
    "file.newFromScreen",
    "file.save",
    "file.saveAs",
    "file.saveCopy",
    "file.revert",
    "file.quickExport",
    "file.close",
    "file.closeAll",
    "file.upload",
    "file.runTasks",
    "file.pin",
    "file.print",
    "file.exit",
    "edit.undo",
    "edit.redo",
    "edit.stepBackward",
    "edit.stepForward",
    "edit.purge.history",
    "color.swap",
    "color.reset",
    "view.screenMode",
    "view.zoomIn",
    "view.zoomOut",
    "view.fit",
    "view.fill",
    "view.100",
    "view.200",
    "view.resetRotation",
    "view.channel.rgb",
    "view.channel.red",
    "view.channel.green",
    "view.channel.blue",
    "view.extras",
    "view.show.selection",
    "view.show.grid",
    "view.show.guides",
    "view.show.slices",
    "view.show.notes",
    "view.show.count",
    "view.show.pixelGrid",
    "view.rulers",
    "view.snap",
    "view.snap.guides",
    "view.snap.grid",
    "view.snap.document",
    "view.lockGuides",
    "view.clearGuides",
    "window.tools",
    "window.toolsTwoColumns",
    "window.options",
    "window.dock",
    "window.workspace.reset",
    "layer.rename",
    "window.workspace.save",
    "window.nextDocument",
    "window.previousDocument",
    "file.new",
    "file.exportAs",
    "file.exportLayers",
    "file.exportSlices",
    "file.place",
    "image.imageSize",
    "image.canvasSize",
    "image.rotateArbitrary",
    "image.trim",
    "edit.fill",
    "edit.fillForeground",
    "edit.fillBackground",
    "edit.stroke",
    "edit.contentAwareFill",
    "edit.fade",
    "edit.defineBrush",
    "edit.definePattern",
    "select.selectAndMask",
    "select.modify.border",
    "select.modify.smooth",
    "select.modify.expand",
    "select.modify.contract",
    "select.modify.feather",
    "select.transform",
    "select.colorRange",
    "view.newGuide",
    "view.newGuideLayout",
    "layer.style",
    "layer.fill.solid",
    "layer.fill.pattern",
    "layer.fill.gradient",
    "edit.cut",
    "edit.copy",
    "edit.copyMerged",
    "edit.paste",
    "edit.pasteInPlace",
    "edit.pasteInto",
    "edit.pasteNew",
    "edit.clear",
    "edit.purge.clipboard",
    "edit.freeTransform",
    "edit.transform.again",
    "edit.transform.scale",
    "edit.transform.rotate",
    "edit.transform.skew",
    "edit.transform.distort",
    "edit.transform.perspective",
    "edit.transform.rotate180",
    "edit.transform.rotate90cw",
    "edit.transform.rotate90ccw",
    "edit.transform.flipH",
    "edit.transform.flipV",
    "select.grow",
    "select.similar",
    "select.subject",
    "view.guidesFromShape",
    "edit.defineShape",
];

/// A View menu toggle of the settings (`Toggle`): what it reads and what it sets.
type Get = fn(&crate::settings::EditorSettings) -> bool;
type Set = fn(&mut crate::settings::EditorSettings, bool);

fn toggle(id: &str) -> Option<(Get, Set)> {
    Some(match id {
        "view.extras" => (
            |s| s.show_selection_edges && s.show_guides,
            |s, v| {
                s.show_selection_edges = v;
                s.show_guides = v;
                s.show_slices = v;
                s.show_notes = v;
                s.show_count = v;
            },
        ),
        "view.show.selection" => (|s| s.show_selection_edges, |s, v| s.show_selection_edges = v),
        "view.show.grid" => (|s| s.show_grid, |s, v| s.show_grid = v),
        "view.show.guides" => (|s| s.show_guides, |s, v| s.show_guides = v),
        "view.show.slices" => (|s| s.show_slices, |s, v| s.show_slices = v),
        "view.show.notes" => (|s| s.show_notes, |s, v| s.show_notes = v),
        "view.show.count" => (|s| s.show_count, |s, v| s.show_count = v),
        "view.show.pixelGrid" => (|s| s.show_pixel_grid, |s, v| s.show_pixel_grid = v),
        "view.rulers" => (|s| s.show_rulers, |s, v| s.show_rulers = v),
        "view.snap" => (|s| s.snap, |s, v| s.snap = v),
        "view.snap.guides" => (|s| s.snap_to_guides, |s, v| s.snap_to_guides = v),
        "view.snap.grid" => (|s| s.snap_to_grid, |s, v| s.snap_to_grid = v),
        "view.snap.document" => (|s| s.snap_to_document, |s, v| s.snap_to_document = v),
        "view.lockGuides" => (|s| s.lock_guides, |s, v| s.lock_guides = v),
        _ => return None,
    })
}

fn channel(id: &str) -> Option<ChannelView> {
    Some(match id {
        "view.channel.rgb" => ChannelView::Composite,
        "view.channel.red" => ChannelView::Red,
        "view.channel.green" => ChannelView::Green,
        "view.channel.blue" => ChannelView::Blue,
        _ => return None,
    })
}

/// Whether the command has a port that runs it (whether it can run now is [`PhotoEditor::can_execute`]).
pub fn ported(id: &str) -> bool {
    PORTED.contains(&id)
        || crate::doc_commands::ports(id)
        || id.starts_with("window.panel.")
        || crate::adjustments::dialog_kind(id).is_some()
        || id.starts_with("filter.")
        || id == "image.adjust.shadowsHighlights"
}

impl PhotoEditor {
    /// `CanExecute`: whether the command runs now.
    pub fn can_execute(&self, id: &str) -> bool {
        if crate::doc_commands::ports(id) {
            return crate::doc_commands::can_execute(id, self.active_doc());
        }
        if let Some(panel) = id.strip_prefix("window.panel.") {
            return crate::dock::title(panel).is_some();
        }
        if crate::adjustments::dialog_kind(id).is_some() || crate::adjustments::filter_for_id(id).is_some() {
            return self.active_doc().is_some();
        }
        match id {
            "image.adjust.shadowsHighlights" => return self.active_doc().is_some(),
            "filter.last" => return self.has_last_filter() && self.active_doc().is_some(),
            "filter.convertSmart" => return crate::doc_commands::can_execute("layer.smart.convert", self.active_doc()),
            _ => {}
        }
        if !PORTED.contains(&id) {
            return false;
        }
        let doc = self.active_doc();
        let has_doc = doc.is_some();
        match id {
            "file.newFromRegion" => self.services.capture_region.is_some(),
            "file.newFromScreen" => self.services.capture_fullscreen.is_some(),
            "file.close" | "file.closeAll" | "file.save" | "file.saveAs" | "file.saveCopy" | "file.quickExport" => has_doc,
            "file.exportAs"
            | "file.exportLayers"
            | "file.place"
            | "image.imageSize"
            | "image.canvasSize"
            | "image.rotateArbitrary"
            | "image.trim" => has_doc,
            "file.exportSlices" => doc.is_some_and(|d| !d.slices.is_empty()),
            "edit.fill" | "edit.fillForeground" | "edit.fillBackground" | "edit.defineBrush" | "edit.definePattern" => has_doc,
            "edit.stroke" | "edit.contentAwareFill" => doc.is_some_and(|d| d.selection().is_some()),
            "edit.fade" => doc.is_some_and(|d| d.history().previous().is_some()),
            "select.selectAndMask" | "select.transform" => doc.is_some_and(|d| d.selection().is_some()),
            _ if id.starts_with("select.modify.") => doc.is_some_and(|d| d.selection().is_some()),
            "select.colorRange" | "select.subject" | "view.newGuide" | "view.newGuideLayout" => has_doc,
            "select.grow" | "select.similar" => doc.is_some_and(|d| d.selection().is_some()),
            "view.guidesFromShape" => doc.is_some_and(|d| d.active().is_some()),
            "edit.defineShape" => doc.is_some_and(|d| {
                d.active_path.is_some()
                    || d.active()
                        .is_some_and(|l| matches!(l.content, sharex_photo_editor::layer::LayerContent::Shape(_)))
            }),
            "layer.style" => doc.is_some_and(|d| d.active().is_some()),
            "layer.fill.solid" | "layer.fill.pattern" | "layer.fill.gradient" => has_doc,
            "edit.cut" | "edit.copy" | "edit.copyMerged" | "edit.pasteInPlace" | "edit.clear" => has_doc,
            "edit.pasteInto" => doc.is_some_and(|d| d.selection().is_some()),
            _ if id == "edit.freeTransform" || id.starts_with("edit.transform.") => doc.is_some_and(|d| d.active().is_some()),
            "file.revert" => doc.is_some_and(|d| d.file_path.is_some()),
            "file.upload" => has_doc && self.services.upload_image.is_some(),
            "file.runTasks" => has_doc && self.services.run_image_task.is_some(),
            "file.pin" => has_doc && self.services.pin_image.is_some(),
            "file.print" => has_doc && self.services.print_image.is_some(),
            "edit.undo" | "edit.stepBackward" => doc.is_some_and(|d| d.history().can_undo()),
            "edit.redo" | "edit.stepForward" => doc.is_some_and(|d| d.history().can_redo()),
            "edit.purge.history" => has_doc,
            "view.clearGuides" => doc.is_some_and(|d| !d.guides.is_empty()),
            "window.nextDocument" | "window.previousDocument" => self.docs.len() > 1,
            _ if id.starts_with("view.") && toggle(id).is_none() && id != "view.screenMode" => has_doc,
            _ => true,
        }
    }

    /// `IsChecked`: `Some` for a command that shows a check mark.
    pub fn is_checked(&self, id: &str) -> Option<bool> {
        if let Some((get, _)) = toggle(id) {
            return Some(get(&self.settings));
        }
        if let Some(c) = channel(id) {
            return Some(self.active_doc().is_some_and(|d| d.channel_view == c));
        }
        if let Some(checked) = crate::doc_commands::is_checked(id, self.active_doc()) {
            return Some(checked);
        }
        // The window's commands C# registers with an `isChecked`.
        Some(match id {
            "window.tools" => self.settings.toolbar_visible,
            "window.toolsTwoColumns" => self.settings.toolbar_two_columns,
            "window.options" => self.settings.options_visible,
            "window.dock" => self.settings.right_dock_visible,
            _ if id.starts_with("window.panel.") => crate::dock::is_visible(&self.dock.layout, &id["window.panel.".len()..]),
            _ => return None,
        })
    }

    /// `Execute`: runs the command when it can run; one that fails (a bitmap too big to make, say) is reported with
    /// its text and why (`PhotoEditorWindow_CouldNotComplete`), as the reference's try/catch does.
    pub fn execute(&mut self, id: &str) {
        // Nor while a tool drags (#909): the canvas holds the pointer until the release.
        if self.dialog_open() || self.tools.busy || self.tools.pointer_down {
            return;
        }
        self.run_reporting(id, |v| v.execute_command(id));
    }

    /// A command a panel's button calls itself rather than through `Execute` (the Layers panel's footer): it runs
    /// whether or not its `CanExecute` holds, and text being edited stays open (#1293).
    pub fn run_from_panel(&mut self, id: &str) {
        if self.dialog_open() || self.tools.busy || self.tools.pointer_down || self.active.is_none() {
            return;
        }
        self.run_reporting(id, |v| v.run_command(id));
    }

    /// Runs `f` for command `id`, reporting a failure as `Execute`'s try/catch does.
    fn run_reporting(&mut self, id: &str, f: impl FnOnce(&mut Self)) {
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self)));
        if let Err(panic) = run {
            let reason = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            let text = crate::commands::get(id)
                .map(|c| c.text.replace("...", ""))
                .unwrap_or_else(|| id.to_string());
            let message = tr(s::PhotoEditorWindow_CouldNotComplete)
                .replacen("{0}", &text, 1)
                .replacen("{1}", &reason, 1);
            self.show_message(message);
        }
    }

    fn execute_command(&mut self, id: &str) {
        if !self.can_execute(id) {
            if !ported(id) {
                log::warn!("Photo editor: the {id} command is not ported yet");
            }
            return;
        }
        // Menu commands act on committed content; undo and redo discard the pending edit themselves.
        if !matches!(id, "edit.undo" | "edit.redo" | "edit.stepBackward" | "edit.stepForward") {
            self.end_text_editing_now(true);
        }
        self.run_command(id);
    }

    /// The command itself (`command.Execute(this)`).
    pub(crate) fn run_command(&mut self, id: &str) {
        if let Some((get, set)) = toggle(id) {
            let on = get(&self.settings);
            set(&mut self.settings, !on);
            // `Toggle` ends with `ApplyVisibility`.
            self.apply_visibility();
            self.touch();
            return;
        }
        if let Some(c) = channel(id) {
            if let Some(i) = self.active {
                let entry = &mut self.docs[i];
                entry.doc.channel_view = c;
                let bounds = entry.doc.bounds();
                entry.display.mark_dirty(None, bounds);
                // `SetChannelView` ends with `RefreshPanels`.
                self.panels_refreshed();
            }
            return;
        }
        if crate::doc_commands::ports(id) {
            return self.execute_document_command(id);
        }
        if let Some(kind) = crate::adjustments::dialog_kind(id) {
            return self.adjustment_dialog(kind);
        }
        if let Some(filter) = crate::adjustments::filter_for_id(id) {
            return self.run_filter(filter, None);
        }
        match id {
            "image.adjust.shadowsHighlights" => return self.shadows_highlights(),
            "filter.last" => return self.repeat_last_filter(),
            // `ConvertToSmartObject`, as Layer > Smart Objects > Convert to Smart Object.
            "filter.convertSmart" => return self.execute_document_command("layer.smart.convert"),
            _ => {}
        }
        match id {
            "file.open" => self.open_dialog(),
            "edit.preferences" => self.preferences(),
            "edit.shortcuts" => self.keyboard_shortcuts(),
            "edit.toolbar" => self.customize_toolbar(),
            "file.new" => self.new_document(),
            "file.exportAs" => self.export_as(),
            "file.exportLayers" => self.export_layers(),
            "file.exportSlices" => self.export_slices(),
            "file.place" => self.place(),
            "image.imageSize" => self.image_size(),
            "image.canvasSize" => self.canvas_size(),
            "image.rotateArbitrary" => self.rotate_arbitrary(),
            "image.trim" => self.trim(),
            "edit.fill" => self.fill(),
            "edit.fillForeground" => self.fill_with(id, self.foreground),
            "edit.fillBackground" => self.fill_with(id, self.background),
            "edit.stroke" => self.stroke(),
            "edit.contentAwareFill" => self.content_aware_fill(),
            "edit.fade" => self.fade(),
            "edit.defineBrush" => self.define_brush(),
            "edit.definePattern" => self.define_pattern(),
            "select.selectAndMask" => self.select_and_mask(),
            "select.transform" => self.transform_selection(),
            "select.colorRange" => self.color_range(),
            "select.grow" => self.grow_similar(true),
            "select.similar" => self.grow_similar(false),
            "select.subject" => self.select_subject(),
            "view.guidesFromShape" => self.guides_from_shape(),
            "edit.defineShape" => self.define_shape(),
            "view.newGuide" => self.new_guide(),
            "view.newGuideLayout" => self.new_guide_layout(),
            "layer.style" => self.layer_style(),
            "layer.fill.solid" => self.new_fill_layer(sharex_photo_editor::kinds::FillKind::SolidColor),
            "layer.fill.pattern" => self.new_fill_layer(sharex_photo_editor::kinds::FillKind::Pattern),
            "layer.fill.gradient" => self.new_fill_layer(sharex_photo_editor::kinds::FillKind::Gradient),
            "edit.cut" => self.copy_core(false, true),
            "edit.copy" => self.copy_core(false, false),
            "edit.copyMerged" => self.copy_core(true, false),
            "edit.paste" => self.paste(false, false),
            "edit.pasteInPlace" => self.paste(true, false),
            "edit.pasteInto" => self.paste(true, true),
            "edit.pasteNew" => self.new_from_clipboard(),
            "edit.clear" => self.clear(id),
            "edit.purge.clipboard" => self.purge_clipboard(),
            "edit.transform.again" => self.transform_again(),
            _ if crate::transform_commands::quick_for(id).is_some() => {
                if let Some(quick) = crate::transform_commands::quick_for(id) {
                    self.quick_transform(quick);
                }
            }
            _ if crate::transform_commands::mode_for(id).is_some() => {
                if let Some((mode, name)) = crate::transform_commands::mode_for(id) {
                    self.begin_transform(mode, name);
                }
            }
            _ if crate::select_dialogs::Modify::from_id(id).is_some() => {
                if let Some(modify) = crate::select_dialogs::Modify::from_id(id) {
                    self.modify_selection(modify);
                }
            }
            "file.newFromClipboard" => self.new_from_clipboard(),
            "file.newFromRegion" | "file.newFromScreen" => self.new_from_capture(id == "file.newFromScreen"),
            "file.close" => {
                if let Some(i) = self.active {
                    self.request_close(i, Box::new(|_, _| {}));
                }
            }
            "file.closeAll" => self.close_all(Box::new(|_, _| {})),
            "layer.rename" => self.rename_layer(None, sharex_l10n::photo_editor::EditorCommands_LayerProperties),
            "file.save" | "file.saveAs" => self.save_document(id == "file.saveAs", Box::new(|_, _| {})),
            "file.saveCopy" => self.save_copy(),
            "file.revert" => self.revert(),
            "file.quickExport" => self.quick_export(),
            "file.upload" => self.send_flat(|s| s.upload_image.clone()),
            "file.pin" => self.send_flat(|s| s.pin_image.clone()),
            "file.print" => self.send_flat(|s| s.print_image.clone()),
            "file.runTasks" => {
                let path = self.active_doc().and_then(|d| d.file_path.clone());
                if let (Some(f), Some(image)) = (self.services.run_image_task.clone(), self.flattened()) {
                    f(image, path);
                }
            }
            // `w.Close()`: as the caption's close button.
            "file.exit" => self.request_window_close(),
            "edit.undo" | "edit.stepBackward" => self.history_step(true),
            "edit.redo" | "edit.stepForward" => self.history_step(false),
            "edit.purge.history" => {
                if let Some(i) = self.active {
                    self.docs[i].doc.history_mut().purge();
                }
                // `w.RefreshPanels()`, also when the history's place reads the same afterwards (#1297).
                self.panels_refreshed();
            }
            "color.swap" => {
                let (fg, bg) = (self.foreground, self.background);
                self.set_foreground(bg);
                self.set_background(fg);
            }
            "color.reset" => {
                // `ResetColors`: black and white.
                self.set_foreground(sharex_photo_editor::color::Color::BLACK);
                self.set_background(sharex_photo_editor::color::Color::WHITE);
            }
            "view.screenMode" => self.cycle_screen_mode(),
            "view.zoomIn" | "view.zoomOut" => {
                self.with_view(|v| {
                    let center = (v.viewport.0 / 2.0, v.viewport.1 / 2.0);
                    v.zoom_step(id == "view.zoomIn", center)
                });
                // `Zoom` ends with `RefreshPanels`.
                self.panels_refreshed();
            }
            "view.fit" => self.with_view(|v| v.fit_on_screen()),
            "view.fill" => self.with_view(|v| v.fill_screen()),
            "view.100" => self.with_view(|v| v.actual_pixels()),
            "view.200" => self.with_view(|v| {
                let center = (v.viewport.0 / 2.0, v.viewport.1 / 2.0);
                v.zoom_at(2.0, center)
            }),
            "view.resetRotation" => self.with_view(|v| v.rotation = 0.0),
            "view.clearGuides" => {
                if let Some(i) = self.active {
                    self.docs[i].doc.guides.clear();
                    self.docs[i].doc.commit(tr(s::EditorCommands_ClearGuides));
                }
                self.touch();
            }
            "window.tools" => {
                self.settings.toolbar_visible = !self.settings.toolbar_visible;
                self.apply_visibility();
            }
            "window.toolsTwoColumns" => {
                self.settings.toolbar_two_columns = !self.settings.toolbar_two_columns;
            }
            "window.options" => {
                self.settings.options_visible = !self.settings.options_visible;
                self.apply_visibility();
            }
            "window.dock" => {
                self.settings.right_dock_visible = !self.settings.right_dock_visible;
                self.apply_visibility();
            }
            // `ResetEssentials`: the toolbar, options bar and dock shown, the dock 300 wide, the default panels.
            "window.workspace.reset" => {
                self.settings.toolbar_visible = true;
                self.settings.options_visible = true;
                self.settings.right_dock_visible = true;
                self.settings.right_dock_width = 300.0;
                self.dock.layout = crate::dock::default_layout();
                self.apply_visibility();
            }
            _ if id.starts_with("window.panel.") => {
                crate::dock::toggle(&mut self.dock.layout, &id["window.panel.".len()..]);
            }
            "window.workspace.save" => {
                self.save_settings();
                self.set_status(Some(tr(s::EditorCommands_WorkspaceSaved).to_string()));
            }
            "window.nextDocument" | "window.previousDocument" => {
                // `CycleDocument`.
                let count = self.docs.len() as i64;
                let index = self.active.unwrap_or(0) as i64;
                let delta = if id == "window.nextDocument" { 1 } else { -1 };
                self.activate((((index + delta) % count + count) % count) as usize);
            }
            _ => {}
        }
        self.touch();
    }

    /// Undo or redo, then `AfterHistoryChange`: the whole canvas is redrawn.
    pub fn history_step(&mut self, back: bool) {
        let Some(i) = self.active else { return };
        let entry = &mut self.docs[i];
        if back {
            entry.doc.undo();
        } else {
            entry.doc.redo();
        }
        let bounds = entry.doc.bounds();
        entry.display.mark_dirty(None, bounds);
        // `AfterHistoryChange`: an editing in progress is dropped, and a Free Transform whose layer was replaced.
        self.finish_text_editing(false);
        if self.tools.manager.is_some() {
            self.with_tools(|m, h| m.abandon_transform(h));
        }
        self.touch();
    }

    fn with_view(&mut self, f: impl FnOnce(&mut crate::view::ViewState)) {
        if let Some(i) = self.active {
            f(&mut self.docs[i].view);
        }
        self.touch();
    }

    /// `CycleScreenMode`: standard, maximized with the menu, full screen. The view applies the window state.
    pub fn cycle_screen_mode(&mut self) {
        self.screen_mode = self.screen_mode.next();
        self.apply_visibility();
        self.touch();
    }

    /// `SendFlat`: the flattened document to one of the host's services.
    fn send_flat(&mut self, service: impl FnOnce(&crate::editor::PhotoEditorServices) -> Option<crate::editor::ImageAction>) {
        let Some(f) = service(&self.services) else { return };
        if let Some(image) = self.flattened() {
            f(image);
        }
    }

    /// `NewFromCaptureAsync`: a region or full screen capture through the host, the image as a new document titled
    /// "Screenshot". The host's capture callback answers with the image (or `None`) through
    /// [`PhotoEditor::finish_capture`].
    fn new_from_capture(&mut self, full_screen: bool) {
        let request = if full_screen {
            self.services.capture_fullscreen.clone()
        } else {
            self.services.capture_region.clone()
        };
        let Some(request) = request else { return };
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let answer = slot.clone();
        request(Box::new(move |image| *answer.borrow_mut() = Some(image)));
        self.ext::<CaptureAnswer>().0 = Some(slot);
        self.poll_capture();
    }

    /// Takes the capture's answer once the host gave it.
    pub(crate) fn awaiting_capture(&self) -> bool {
        self.ext_ref::<CaptureAnswer>().is_some_and(|a| a.0.is_some())
    }
    pub fn poll_capture(&mut self) {
        let slot = self.ext::<CaptureAnswer>().0.clone();
        let Some(slot) = slot else { return };
        let answered = slot.borrow_mut().take();
        if let Some(image) = answered {
            self.ext::<CaptureAnswer>().0 = None;
            self.finish_capture(image);
        }
    }

    /// The capture finished: the image as a new document titled "Screenshot" whether or not it came.
    pub fn finish_capture(&mut self, image: Option<image::RgbaImage>) {
        if let Some(image) = image {
            self.open_image(image, Some(tr(s::EditorCommands_Screenshot).to_string()));
        }
    }
}

/// The capture the host is still answering (`NewFromCaptureAsync`).
#[derive(Default)]
struct CaptureAnswer(Option<std::rc::Rc<std::cell::RefCell<Option<Option<image::RgbaImage>>>>>);
