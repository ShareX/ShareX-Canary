/// The menu's commands for a document with or without a selection; `None` is a separator.
pub(crate) fn items(has_selection: bool) -> &'static [Option<&'static str>] {
    if has_selection {
        &[
            Some("select.deselect"),
            Some("select.inverse"),
            Some("select.modify.feather"),
            Some("select.selectAndMask"),
            None,
            Some("layer.newViaCopy"),
            Some("layer.newViaCut"),
            Some("edit.fill"),
            Some("edit.stroke"),
            Some("edit.contentAwareFill"),
            Some("edit.freeTransform"),
            Some("paths.fromSelection"),
        ]
    } else {
        &[
            Some("select.all"),
            Some("select.reselect"),
            None,
            Some("edit.undo"),
            Some("edit.redo"),
            Some("edit.paste"),
            None,
            Some("edit.freeTransform"),
            Some("layer.duplicate"),
        ]
    }
}
