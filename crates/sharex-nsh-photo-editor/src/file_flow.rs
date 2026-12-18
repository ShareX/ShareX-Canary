use crate::{
    dialog::{FileKind, FormDialog, NumberSpec},
    editor::{PhotoEditor, Then},
};
use sharex_core::files::{file_name, file_stem};
use sharex_l10n::{photo_editor as s, tr};
use sharex_photo_editor::{PhotoDocument, image_io};
use std::path::{Path, PathBuf};
pub fn is_layered(doc: &PhotoDocument) -> bool {
    let layers = doc.all_layers();
    layers.len() > 1 || layers.iter().any(|l| !l.is_raster()) || !doc.channels.is_empty() || !doc.paths.is_empty()
}

/// Whether the file at `path` takes a quality (`.jpg`, `.jpeg`, `.webp`).
pub fn asks_quality(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("jpg" | "jpeg" | "webp")
    )
}

/// A picked name without an extension gets the default type's (the dialog's first file type: the project format for a
/// layered document, else PNG), as the system's save dialog adds the selected type's.
pub fn with_extension(path: PathBuf, project_first: bool) -> PathBuf {
    if path.extension().is_some() {
        return path;
    }
    let ext = if project_first {
        sharex_photo_editor::project::PROJECT_EXTENSION.trim_start_matches('.')
    } else {
        "png"
    };
    path.with_extension(ext)
}

/// The save dialog's file types (`PickSaveFileAsync`'s `FileTypeChoices`): every format the editor saves, in
/// `ImageIO.Formats` order, the project format first for a layered document and last otherwise.
pub fn save_types(project_first: bool) -> Vec<(String, Vec<String>)> {
    let mut formats: Vec<_> = image_io::formats().into_iter().filter(|f| f.can_save).collect();
    if !project_first {
        // A stable sort, as `OrderBy` is: only the project format moves.
        formats.sort_by_key(|f| f.extensions.first() == Some(&sharex_photo_editor::project::PROJECT_EXTENSION));
    }
    formats
        .into_iter()
        .map(|f| (f.name, f.extensions.iter().map(|e| e.trim_start_matches('.').to_string()).collect()))
        .collect()
}

/// The types of `PickOpenFilesAsync` (Open, Place Embedded, Place into Frame): All supported images, then each
/// format the editor opens, then every file. An extension loses the format's dot.
pub fn open_file_types() -> Vec<(String, Vec<String>)> {
    let formats = image_io::formats();
    let all = formats.iter().flat_map(|f| f.extensions.iter().map(|x| x.trim_start_matches('.').to_string())).collect();
    let mut types = vec![(tr(s::ImageIO_AllSupportedImages).to_string(), all)];
    types.extend(formats.into_iter().map(|f| (f.name, f.extensions.iter().map(|x| x.trim_start_matches('.').into()).collect())));
    types.push(("All files".to_string(), vec!["*".to_string()]));
    types
}

