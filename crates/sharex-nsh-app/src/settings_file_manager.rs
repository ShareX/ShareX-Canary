//! Linux file manager integration wrapper reusing `sharex-app`'s Dolphin, Nautilus, Nemo, and Thunar builders.

#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

#[path = "sys/file_manager/dolphin.rs"]
mod dolphin;
#[path = "sys/file_manager/nautilus.rs"]
mod nautilus;
#[path = "sys/file_manager/nemo.rs"]
mod nemo;
#[path = "sys/file_manager/thunar.rs"]
mod thunar;

use std::path::{Path, PathBuf};

pub const MARKER: &str = "# Created by ShareX";
const ACTION_TAG: &str = "# ShareX-Action: ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Upload,
    EditImage,
}

pub const ACTIONS: [Action; 2] = [Action::Upload, Action::EditImage];

impl Action {
    fn id(self) -> &'static str {
        match self {
            Action::Upload => "upload",
            Action::EditImage => "edit-image",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        ACTIONS.into_iter().find(|a| a.id() == id.trim())
    }

    fn group(self) -> &'static str {
        match self {
            Action::Upload => "ShareXUpload",
            Action::EditImage => "ShareXEditImage",
        }
    }

    fn switches(self) -> &'static [&'static str] {
        match self {
            Action::Upload => &[],
            Action::EditImage => &["-ImageEditor"],
        }
    }

    fn field_code(self) -> &'static str {
        match self {
            Action::Upload => "%F",
            Action::EditImage => "%f",
        }
    }

    fn mime_types(self) -> &'static str {
        match self {
            Action::Upload => "all/allfiles;inode/directory;",
            Action::EditImage => "image/*;",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Labels {
    pub upload: String,
    pub edit_image: String,
}

impl Labels {
    pub fn get(&self, action: Action) -> &str {
        match action {
            Action::Upload => &self.upload,
            Action::EditImage => &self.edit_image,
        }
    }
}

pub(crate) fn exec_line(exe: &Path, action: Action, field_code: &str) -> String {
    exec_line_with(&desktop_quote(&exe.to_string_lossy()), action, field_code)
}

pub(crate) fn exec_line_with(quoted_exe: &str, action: Action, field_code: &str) -> String {
    let mut line = quoted_exe.to_owned();
    for switch in action.switches() {
        line.push(' ');
        line.push_str(switch);
    }
    line.push(' ');
    line.push_str(field_code);
    line
}

pub(crate) fn desktop_quote(arg: &str) -> String {
    desktop_quote_with(arg, true)
}

pub(crate) fn desktop_quote_with(arg: &str, double_percent: bool) -> String {
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' if double_percent => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn desktop_value(text: &str) -> String {
    text.replace('\\', "\\\\").replace(['\n', '\r'], " ")
}

pub(crate) fn sh_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', r"'\''"))
}

pub(crate) fn header(actions: &[Action]) -> String {
    let mut out = format!("{MARKER}\n");
    for action in actions {
        out.push_str(ACTION_TAG);
        out.push_str(action.id());
        out.push('\n');
    }
    out
}

pub fn is_ours(contents: &str) -> bool {
    contents.lines().any(|l| l.trim_end() == MARKER)
}

