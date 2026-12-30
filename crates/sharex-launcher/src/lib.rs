//! ShareX's launcher: the small, stable program that starts the right version of ShareX.
//!
//! The launcher is the program the user starts, and it never changes: the versions of ShareX live in two slots
//! next to it, and the launcher picks the one to run, checks it and starts it. When a new version fails twice,
//! the launcher goes back to the one that worked and never offers the new one again.
//!
//! Three things make this safe, and all three are here:
//!
//! - The program of the slot is hashed again right before it is started, so that a file that was changed after
//!   it was unpacked is not run.
//! - The child is started with an absolute path and in the folder of its slot, so that it finds its own
//!   libraries and not another program's.
//! - On Windows the folders a DLL may be loaded from are narrowed before anything else happens, so that the
//!   only programs that may be loaded are the ones of the system and the ones next to the program itself.
//!
//! The launcher has no window, no setting and no library of its own: it is the state machine of the updater
//! and nothing else.

pub mod sys;

use sharex_updater::error::Result;
use sharex_updater::error::UpdaterError;
use sharex_updater::slots::{Slot, SlotState, SlotStore, digest_of_file};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

/// Locked in the slot root for as long as a ShareX that the launcher started is running.
const RUNNING_LOCK: &str = "running.lock";
/// Beside the launcher: the slot root the installer chose.
const SLOT_ROOT_FILE: &str = "slot-root";
/// Held by a restarting ShareX while it waits, so that a command cannot take the running lock ahead of it.
const RESTART_LOCK: &str = "restart.lock";
/// The slot that ShareX is running from, next to the lock (a locked file can't be read on Windows).
const RUNNING_SLOT: &str = "running.slot";
/// The folder the Windows portable zip ships ShareX in, beside the launcher.
const SHIPPED_APP: &str = "app";
/// The marker file of a portable ShareX.
const PORTABLE_MARKER: &str = "Portable";

/// The name of the environment variable that holds the path of the launcher.
///
/// The launcher sets it for the program it starts, so that everything in ShareX that has to point at a stable
/// path points at the launcher and not at the copy in the slot.
pub const LAUNCHER_PATH_ENV: &str = sharex_updater::sys::LAUNCHER_PATH_ENV;

/// The name of the environment variable that holds the root of the slots.
pub const SLOT_ROOT_ENV: &str = sharex_updater::sys::SLOT_ROOT_ENV;

/// The name of the environment variable that holds the slot that is running.
pub const ACTIVE_SLOT_ENV: &str = sharex_updater::sys::ACTIVE_SLOT_ENV;

/// What the launcher started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The slot that was started.
    pub slot: Slot,
    /// The version in it.
    pub version: String,
    /// The program of the slot.
    pub exe_path: PathBuf,
    /// Whether the program ended well, so that the slot may become the active one.
    pub healthy: bool,
    /// The code the program ended with.
    pub code: i32,
}

