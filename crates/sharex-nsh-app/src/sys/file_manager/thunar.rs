//! Thunar Send To entry (`~/.local/share/Thunar/sendto/*.desktop`): Thunar reads one application entry per item of its
//! Send To submenu from that folder, so ShareX never edits Thunar's own `uca.xml`. An entry without `MimeType` is
//! offered for every file and folder. With several images selected, the `%f` entry starts the image editor once per
//! file, as Dolphin does.

use super::{Action, exec_line, header};
use std::path::Path;

/// The MIME type of each of ShareX's image extensions (`sharex_core::files::IMAGE_EXTENSIONS`), as shared-mime-info
/// names them. Thunar's Send To matches a file's type against each listed type and ignores `image/*` (Thunar 4.20,
/// 5 Dec 2026), so the image editor entry lists them one by one.
const IMAGE_TYPES: [(&str, &str); 7] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("bmp", "image/bmp"),
    ("ico", "image/vnd.microsoft.icon"),
    ("webp", "image/webp"),
];

pub fn file_name(action: Action) -> String {
    format!("sharex-{}.desktop", action.id())
}

/// The `MimeType` line: none for the upload entry (`all/allfiles`, which Dolphin knows, matches nothing in Thunar), and
/// every image type once for the image editor.
fn mime_line(action: Action) -> String {
    match action {
        Action::Upload => String::new(),
        Action::EditImage => {
            let mut types: Vec<&str> = Vec::new();
            for (_, mime) in IMAGE_TYPES {
                if !types.contains(&mime) {
                    types.push(mime);
                }
            }
            format!("MimeType={};\n", types.join(";"))
        }
    }
}

pub fn build(exe: &Path, action: Action, label: &str) -> String {
    format!(
        "{header}[Desktop Entry]\nType=Application\nVersion=1.0\nName={name}\nExec={exec}\n{mime}Terminal=false\nStartupNotify=false\n",
        header = header(&[action]),
        name = super::desktop_value(label),
        exec = exec_line(exe, action, action.field_code()),
        mime = mime_line(action),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_upload_entry_is_written_exactly_and_applies_to_everything() {
        let text = build(
            Path::new("/opt/Share X/sharex"),
            Action::Upload,
            "Upload with ShareX",
        );
        assert_eq!(
            text,
            "# Created by ShareX\n# ShareX-Action: upload\n[Desktop Entry]\nType=Application\nVersion=1.0\nName=Upload with ShareX\nExec=\"/opt/Share X/sharex\" %F\nTerminal=false\nStartupNotify=false\n"
        );
        assert_eq!(file_name(Action::Upload), "sharex-upload.desktop");
    }

    #[test]
    fn the_image_editor_entry_lists_each_image_type_and_takes_one_file() {
        let text = build(Path::new("/usr/bin/sharex"), Action::EditImage, "Edit");
        assert!(
            text.contains("MimeType=image/png;image/jpeg;image/gif;image/bmp;image/vnd.microsoft.icon;image/webp;\n"),
            "{text}"
        );
        assert!(!text.contains('*'), "Thunar ignores wildcards: {text}");
        assert!(
            text.contains("Exec=\"/usr/bin/sharex\" -ImageEditor %f\n"),
            "{text}"
        );
        assert_eq!(file_name(Action::EditImage), "sharex-edit-image.desktop");
    }

    #[test]
    fn every_image_extension_of_sharex_has_its_type() {
        let mut ours: Vec<&str> = IMAGE_TYPES.iter().map(|(ext, _)| *ext).collect();
        let mut core = sharex_core::files::IMAGE_EXTENSIONS.to_vec();
        ours.sort_unstable();
        core.sort_unstable();
        assert_eq!(ours, core);
    }
}
