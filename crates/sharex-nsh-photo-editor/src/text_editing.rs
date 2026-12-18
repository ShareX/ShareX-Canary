//! In-place text editing of a type layer (`text_editing.rs`): the core's [`TextEditing`] and the text the view's box
//! holds. The box's text goes to the layer through [`crate::editor::PhotoEditor::text_edit_set`].

use sharex_photo_editor::tools::TextEditing;

/// The type layer being edited on the canvas (`TextEditor`).
pub struct TextEditor {
    pub core: TextEditing,
}

impl TextEditor {
    pub fn new(core: TextEditing) -> Self {
        TextEditor { core }
    }
}

/// Where the editor keeps the editing in progress.
#[derive(Default)]
pub struct TextEditorSlot(pub Option<TextEditor>);