/// The root of the slots.
///
/// In a debug build the environment wins, so that the tests may point it at a folder of their own. A release build
/// does not read it: the slots of a release are where the launcher puts them, and a variable that something else
/// set must not send the launcher to a folder of programs it never wrote. On Linux an install under ~.local~ keeps
/// the slots in the data folder of the user, so that the launcher may be replaced without the slots. Everywhere
/// else the slots are next to the launcher.
pub fn slot_root(launcher: &Path) -> PathBuf {
    if cfg!(debug_assertions)
        && let Some(root) = std::env::var_os(SLOT_ROOT_ENV).filter(|value| !value.is_empty())
    {
        return PathBuf::from(root);
    }
    // Written by the installer of the Linux tarball: where it put the slots. It sees links in the home folder and an
    // `XDG_DATA_HOME` of the terminal that the launcher, started by the desktop, may not.
    let written = launcher
        .parent()
        .and_then(|folder| std::fs::read_to_string(folder.join(SLOT_ROOT_FILE)).ok())
        .map(|text| PathBuf::from(text.trim_end_matches('\n')))
        .filter(|root| root.is_absolute());
    if let Some(root) = written.or_else(|| sys::default_slot_root(launcher)) {
        return root;
    }
    launcher
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Starts ShareX from the slots.
///
/// The slot that is tried is the one that waits, unless it has failed twice: then it goes on the skiplist and
/// the slot that is known to work runs instead. The program of the slot is hashed again right before it is
/// started, and the program is started in the folder of its slot, with the launcher as its anchor.
pub fn launch(root: &Path, launcher: &Path, arguments: &[String]) -> Result<Launch> {
    // The root of the slots is made when it is not there: a first start has nothing to run yet, and the root
    // has to be there before the state file can be written.
    sharex_updater::sys::create_dir_all_with_mode(root, sharex_updater::sys::PRIVATE_DIR)?;

    let store = SlotStore::new(root.to_path_buf());
    let portable = is_portable_folder(root, launcher);

    // Only the first launcher tries a waiting version and tidies the slots. While it runs, every other start
    // (`sharex -RectangleRegion` from a hotkey) is a command for the running ShareX: it runs the same program and
    // leaves the state alone, or a command that ends well at once would promote a version nobody has tried, and
    // the tidying would delete the slot ShareX is running from.
    let opened = store
        .check_root()
        .and_then(|()| running_lock(root, arguments))
        .and_then(|lock| Ok((lock, store.load()?)));
    let (lock, mut state) = match opened {
        Ok(opened) => opened,
        // A portable ShareX runs wherever it was unzipped, also where slots may not be kept (a USB stick, a folder
        // every user may write, Program Files). It starts there as it did before the launcher, without updates.
        Err(error) if portable => {
            return launch_without_slots(&store, launcher, root, arguments, &error);
        }
        Err(error) => return Err(error),
    };
    if lock.is_none() {
        // A portable zip has a digest from the moment its program is in a slot; without one there is nothing to
        // check a slot against.
        if portable && state.active_sha256.is_none() && state.pending.is_none() {
            let reason = UpdaterError::State("the update slots are not set up yet".to_string());
            return launch_without_slots(&store, launcher, root, arguments, &reason);
        }
        return launch_beside(&store, &state, launcher, root, arguments);
    }

    // A zip that was just unzipped, on its own or over an older one, brings ShareX in `app`: it moves into a slot.
    if portable && let Err(error) = adopt_shipped_app(&store, &mut state) {
        return launch_without_slots(&store, launcher, root, arguments, &error);
    }

    // The payload that waits is tried. When it has failed twice, it goes on the skiplist and the old slot runs.
    let plan = store.begin_boot(&mut state)?;
    let (slot, version, expected, exe_rel_path) = match plan {
        Some(plan) => (
            plan.slot,
            plan.version,
            Some(plan.exe_sha256),
            plan.exe_rel_path,
        ),
        None => (
            state.active,
            state.active_version.clone(),
            state.active_sha256,
            state.active_exe_rel_path.clone(),
        ),
    };

    // The digest of the program is checked right before it is started: between the moment the payload was
    // unpacked and this moment, the file on the disk may have been changed.
    let expected = match expected {
        Some(digest) => digest,
        // A portable zip records the digest when its program moves into a slot, so a slot without one was not put
        // there by this launcher.
        None if portable => return Err(nothing_to_check(root)),
        None => {
            // A root that the updater never wrote has no digest for its slot. The digest of the program that is
            // there is remembered, and every start after this one is checked against it.
            let resolved = store.resolve_executable(slot, exe_rel_path.as_deref())?;
            let digest = digest_of_file(&resolved)?;
            store.remember_active_digest(&mut state, digest)?;
            digest
        }
    };
    let executable = store.verify_executable_at(slot, exe_rel_path.as_deref(), &expected)?;
    // A digest only says that the program did not change since it was recorded, and the first start of a root
    // records whatever is there. On Windows a launcher that carries a signature therefore also asks that the
    // program be signed by the same publisher as itself.
    let pinned = sys::check_signed_like_launcher(launcher, &executable)?;

    // The slot that is left over from the last promotion is taken away only now that the one that runs has been
    // checked: the program that may still have been running from it is gone by now. A failure here is not a reason
    // to fail the start: on Windows a program that is still running cannot be deleted.
    if state.pending.is_none() {
        let _ = store.collect_slot(state.active.other());
    }

    std::fs::write(root.join(RUNNING_SLOT), slot.directory())
        .map_err(|error| UpdaterError::Io(format!("noting the running slot: {error}")))?;

    // The program is started in the folder of its executable (the slot root or nested app folder), with the
    // launcher as its anchor.
    let environment = child_environment(launcher, root, Some(slot));
    let slot_dir = store.slot_dir(slot);
    let working_dir = working_folder(&executable, &slot_dir);
    let code = sys::run(&executable, arguments, &working_dir, &environment, pinned)?;

    // A program that ended well proved that its slot is good: reload the state first so a newer update staged
    // while this process ran is never overwritten with stale boot-time state.
    let healthy = code == 0;
    if healthy {
        let mut current = store.load()?;
        if current
            .pending
            .as_ref()
            .is_some_and(|pending| pending.slot == slot && pending.version == version)
        {
            let _ = store.mark_healthy(&mut current);
        }
    }

    Ok(Launch {
        slot,
        version,
        exe_path: executable,
        healthy,
        code,
    })
}

/// Whether the launcher sits in a portable zip: ShareX for Windows is shipped that way, and there the marker of
/// the portable mode is beside the launcher.
fn is_portable_folder(root: &Path, launcher: &Path) -> bool {
    launcher.parent() == Some(root) && (cfg!(windows) || root.join(PORTABLE_MARKER).is_file())
}

/// Moves the `app` folder of a freshly unzipped portable ShareX into the slot that is not active, and makes that
/// slot the active one. A version that waited to be tried is dropped: the user put this one there by hand. What
/// the state knows about releases (the last manifest, the versions that failed) is kept.
///
/// The state is written before anything moves, so that whatever cuts the start short, the next one finds either
/// `app` still beside the launcher, and moves it, or the program where the state says.
fn adopt_shipped_app(store: &SlotStore, state: &mut SlotState) -> Result<()> {
    let name = sharex_updater::sys::slot_executable_name();
    let relative = Path::new(SHIPPED_APP).join(name);
    let program = store.root().join(&relative);
    if !sharex_updater::sys::symlink_metadata_or_none(&program)?
        .is_some_and(|metadata| metadata.is_file())
    {
        return Ok(());
    }
    sharex_updater::sys::assert_no_symlink_under(store.root(), &relative)?;
    let digest = digest_of_file(&program)?;

    // Both folders have to be ShareX's to use: one takes this program and the other the next update.
    for slot in [Slot::A, Slot::B] {
        if !store.slot_is_free(slot)? {
            return Err(UpdaterError::State(format!(
                "{} holds files that are not ShareX's",
                store.slot_dir(slot).display()
            )));
        }
    }

    let slot = state.active.other();
    store.collect_slot(slot)?;
    let folder = store.slot_dir(slot);
    sharex_updater::sys::create_dir_all_with_mode(&folder, sharex_updater::sys::PRIVATE_DIR)?;

    state.active = slot;
    state.active_version = SlotState::default().active_version;
    state.active_sha256 = Some(digest);
    state.active_exe_rel_path = Some(format!("{SHIPPED_APP}/{name}"));
    state.pending = None;
    store.save(state)?;

    sharex_updater::sys::rename(&store.root().join(SHIPPED_APP), &folder.join(SHIPPED_APP))
}

/// Starts a portable ShareX that cannot use its slots, and changes nothing. The signature is still checked.
fn launch_without_slots(
    store: &SlotStore,
    launcher: &Path,
    root: &Path,
    arguments: &[String],
    reason: &UpdaterError,
) -> Result<Launch> {
    eprintln!("sharex-launcher: starting without update slots: {reason}");
    let (slot, executable) = program_without_slots(store)?;
    let pinned = sys::check_signed_like_launcher(launcher, &executable)?;
    let working_dir = working_folder(&executable, root);
    // No slot is named: the program reports no health and stages no update, it only tells about a new version.
    let environment = child_environment(launcher, root, None);
    let code = sys::run(&executable, arguments, &working_dir, &environment, pinned)?;
    Ok(Launch {
        slot,
        version: SlotState::default().active_version,
        exe_path: executable,
        healthy: code == 0,
        code,
    })
}

/// The program a portable ShareX runs without its slots: the one that was just unzipped into `app`, else the one a
/// state that can be trusted records, when it still is that program. A slot is never picked on a guess: in a folder
/// others may write, anybody can put a program there.
fn program_without_slots(store: &SlotStore) -> Result<(Slot, PathBuf)> {
    let root = store.root();
    let relative = Path::new(SHIPPED_APP).join(sharex_updater::sys::slot_executable_name());
    let shipped = root.join(&relative);
    if let Some(metadata) = sharex_updater::sys::symlink_metadata_or_none(&shipped)? {
        // A link or a junction on the way would run a program from somewhere else.
        sharex_updater::sys::assert_no_symlink_under(root, &relative)?;
        if !metadata.is_file() {
            return Err(UpdaterError::State(format!(
                "{} is not a file",
                shipped.display()
            )));
        }
        return Ok((Slot::A, shipped));
    }
    // Reading the state checks the folder first, so a state anybody may have written is refused.
    let state = store.load()?;
    let digest = state.active_sha256.ok_or_else(|| nothing_to_check(root))?;
    let program =
        store.verify_executable_at(state.active, state.active_exe_rel_path.as_deref(), &digest)?;
    Ok((state.active, program))
}

/// A portable folder with a slot nothing is recorded about.
fn nothing_to_check(root: &Path) -> UpdaterError {
    UpdaterError::State(format!(
        "there is no ShareX under {} that can be checked; unzip the ShareX zip over this folder again",
        root.display()
    ))
}

/// The folder ShareX is started in: the one of its program. On Windows it is the caller's, as it is without the
/// launcher, so that a file named relative to it (`sharex photo.png` in a terminal) is found.
fn working_folder(executable: &Path, fallback: &Path) -> PathBuf {
    if cfg!(windows)
        && let Ok(folder) = std::env::current_dir()
    {
        return folder;
    }
    executable.parent().unwrap_or(fallback).to_path_buf()
}

/// The lock of the running ShareX, or `None` when another launcher holds it.
///
/// A restarting ShareX (`-restart-after <pid>`) is started while the old one is still there, so it waits for the lock
/// and is then the first launcher, which is what starts a staged version.
fn running_lock(root: &Path, arguments: &[String]) -> Result<Option<File>> {
    let failed =
        |error: std::io::Error| UpdaterError::Io(format!("locking {}: {error}", root.display()));
    let open = |name: &str| {
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join(name))
            .map_err(failed)
    };
    let file = open(RUNNING_LOCK)?;
    let restart = open(RESTART_LOCK)?;
    let restarting = arguments.iter().any(|argument| {
        argument
            .trim_start_matches(['-', '/'])
            .eq_ignore_ascii_case("restart-after")
    });
    if restarting {
        restart.lock().map_err(failed)?;
        file.lock().map_err(failed)?;
        return Ok(Some(file));
    }
    match restart.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(error)) => return Err(failed(error)),
    }
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(failed(error)),
    }
}