fn actions_in(contents: &str) -> Vec<Action> {
    if !is_ours(contents) {
        return Vec::new();
    }
    contents
        .lines()
        .filter_map(|l| l.strip_prefix(ACTION_TAG))
        .filter_map(Action::from_id)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Homes {
    pub data: PathBuf,
    pub config: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Manager {
    Dolphin,
    Nemo,
    Nautilus,
    Thunar,
    Caja,
}

const MANAGERS: [Manager; 5] = [
    Manager::Dolphin,
    Manager::Nemo,
    Manager::Nautilus,
    Manager::Thunar,
    Manager::Caja,
];

impl Manager {
    fn marker_dirs(self, homes: &Homes) -> Vec<PathBuf> {
        match self {
            Manager::Dolphin => vec![homes.data.join("kio"), homes.data.join("dolphin")],
            Manager::Nemo => vec![homes.data.join("nemo")],
            Manager::Nautilus => vec![homes.data.join("nautilus")],
            Manager::Thunar => vec![homes.config.join("Thunar")],
            Manager::Caja => vec![homes.config.join("caja")],
        }
    }

    fn in_use(self, homes: &Homes) -> bool {
        self.marker_dirs(homes).iter().any(|d| d.is_dir())
    }

    fn dir(self, homes: &Homes) -> PathBuf {
        match self {
            Manager::Dolphin => homes.data.join("kio/servicemenus"),
            Manager::Nemo => homes.data.join("nemo/actions"),
            Manager::Nautilus => homes.data.join("nautilus/scripts"),
            Manager::Thunar => homes.data.join("Thunar/sendto"),
            Manager::Caja => homes.config.join("caja/scripts"),
        }
    }

    fn file_name(self, action: Action, label: &str) -> String {
        match self {
            Manager::Dolphin => dolphin::file_name(action),
            Manager::Nemo => nemo::file_name(action),
            Manager::Nautilus | Manager::Caja => nautilus::file_name(label),
            Manager::Thunar => thunar::file_name(action),
        }
    }

    fn contents(self, exe: &Path, action: Action, label: &str) -> String {
        match self {
            Manager::Dolphin => dolphin::build(exe, action, label),
            Manager::Nemo => nemo::build(exe, action, label),
            Manager::Nautilus | Manager::Caja => nautilus::build(exe, action),
            Manager::Thunar => thunar::build(exe, action, label),
        }
    }

    fn executable(self) -> bool {
        matches!(self, Manager::Dolphin | Manager::Nautilus | Manager::Caja)
    }
}

fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn owned_files(dir: &Path, action: Action) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let contents = read_small(&path)?;
            actions_in(&contents)
                .contains(&action)
                .then_some((path, contents))
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct Detect {
    pub path_dirs: Vec<PathBuf>,
    pub application_dirs: Vec<PathBuf>,
}

impl Detect {
    pub fn system() -> Self {
        let path_dirs = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        let application_dirs = [
            "/usr/share/applications",
            "/usr/local/share/applications",
            "/var/lib/flatpak/exports/share/applications",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        Self {
            path_dirs,
            application_dirs,
        }
    }

    fn installed(&self, manager: Manager) -> bool {
        let (program, entries): (&str, &[&str]) = match manager {
            Manager::Dolphin => ("dolphin", &["org.kde.dolphin.desktop"]),
            Manager::Nemo => ("nemo", &["nemo.desktop"]),
            Manager::Nautilus => (
                "nautilus",
                &["org.gnome.Nautilus.desktop", "nautilus.desktop"],
            ),
            Manager::Thunar => (
                "thunar",
                &[
                    "thunar.desktop",
                    "Thunar.desktop",
                    "org.xfce.Thunar.desktop",
                ],
            ),
            Manager::Caja => ("caja", &["caja.desktop", "caja-browser.desktop"]),
        };
        self.path_dirs.iter().any(|d| d.join(program).is_file())
            || self
                .application_dirs
                .iter()
                .any(|d| entries.iter().any(|e| d.join(e).is_file()))
    }
}

pub fn is_on(homes: &Homes, exe: &Path, action: Action) -> bool {
    let desktop = desktop_quote(&exe.to_string_lossy());
    let nemo = desktop_quote_with(&exe.to_string_lossy(), false);
    let sh = sh_quote(&exe.to_string_lossy());
    let points_here = |contents: &str| {
        contents.contains(&desktop) || contents.contains(&nemo) || contents.contains(&sh)
    };
    MANAGERS.iter().any(|m| {
        owned_files(&m.dir(homes), action)
            .iter()
            .any(|(_, c)| points_here(c))
    })
}

pub fn set(
    homes: &Homes,
    exe: &Path,
    labels: &Labels,
    action: Action,
    on: bool,
    detect: &Detect,
) -> Result<(), String> {
    let exe_text = exe.to_string_lossy();
    if on && (exe_text.is_empty() || exe_text.contains(['\n', '\r', '\0'])) {
        return Err("The path of the ShareX executable cannot be used in a menu entry.".into());
    }
    let mut errors = Vec::new();
    let label = labels.get(action);
    let mut written = 0;
    for manager in MANAGERS {
        let dir = manager.dir(homes);
        for (path, _) in owned_files(&dir, action) {
            if let Err(e) = std::fs::remove_file(&path) {
                errors.push(format!("{}: {e}", path.display()));
            }
        }
        if !on || !manager.in_use(homes) || !detect.installed(manager) {
            continue;
        }
        if manager == Manager::Nemo && exe_text.contains('%') {
            errors.push(
                sharex_l10n::tr(sharex_l10n::main::IntegrationHelpers_NemoPercentSign).to_owned(),
            );
            continue;
        }
        let path = dir.join(manager.file_name(action, label));
        match write_ours(
            &path,
            &manager.contents(exe, action, label),
            manager.executable(),
        ) {
            Ok(()) => written += 1,
            Err(e) => errors.push(format!("{}: {e}", path.display())),
        }
    }
    if on && written == 0 && errors.is_empty() {
        errors
            .push(sharex_l10n::tr(sharex_l10n::main::IntegrationHelpers_NoFileManagerFound).into());
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

fn write_ours(path: &Path, contents: &str, executable: bool) -> std::io::Result<()> {
    if std::fs::symlink_metadata(path).is_ok() && !read_small(path).as_deref().is_some_and(is_ours)
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "a file with this name exists and was not created by ShareX",
        ));
    }
    let parent = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".sharex-{}.tmp", std::process::id()));
    let result = (|| {
        std::fs::write(&temp, contents)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                &temp,
                std::fs::Permissions::from_mode(if executable { 0o755 } else { 0o644 }),
            )?;
        }
        #[cfg(not(unix))]
        let _ = executable;
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch folder that goes away with the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("sharex-nsh-fm-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn labels() -> Labels {
        Labels {
            upload: "Upload with ShareX".into(),
            edit_image: "Edit with ShareX".into(),
        }
    }

    /// A home where Nemo is in use and installed (a `nemo` program on the search path).
    fn nemo_home(scratch: &Scratch) -> (Homes, Detect) {
        let homes = Homes {
            data: scratch.0.join("data"),
            config: scratch.0.join("config"),
        };
        std::fs::create_dir_all(homes.data.join("nemo")).unwrap();
        let bin = scratch.0.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("nemo"), "").unwrap();
        (
            homes,
            Detect {
                path_dirs: vec![bin],
                application_dirs: Vec::new(),
            },
        )
    }

    #[test]
    fn nemo_cannot_run_a_program_with_a_percent_sign_in_its_path() {
        let scratch = Scratch::new("nemo-percent");
        let (homes, detect) = nemo_home(&scratch);
        let err = set(
            &homes,
            Path::new("/opt/100%/sharex"),
            &labels(),
            Action::Upload,
            true,
            &detect,
        )
        .unwrap_err();
        assert_eq!(
            err,
            sharex_l10n::tr(sharex_l10n::main::IntegrationHelpers_NemoPercentSign)
        );
        assert!(
            !homes.data.join("nemo/actions").exists()
                || std::fs::read_dir(homes.data.join("nemo/actions"))
                    .unwrap()
                    .next()
                    .is_none()
        );
    }

    #[test]
    fn a_path_without_a_percent_sign_is_written_for_nemo() {
        let scratch = Scratch::new("nemo-ok");
        let (homes, detect) = nemo_home(&scratch);
        set(
            &homes,
            Path::new("/opt/sharex/sharex"),
            &labels(),
            Action::Upload,
            true,
            &detect,
        )
        .unwrap();
        assert!(is_on(
            &homes,
            Path::new("/opt/sharex/sharex"),
            Action::Upload
        ));
        set(
            &homes,
            Path::new("/opt/sharex/sharex"),
            &labels(),
            Action::Upload,
            false,
            &detect,
        )
        .unwrap();
        assert!(!is_on(
            &homes,
            Path::new("/opt/sharex/sharex"),
            Action::Upload
        ));
    }

    #[test]
    fn turning_an_entry_on_with_no_file_manager_says_so() {
        let scratch = Scratch::new("none");
        let homes = Homes {
            data: scratch.0.join("data"),
            config: scratch.0.join("config"),
        };
        let err = set(
            &homes,
            Path::new("/opt/sharex/sharex"),
            &labels(),
            Action::EditImage,
            true,
            &Detect::default(),
        )
        .unwrap_err();
        assert_eq!(
            err,
            sharex_l10n::tr(sharex_l10n::main::IntegrationHelpers_NoFileManagerFound)
        );
        // Turning it off needs no file manager.
        set(
            &homes,
            Path::new("/opt/sharex/sharex"),
            &labels(),
            Action::EditImage,
            false,
            &Detect::default(),
        )
        .unwrap();
    }
}
