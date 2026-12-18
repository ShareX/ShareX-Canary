//! The panels' model: Layers, Properties, History, Channels, Paths, Navigator, Info, Color, Swatches, Adjustments and
//! Brushes. (Owner: panels.)

use crate::editor::PhotoEditor;
use sharex_photo_editor::PhotoDocument;
use sharex_photo_editor::commands::CommandOutcome;

impl PhotoEditor {
    /// `RunPanel`: a panel command on the active document that records a history state or says why not.
    pub fn run_panel(&mut self, f: impl FnOnce(&mut PhotoDocument) -> Result<CommandOutcome, String>) {
        let Some(doc) = self.active_doc_mut() else { return };
        match f(doc) {
            Ok(CommandOutcome::Message(key)) => self.show_message(sharex_l10n::tr(key).to_string()),
            Ok(CommandOutcome::Committed(_)) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.invalidate(None);
                }
            }
            Ok(CommandOutcome::Nothing) => {}
            Err(message) => self.show_message(message),
        }
        self.panels_refreshed();
    }
}