/// Starts the program of the running slot next to the running ShareX, changing nothing in the slots.
fn launch_beside(
    store: &SlotStore,
    state: &SlotState,
    launcher: &Path,
    root: &Path,
    arguments: &[String],
) -> Result<Launch> {
    let running = std::fs::read_to_string(root.join(RUNNING_SLOT)).unwrap_or_default();
    let slot = [Slot::A, Slot::B]
        .into_iter()
        .find(|slot| slot.directory() == running.trim())
        .unwrap_or(state.active);
    let (version, expected, exe_rel_path) = match &state.pending {
        Some(pending) if pending.slot == slot => (
            pending.version.clone(),
            Some(pending.exe_sha256),
            pending.exe_rel_path.clone(),
        ),
        _ => (
            state.active_version.clone(),
            state.active_sha256,
            state.active_exe_rel_path.clone(),
        ),
    };
    // A first start has no digest yet; the first launcher records it.
    let executable = match expected {
        Some(digest) => store.verify_executable_at(slot, exe_rel_path.as_deref(), &digest)?,
        None => store.resolve_executable(slot, exe_rel_path.as_deref())?,
    };
    let pinned = sys::check_signed_like_launcher(launcher, &executable)?;
    let working_dir = working_folder(&executable, root);
    let environment = child_environment(launcher, root, Some(slot));
    let code = sys::run(&executable, arguments, &working_dir, &environment, pinned)?;
    Ok(Launch {
        slot,
        version,
        exe_path: executable,
        healthy: code == 0,
        code,
    })
}

