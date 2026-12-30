//! Nemo action (`~/.local/share/nemo/actions/*.nemo_action`). `Quote=double` makes Nemo wrap each path of `%F` in
//! double quotes, so names with spaces stay one argument; a file name that itself contains a quote may be split by Nemo
//! (D007). Nemo does not unescape `%%` in `Exec`, so the executable's path is quoted without doubling `%`, and a path
//! with a `%` is refused by the caller.
//!
//! The upload action takes any selection with `Extensions=any;`: Nemo reads `any` as "every file and folder" only when
//! it is the list's one entry. In a longer list it is an ordinary suffix, so `any;none;dir;` offered the action for
//! folders and files without an extension only, and never for `shot.png` (checked with Nemo 6.4.5, 4 Dec 2026).

use super::{Action, desktop_quote_with, exec_line_with, header};
use std::path::Path;

pub fn file_name(action: Action) -> String {
    format!("sharex-{}.nemo_action", action.id())
}

pub fn build(exe: &Path, action: Action, label: &str) -> String {
    let (selection, filter) = match action {
        Action::Upload => ("notnone", "Extensions=any;\n"),
        Action::EditImage => ("s", "Mimetypes=image/*;\n"),
    };
    format!(
        "{header}[Nemo Action]\nName={name}\nComment={name}\nExec={exec}\nQuote=double\nSelection={selection}\n{filter}",
        header = header(&[action]),
        name = super::desktop_value(label),
        exec = exec_line_with(
            &desktop_quote_with(&exe.to_string_lossy(), false),
            action,
            "%F"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_upload_action_is_written_exactly() {
        assert_eq!(
            build(
                Path::new("/opt/Share X/sharex"),
                Action::Upload,
                "Upload with ShareX"
            ),
            "# Created by ShareX\n# ShareX-Action: upload\n[Nemo Action]\nName=Upload with ShareX\nComment=Upload with ShareX\nExec=\"/opt/Share X/sharex\" %F\nQuote=double\nSelection=notnone\nExtensions=any;\n"
        );
        assert_eq!(file_name(Action::Upload), "sharex-upload.nemo_action");
    }

    #[test]
    fn a_percent_sign_is_not_doubled() {
        assert!(
            build(Path::new("/100%/sharex"), Action::Upload, "U")
                .contains("Exec=\"/100%/sharex\" %F\n")
        );
    }

    #[test]
    fn the_image_editor_action_takes_one_image() {
        let text = build(Path::new("/usr/bin/sharex"), Action::EditImage, "Edit");
        assert!(text.contains("Exec=\"/usr/bin/sharex\" -ImageEditor %F\n"));
        assert!(text.contains("Selection=s\nMimetypes=image/*;\n"));
    }
}
