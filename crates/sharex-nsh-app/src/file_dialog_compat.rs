//! Thin adapter bridging NSH 0.10's `OpenDialog` / `SaveDialog` / `pick_paths` / `pick_save_path`
//! call sites in `sharex-nsh-app` onto NSH 0.11's unified `nsh_core::file_dialog::FileDialog`.

use std::path::PathBuf;

use nsh_core::file_dialog::{FileDialog, FileFilter};

#[derive(Clone, Debug)]
pub(crate) struct OpenDialog {
    dialog: FileDialog,
    folders: bool,
    multiple: bool,
}

impl OpenDialog {
    pub(crate) fn files() -> Self {
        Self {
            dialog: FileDialog::new(),
            folders: false,
            multiple: false,
        }
    }

    pub(crate) fn folders() -> Self {
        Self {
            dialog: FileDialog::new(),
            folders: true,
            multiple: false,
        }
    }

    pub(crate) fn title(mut self, title: impl Into<String>) -> Self {
        self.dialog = self.dialog.title(title);
        self
    }

    #[allow(dead_code)]
    pub(crate) fn directory(mut self, dir: impl Into<PathBuf>) -> Self {
        self.dialog = self.dialog.directory(dir);
        self
    }

    pub(crate) fn filter(mut self, filter: FileFilter) -> Self {
        self.dialog = self.dialog.filter(filter);
        self
    }

    pub(crate) fn multiple(mut self, multiple: bool) -> Self {
        self.multiple = multiple;
        self
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SaveDialog {
    dialog: FileDialog,
}

impl SaveDialog {
    pub(crate) fn new() -> Self {
        Self {
            dialog: FileDialog::new(),
        }
    }

    pub(crate) fn title(mut self, title: impl Into<String>) -> Self {
        self.dialog = self.dialog.title(title);
        self
    }

    #[allow(dead_code)]
    pub(crate) fn directory(mut self, dir: impl Into<PathBuf>) -> Self {
        self.dialog = self.dialog.directory(dir);
        self
    }

    pub(crate) fn file_name(mut self, name: impl Into<String>) -> Self {
        self.dialog = self.dialog.file_name(name);
        self
    }

    pub(crate) fn filter(mut self, filter: FileFilter) -> Self {
        self.dialog = self.dialog.filter(filter);
        self
    }
}

pub(crate) fn pick_paths(
    dialog: OpenDialog,
) -> impl std::future::Future<Output = Result<Option<Vec<PathBuf>>, String>> {
    enum Pending {
        Many(nsh_core::element::Answer<Result<Vec<PathBuf>, String>>),
        One(nsh_core::element::Answer<Result<Option<PathBuf>, String>>),
    }
    let pending = match (dialog.folders, dialog.multiple) {
        (true, true) => Pending::Many(dialog.dialog.open_folders()),
        (true, false) => Pending::One(dialog.dialog.open_folder()),
        (false, true) => Pending::Many(dialog.dialog.open_files()),
        (false, false) => Pending::One(dialog.dialog.open_file()),
    };
    async move {
        let paths = match pending {
            Pending::Many(a) => a.await?,
            Pending::One(a) => a.await?.into_iter().collect(),
        };
        Ok(if paths.is_empty() { None } else { Some(paths) })
    }
}

pub(crate) fn pick_save_path(
    dialog: SaveDialog,
) -> nsh_core::element::Answer<Result<Option<PathBuf>, String>> {
    dialog.dialog.save_file()
}