/// The environment of the program of the slot.
///
/// The launcher tells the program where it came from, so that everything in ShareX that has to point at a
/// stable path points at the launcher and not at the copy in the slot. The PATH of the program does not hold
/// the folder of the slots: a program in the PATH of the updater folder is a program nobody checked.
///
/// Without a slot (a portable ShareX started outside its slots) the root and the slot are set empty and the program
/// is told to stage no update; every value is set either way, so none is inherited from the start before.
fn child_environment(launcher: &Path, root: &Path, slot: Option<Slot>) -> Vec<(String, String)> {
    let (slot_root, active_slot, no_updates) = match slot {
        Some(slot) => (
            root.to_string_lossy().into_owned(),
            slot.directory().to_string(),
            String::new(),
        ),
        None => (String::new(), String::new(), "1".to_string()),
    };
    let mut environment = vec![
        (
            LAUNCHER_PATH_ENV.to_string(),
            launcher.to_string_lossy().into_owned(),
        ),
        (SLOT_ROOT_ENV.to_string(), slot_root),
        (ACTIVE_SLOT_ENV.to_string(), active_slot),
        (sharex_updater::sys::NO_UPDATES_ENV.to_string(), no_updates),
    ];
    if let Some(path) = std::env::var_os("PATH")
        && let Some(path) = path_without_the_slots(root, &path)
    {
        environment.push(("PATH".to_string(), path));
    }
    environment
}

