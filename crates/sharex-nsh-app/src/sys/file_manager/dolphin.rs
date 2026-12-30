//! Dolphin service menu (`~/.local/share/kio/servicemenus/*.desktop`).

use super::{Action, exec_line, header};
use std::path::Path;

pub fn file_name(action: Action) -> String {
    format!("sharex-{}.desktop", action.id())
}

pub fn build(exe: &Path, action: Action, label: &str) -> String {
    format!(
        "{header}[Desktop Entry]\nType=Service\nServiceTypes=KonqPopupMenu/Plugin\nMimeType={mime}\nActions={group};\nX-KDE-StartupNotify=false\n\n[Desktop Action {group}]\nName={name}\nExec={exec}\n",
        header = header(&[action]),
        mime = action.mime_types(),
        group = action.group(),
        name = super::desktop_value(label),
        exec = exec_line(exe, action, action.field_code()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_upload_service_menu_is_written_exactly() {
        let text = build(
            Path::new("/opt/Share X/sharex"),
            Action::Upload,
            "Upload with ShareX",
        );
        assert_eq!(
            text,
            "# Created by ShareX\n# ShareX-Action: upload\n[Desktop Entry]\nType=Service\nServiceTypes=KonqPopupMenu/Plugin\nMimeType=all/allfiles;inode/directory;\nActions=ShareXUpload;\nX-KDE-StartupNotify=false\n\n[Desktop Action ShareXUpload]\nName=Upload with ShareX\nExec=\"/opt/Share X/sharex\" %F\n"
        );
        assert_eq!(file_name(Action::Upload), "sharex-upload.desktop");
    }

    #[test]
    fn the_image_editor_service_menu_applies_to_images_and_takes_one_file() {
        let text = build(Path::new("/usr/bin/sharex"), Action::EditImage, "Edit");
        assert!(text.contains("MimeType=image/*;\n"));
        assert!(text.contains("Exec=\"/usr/bin/sharex\" -ImageEditor %f\n"));
    }
}