impl PhotoEditor {
    pub fn open_dialog(&mut self) {
        let types = open_file_types();
        self.request_files(
            FileKind::OpenFiles,
            tr(s::EditorCommands_Open),
            String::new(),
            types,
            self.services.default_folder.clone(),
            Box::new(|e, paths| {
                for p in paths {
                    e.open_file(&p)
                }
            }),
        )
    }
    pub fn save_document(&mut self, ask: bool, then: Then) {
        if let Some(id) = self.active_doc_id() {
            self.save_document_id(id, ask, then)
        } else {
            then(self, false)
        }
    }
    pub fn save_document_id(&mut self, id: u64, ask: bool, then: Then) {
        let Some(i) = self.doc_index(id) else { return then(self, false) };
        let d = &self.docs[i].doc;
        if let Some(p) = d.file_path.clone().filter(|_| !ask) {
            if is_layered(d) && !image_io::is_project(&p) {
                self.confirm(
                    tr(s::EditorCommands_Save).into(),
                    tr(s::EditorCommands_FormatDoesNotSupportLayers).replace("{0}", &file_name(&p)),
                    Some(tr(s::EditorCommands_Flatten).into()),
                    Some(tr(s::EditorCommands_SaveAsProject).into()),
                    true,
                    move |e, a| match a {
                        None => then(e, false),
                        Some(true) => e.quality(id, p, then),
                        Some(false) => e.save_document_id(id, true, then),
                    },
                );
            } else {
                self.quality(id, p, then)
            }
            return;
        }
        let project = is_layered(d);
        self.request_files(
            FileKind::SaveFile,
            tr(s::EditorCommands_SaveAs),
            format!("{}.{}", file_stem(&d.title), if project { "sxpe" } else { "png" }),
            save_types(project),
            d.file_path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_owned)
                .or(self.services.default_folder.clone()),
            Box::new(move |e, paths| match paths.into_iter().next() {
                Some(p) => e.quality(id, with_extension(p, project), then),
                None => then(e, false),
            }),
        )
    }
    fn quality(&mut self, id: u64, p: PathBuf, then: Then) {
        if !asks_quality(&p) {
            return self.write_doc(id, p, 90, then);
        }
        let then = std::rc::Rc::new(std::cell::RefCell::new(Some(then)));
        let cancel = then.clone();
        self.show_form(
            FormDialog::new(tr(s::EditorCommands_Save), 320.)
                .slider("quality", "Quality", NumberSpec::whole(1, 100, 90))
                .on_ok(move |e, v| {
                    if let Some(f) = then.borrow_mut().take() {
                        e.write_doc(id, p, v.int("quality") as u8, f)
                    }
                })
                .on_cancel(move |e, _| {
                    if let Some(f) = cancel.borrow_mut().take() {
                        f(e, false)
                    }
                }),
        )
    }
    fn write_doc(&mut self, id: u64, p: PathBuf, q: u8, then: Then) {
        let Some(i) = self.doc_index(id) else { return then(self, false) };
        let d = &mut self.docs[i].doc;
        if let Err(err) = image_io::save(d, &p, q) {
            let name = file_name(&p);
            self.show_message(crate::edit_dialogs::format(tr(s::EditorCommands_CouldNotSaveFile), &[&name, &err.to_string()]));
            return then(self, false);
        }
        d.title = file_name(&p);
        d.file_path = Some(p.clone());
        d.is_dirty = false;
        self.settings.add_recent_file(&p.to_string_lossy());
        self.refresh_start_screen();
        self.set_status(Some(tr(s::EditorCommands_SavedPath).replace("{0}", &p.to_string_lossy())));
        then(self, true)
    }
    pub fn save_copy(&mut self) {
        self.copy_to(false)
    }
    pub fn quick_export(&mut self) {
        self.copy_to(true)
    }
    fn copy_to(&mut self, flat: bool) {
        let Some(i) = self.active else { return };
        let id = self.docs[i].id;
        self.request_files(
            FileKind::SaveFile,
            tr(if flat {
                s::EditorCommands_QuickExportAsPng
            } else {
                s::EditorCommands_SaveACopy
            }),
            if flat {
                format!("{}.png", file_stem(&self.docs[i].doc.title))
            } else {
                format!("{}.png", crate::edit_dialogs::format(tr(s::LayerNames_Copy), &[&file_stem(&self.docs[i].doc.title)]))
            },
            save_types(false),
            self.services.default_folder.clone(),
            Box::new(move |e, paths| {
                let (Some(i), Some(p)) = (e.doc_index(id), paths.into_iter().next()) else {
                    return;
                };
                let p = with_extension(p, false);
                let d = &e.docs[i].doc;
                let result = if flat {
                    image_io::save_bitmap(&sharex_photo_editor::compositor::flatten(d), &p, 90, false)
                } else {
                    image_io::save(d, &p, 90)
                };
                let path = p.to_string_lossy();
                match result {
                    Ok(()) if flat => e.set_status(Some(crate::edit_dialogs::format(tr(s::EditorCommands_ExportedPath), &[&path]))),
                    Ok(()) => e.set_status(Some(crate::edit_dialogs::format(tr(s::EditorCommands_SavedCopyTo), &[&path]))),
                    Err(err) if flat => e.show_message(crate::edit_dialogs::format(tr(s::EditorCommands_CouldNotExport), &[&err.to_string()])),
                    Err(err) => e.show_message(crate::edit_dialogs::format(tr(s::EditorCommands_CouldNotSave), &[&err.to_string()])),
                }
            }),
        )
    }
    pub fn revert(&mut self) {
        let Some(d) = self.active_doc_mut() else { return };
        let Some(p) = &d.file_path else { return };
        match image_io::open(p) {
            Ok(src) => {
                d.restore_state(&src.capture_state());
                d.commit(tr(s::EditorCommands_Revert));
                d.is_dirty = false;
                d.invalidate(None);
                self.panels_refreshed()
            }
            Err(err) => self.show_message(crate::edit_dialogs::format(tr(s::EditorCommands_CouldNotRevert), &[&err.to_string()])),
        }
    }
}