/// The PATH of the program, without the folders of the slots.
fn path_without_the_slots(root: &Path, path: &std::ffi::OsStr) -> Option<String> {
    let entries: Vec<PathBuf> = std::env::split_paths(path).collect();
    let kept: Vec<PathBuf> = entries
        .iter()
        .filter(|entry| !entry.starts_with(root))
        .cloned()
        .collect();
    if kept.len() == entries.len() {
        return None;
    }
    Some(
        std::env::join_paths(kept)
            .ok()?
            .to_string_lossy()
            .into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for a test, without links in its path.
    fn folder(name: &str) -> PathBuf {
        let base =
            std::fs::canonicalize(std::env::temp_dir()).unwrap_or_else(|_| std::env::temp_dir());
        let path = base.join(format!("sharex-launcher-lib-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        sharex_updater::sys::create_dir_all_with_mode(&path, sharex_updater::sys::PRIVATE_DIR)
            .expect("the folder is made");
        path
    }

    fn unzip_app(root: &Path, bytes: &[u8]) {
        let app = root.join(SHIPPED_APP);
        std::fs::create_dir_all(&app).expect("the app folder is made");
        std::fs::write(app.join(sharex_updater::sys::slot_executable_name()), bytes)
            .expect("the program is written");
    }

    #[test]
    fn a_shipped_app_moves_into_a_slot_and_a_newer_one_takes_its_place() {
        let root = folder("adopt");
        let store = SlotStore::new(root.clone());
        let exe = sharex_updater::sys::slot_executable_name();
        let mut state = SlotState::default();

        // Nothing shipped: nothing changes.
        adopt_shipped_app(&store, &mut state).expect("nothing to move");
        assert_eq!(state, SlotState::default());

        unzip_app(&root, b"first");
        adopt_shipped_app(&store, &mut state).expect("the app is moved");
        assert_eq!(state.active, Slot::B);
        assert_eq!(state.active_exe_rel_path, Some(format!("app/{exe}")));
        assert!(!root.join(SHIPPED_APP).exists());
        assert_eq!(
            std::fs::read(store.slot_dir(Slot::B).join("app").join(exe)).expect("moved"),
            b"first"
        );

        // Unzipping a newer zip over the folder brings `app` again, and it wins over a version that waits.
        state.active_sha256 = Some(
            sharex_updater::slots::digest_of_file(&store.slot_dir(Slot::B).join("app").join(exe))
                .expect("hashed"),
        );
        state.last_seq = 7;
        state.failed_versions = vec!["9.9.9".to_string()];
        unzip_app(&root, b"second");
        adopt_shipped_app(&store, &mut state).expect("the newer app is moved");
        assert_eq!(state.active, Slot::A);
        assert_eq!(
            state.active_sha256,
            Some(sharex_updater::manifest::Digest::of(b"second"))
        );
        assert_eq!((state.last_seq, state.failed_versions.len()), (7, 1));
        assert_eq!(store.load().expect("the state is saved"), state);
        assert_eq!(
            std::fs::read(store.slot_dir(Slot::A).join("app").join(exe)).expect("moved"),
            b"second"
        );
    }

    /// A first start cut short between writing the state and moving `app`.
    #[cfg(unix)]
    #[test]
    fn the_state_is_written_before_app_moves() {
        use std::os::unix::fs::PermissionsExt;
        let root = folder("cut-short");
        let store = SlotStore::new(root.clone());
        let exe = sharex_updater::sys::slot_executable_name();
        unzip_app(&root, b"first");
        let app = root.join(SHIPPED_APP);
        // A folder that may not be written cannot be moved to another parent, so the move fails.
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o500)).expect("locked");
        adopt_shipped_app(&store, &mut SlotState::default()).expect_err("the move fails");

        let mut state = store.load().expect("the state was saved first");
        assert_eq!(state.active, Slot::B);
        assert_eq!(
            state.active_sha256,
            Some(sharex_updater::manifest::Digest::of(b"first"))
        );
        assert_eq!(
            program_without_slots(&store).expect("app still runs").1,
            app.join(exe)
        );

        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o700)).expect("unlocked");
        adopt_shipped_app(&store, &mut state).expect("the next start moves it");
        let (_, program) = program_without_slots(&store).expect("the recorded program");
        assert_eq!(program, store.slot_dir(state.active).join("app").join(exe));
    }

    #[test]
    fn a_slot_is_run_without_slots_only_when_the_state_records_it() {
        let root = folder("recorded");
        let store = SlotStore::new(root.clone());
        let exe = sharex_updater::sys::slot_executable_name();
        let planted = store.slot_dir(Slot::A).join("app");
        std::fs::create_dir_all(&planted).expect("the slot is made");
        std::fs::write(planted.join(exe), b"planted").expect("the program is written");
        program_without_slots(&store).expect_err("no state names this slot");

        unzip_app(&root, b"first");
        let mut state = SlotState::default();
        adopt_shipped_app(&store, &mut state).expect("the app is moved");
        let (slot, program) = program_without_slots(&store).expect("the recorded program");
        assert_eq!(slot, Slot::B);
        std::fs::write(&program, b"changed").expect("the program is changed");
        program_without_slots(&store).expect_err("it is not the recorded program");
    }

    #[test]
    fn slot_folders_of_somebody_else_stop_the_move() {
        let root = folder("foreign");
        let store = SlotStore::new(root.clone());
        let theirs = store.slot_dir(Slot::B).join("notes.txt");
        std::fs::create_dir_all(store.slot_dir(Slot::B)).expect("the folder is made");
        std::fs::write(&theirs, b"mine").expect("the file is written");
        unzip_app(&root, b"first");
        adopt_shipped_app(&store, &mut SlotState::default()).expect_err("the folder is not ours");
        assert_eq!(std::fs::read(&theirs).expect("still there"), b"mine");
        assert!(root.join(SHIPPED_APP).exists());
        assert!(!root.join(sharex_updater::slots::STATE_FILE).exists());
    }

    /// A junction needs no rights to make, so this is the link a shared Windows folder would hold.
    #[test]
    fn a_linked_app_folder_is_not_run() {
        let root = folder("linked");
        let elsewhere = folder("linked-target");
        unzip_app(&elsewhere, b"elsewhere");
        let target = elsewhere.join(SHIPPED_APP);
        let link = root.join(SHIPPED_APP);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).expect("the link is made");
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([&link, &target])
                .status()
                .expect("mklink runs")
                .success()
        );
        let store = SlotStore::new(root.clone());
        program_without_slots(&store).expect_err("the link is not followed");
        adopt_shipped_app(&store, &mut SlotState::default()).expect_err("nor moved");
    }

    #[test]
    fn only_a_folder_with_the_portable_marker_is_a_portable_zip() {
        let root = folder("marker");
        let launcher = root.join("sharex-launcher");
        assert_eq!(is_portable_folder(&root, &launcher), cfg!(windows));
        std::fs::write(root.join(PORTABLE_MARKER), b"").expect("the marker is written");
        assert!(is_portable_folder(&root, &launcher));
        // Slots that are kept elsewhere are not those of a portable zip.
        assert!(!is_portable_folder(&root.join("slots"), &launcher));
    }

    /// The environment of the process is changed by one test only, and the tests of the crate run in threads.
    /// The lock keeps the other tests from reading the environment at the same time.
    static ENVIRONMENT: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn the_environment_names_the_root_of_the_slots() {
        let _guard = ENVIRONMENT
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let launcher = Path::new("/opt/sharex/sharex-launcher");

        unsafe {
            std::env::set_var(SLOT_ROOT_ENV, "/tmp/sharex-slots");
        }
        // Only a debug build reads the environment; a release build keeps the slots where it puts them.
        if cfg!(debug_assertions) {
            assert_eq!(slot_root(launcher), PathBuf::from("/tmp/sharex-slots"));
        } else {
            assert_eq!(slot_root(launcher), PathBuf::from("/opt/sharex"));
        }

        unsafe {
            std::env::remove_var(SLOT_ROOT_ENV);
        }
        // Without the environment the slots are next to the launcher.
        assert_eq!(slot_root(launcher), PathBuf::from("/opt/sharex"));
    }

    #[test]
    fn the_folders_of_the_slots_are_not_in_the_path_of_the_child() {
        let root = Path::new("/home/user/.local/share/sharex/updater");
        let path = std::env::join_paths([
            "/usr/bin",
            "/home/user/.local/share/sharex/updater/slot_a",
            "/bin",
        ])
        .expect("the PATH is made");

        let kept = path_without_the_slots(root, path.as_os_str()).expect("the PATH is changed");
        assert!(!kept.contains("slot_a"), "{kept}");
        assert!(kept.contains("/usr/bin"), "{kept}");
        assert!(kept.contains("/bin"), "{kept}");

        // A PATH without the folders of the slots is left as it is.
        let path = std::env::join_paths(["/usr/bin", "/bin"]).expect("the PATH is made");
        assert_eq!(path_without_the_slots(root, path.as_os_str()), None);
    }
}
