//! The launcher from the outside: it starts the program of a slot, it tries a new version, it goes back to the
//! old one when the new one fails twice, and it refuses a program that was changed after it was unpacked.
//!
//! The tests drive the program of the launcher, not the library, so that the whole path is covered: the state
//! of the slots, the digest of the program and the start of the child.
//!
//! The tests point the launcher at a root of their own with the environment, which only a debug build reads.

#![cfg(all(unix, debug_assertions))]

use sharex_launcher::sys::default_slot_root;
use sharex_updater::manifest::{
    Artifact, ArtifactKind, Channel, Digest, ManifestFile, ReleaseManifest,
};
use sharex_updater::slots::{Slot, SlotStore};
use sharex_updater::swap::stage_into_inactive_slot;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The program of the launcher, as the tests run it.
const LAUNCHER: &str = env!("CARGO_BIN_EXE_sharex-launcher");

/// The script of the program of a slot.
///
/// It writes down what it was told, so that the test can see the environment and the folder of the child.
const SCRIPT: &str = r#"#!/bin/sh
{
  echo "launcher=$SHAREX_LAUNCHER_PATH"
  echo "root=$SHAREX_SLOT_ROOT"
  echo "slot=$SHAREX_ACTIVE_SLOT"
  echo "no_updates=$SHAREX_LAUNCHER_NO_UPDATES"
  echo "cwd=$(pwd)"
  echo "arg=$1"
} > "$SHAREX_TEST_OUTPUT"
"#;

/// A root of the tests, made fresh.
///
/// The temporary folder is canonicalised first, so that the link macOS puts in the way of it is resolved before
/// the launcher looks at every part of the path.
fn root(name: &str) -> PathBuf {
    let base = std::fs::canonicalize(std::env::temp_dir()).unwrap_or_else(|_| std::env::temp_dir());
    let path = base.join(format!("sharex-launcher-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("the root is made");
    path
}

/// A program that writes what it knows and ends with the given code.
fn program(body: &str) -> Vec<u8> {
    let mut script = String::from(SCRIPT);
    script.push_str(body);
    script.push('\n');
    script.into_bytes()
}

/// A slot with a program in it.
fn slot_with_program(store: &SlotStore, slot: Slot, bytes: &[u8]) {
    let folder = store.slot_dir(slot);
    std::fs::create_dir_all(&folder).expect("the slot is made");
    let path = store.executable_of(slot);
    std::fs::write(&path, bytes).expect("the program is written");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .expect("the program may be run");
}

/// A gzipped tarball with the program of a slot in it.
fn tarball(program: &[u8]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_size(program.len() as u64);
    header.set_mode(0o755);
    header.set_cksum();
    builder
        .append_data(
            &mut header,
            sharex_updater::sys::slot_executable_name(),
            program,
        )
        .expect("the program is added to the tarball");
    let archive = builder.into_inner().expect("the tarball is made");
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder
        .write_all(&archive)
        .expect("the tarball is compressed");
    encoder.finish().expect("the compression is finished")
}

/// A manifest and the artifact of a slot payload.
fn manifest_for(program: &[u8], archive: &[u8]) -> (ReleaseManifest, Artifact) {
    let artifact = Artifact {
        id: "slot".to_string(),
        kind: ArtifactKind::Slot,
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        file: "payload.tar.gz".to_string(),
        size: archive.len() as u64,
        sha256: Digest::of(archive),
        files: vec![ManifestFile {
            path: sharex_updater::sys::slot_executable_name().to_string(),
            sha256: Digest::of(program),
            size: program.len() as u64,
        }],
    };
    let manifest = ReleaseManifest {
        schema: sharex_updater::manifest::SCHEMA,
        product: sharex_updater::manifest::PRODUCT.to_string(),
        repo: sharex_updater::manifest::REPO.to_string(),
        seq: 17,
        version: "0.3.0".to_string(),
        channel: Channel::Stable,
        issued_at: "2026-12-11T00:00:00Z".to_string(),
        expires_at: None,
        min_updater_version: None,
        artifacts: vec![artifact.clone()],
    };
    (manifest, artifact)
}

/// Runs a launcher a test has just copied. Another test that starts a program at that moment holds the copy open
/// for writing until its own program is running, and Linux does not run a file that is open for writing.
fn output_of_copy(command: &mut Command) -> Output {
    for _ in 0..200 {
        match command.output() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            result => return result.expect("the launcher runs"),
        }
    }
    command.output().expect("the launcher runs")
}

/// Runs the launcher and gives what it said and what it ended with.
fn run_launcher(root: &Path, arguments: &[&str], output: &Path) -> Output {
    let mut command = Command::new(LAUNCHER);
    command.env("SHAREX_SLOT_ROOT", root);
    command.env("SHAREX_TEST_OUTPUT", output);
    command.args(arguments);
    command.output().expect("the launcher runs")
}

#[test]
fn the_launcher_starts_the_program_of_the_active_slot() {
    let root = root("start");
    let store = SlotStore::new(root.clone());
    slot_with_program(&store, Slot::A, &program("exit 0"));

    let output = root.join("out.txt");
    let result = run_launcher(&root, &["hello"], &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let text = std::fs::read_to_string(&output).expect("the program wrote what it knows");
    assert!(
        text.contains(&format!("slot={}", Slot::A.directory())),
        "{text}"
    );
    assert!(text.contains("arg=hello"), "{text}");
    assert!(text.contains(&format!("root={}", root.display())), "{text}");
    assert!(text.contains("launcher="), "{text}");
    // The program runs in the folder of its slot.
    assert!(
        text.contains(&format!("cwd={}", store.slot_dir(Slot::A).display())),
        "{text}"
    );

    // The digest of the program is remembered, so that every start after this one is checked against it.
    let state = store.load().expect("the state is read");
    assert_eq!(state.active, Slot::A);
    assert!(
        state.active_sha256.is_some(),
        "the digest of the program is remembered"
    );
}

#[test]
fn a_new_version_is_tried_and_promoted() {
    let root = root("promote");
    let store = SlotStore::new(root.clone());
    slot_with_program(&store, Slot::A, &program("exit 0"));

    let new = program("exit 0");
    let archive = tarball(&new);
    let (manifest, artifact) = manifest_for(&new, &archive);
    let staged = stage_into_inactive_slot(&store, &manifest, &artifact, &archive)
        .expect("the payload is staged");
    assert_eq!(staged.slot, Slot::B);

    let output = root.join("out.txt");
    let result = run_launcher(&root, &[], &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    // The new slot ran.
    let text = std::fs::read_to_string(&output).expect("the program wrote what it knows");
    assert!(
        text.contains(&format!("slot={}", Slot::B.directory())),
        "{text}"
    );

    // It ended well, so it is the active one now, and the old slot is left for the next start.
    let state = store.load().expect("the state is read");
    assert_eq!(state.active, Slot::B);
    assert_eq!(state.active_version, "0.3.0");
    assert!(
        state.pending.is_none(),
        "the payload does not wait any more"
    );
    assert_eq!(state.active_sha256, Some(Digest::of(&new)));
}

#[test]
fn a_version_that_fails_twice_goes_back_to_the_old_one() {
    let root = root("rollback");
    let store = SlotStore::new(root.clone());
    slot_with_program(&store, Slot::A, &program("exit 0"));

    let broken = program("exit 1");
    let archive = tarball(&broken);
    let (manifest, artifact) = manifest_for(&broken, &archive);
    stage_into_inactive_slot(&store, &manifest, &artifact, &archive)
        .expect("the payload is staged");

    let output = root.join("out.txt");

    // The first start: the new version is tried and fails.
    let first = run_launcher(&root, &[], &output);
    assert_eq!(first.status.code(), Some(1));
    let text = std::fs::read_to_string(&output).expect("the program wrote what it knows");
    assert!(
        text.contains(&format!("slot={}", Slot::B.directory())),
        "{text}"
    );

    // The second start: it is tried again and fails again.
    let second = run_launcher(&root, &[], &output);
    assert_eq!(second.status.code(), Some(1));

    // The third start: the version is on the skiplist and the old slot runs.
    let third = run_launcher(&root, &[], &output);
    assert!(
        third.status.success(),
        "{}",
        String::from_utf8_lossy(&third.stderr)
    );
    let text = std::fs::read_to_string(&output).expect("the program wrote what it knows");
    assert!(
        text.contains(&format!("slot={}", Slot::A.directory())),
        "{text}"
    );

    let state = store.load().expect("the state is read");
    assert_eq!(
        state.active,
        Slot::A,
        "the slot that worked is the active one"
    );
    assert!(
        state.is_failed_version("0.3.0"),
        "the version is on the skiplist"
    );
    assert!(state.pending.is_none());
}

#[test]
fn a_program_that_was_changed_is_not_run() {
    let root = root("tampered");
    let store = SlotStore::new(root.clone());

    let new = program("exit 0");
    let archive = tarball(&new);
    let (manifest, artifact) = manifest_for(&new, &archive);
    stage_into_inactive_slot(&store, &manifest, &artifact, &archive)
        .expect("the payload is staged");

    // Somebody changes the program of the slot after it was unpacked.
    std::fs::write(store.executable_of(Slot::B), b"#!/bin/sh\nexit 0\n")
        .expect("the program is changed");

    let output = root.join("out.txt");
    let result = run_launcher(&root, &[], &output);
    assert!(!result.status.success(), "the launcher refused the program");
    assert!(!output.exists(), "the program did not run");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("hashes to"), "{stderr}");
}

#[test]
fn a_clean_exit_does_not_overwrite_a_newer_update_staged_while_running() {
    let root = root("staged-during-run");
    let store = SlotStore::new(root.clone());
    // Slot A writes a freshly staged pending Slot B into slots.json while running, then exits 0.
    let future_digest = Digest::of(b"future");
    let state_json = format!(
        r#"{{"active":"A","active_version":"0.2.0","last_seq":10,"pending":{{"slot":"B","version":"0.4.0","seq":20,"attempts":0,"max_attempts":2,"exe_sha256":"{future_digest}"}},"failed_versions":[]}}"#
    );
    let state_path = root.join(sharex_updater::slots::STATE_FILE);
    let body = format!(
        "cat <<'EOF' > '{}'\n{state_json}\nEOF\nexit 0",
        state_path.display()
    );
    slot_with_program(&store, Slot::A, &program(&body));

    let output = root.join("out.txt");
    let result = run_launcher(&root, &[], &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    // The newly staged pending Slot B must still be pending and not overwritten or prematurely promoted.
    let state = store.load().expect("the state is read");
    assert_eq!(state.active, Slot::A);
    let pending = state.pending.expect("newly staged update is preserved");
    assert_eq!(pending.slot, Slot::B);
    assert_eq!(pending.version, "0.4.0");
    assert_eq!(pending.attempts, 0);
}

/// A command (a hotkey's `sharex -RectangleRegion`) given while ShareX runs must not try the waiting version, and
/// the restart that follows must.
#[test]
fn a_command_beside_a_running_sharex_leaves_the_slots_alone() {
    let root = root("beside");
    let store = SlotStore::new(root.clone());
    let started = root.join("started");
    let release = root.join("release");
    // With no argument the program stays until it is released; with one it is a command and ends at once.
    let body = format!(
        "if [ $# -eq 0 ]; then touch '{}'; while [ ! -e '{}' ]; do sleep 0.05; done; fi\nexit 0",
        started.display(),
        release.display()
    );
    slot_with_program(&store, Slot::A, &program(&body));
    let mut running = Command::new(LAUNCHER)
        .env("SHAREX_SLOT_ROOT", &root)
        .env("SHAREX_TEST_OUTPUT", root.join("running.txt"))
        .spawn()
        .expect("the launcher runs");
    for _ in 0..200 {
        if started.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(started.exists(), "the program of slot A runs");

    let new = program("exit 0");
    let archive = tarball(&new);
    let (manifest, artifact) = manifest_for(&new, &archive);
    stage_into_inactive_slot(&store, &manifest, &artifact, &archive)
        .expect("the payload is staged");

    let output = root.join("command.txt");
    let result = run_launcher(&root, &["-RectangleRegion"], &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = std::fs::read_to_string(&output).expect("the command ran");
    assert!(
        text.contains(&format!("slot={}", Slot::A.directory())),
        "{text}"
    );
    let state = store.load().expect("the state is read");
    assert_eq!(state.active, Slot::A);
    assert_eq!(state.pending.expect("the version still waits").attempts, 0);

    // The restart is started while the old ShareX is still there, waits for it and then tries the new version.
    let output = root.join("restart.txt");
    let mut restart = Command::new(LAUNCHER)
        .env("SHAREX_SLOT_ROOT", &root)
        .env("SHAREX_TEST_OUTPUT", &output)
        .args(["-restart-after", "1"])
        .spawn()
        .expect("the launcher runs");
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!output.exists(), "the restart waits for the running ShareX");
    std::fs::write(&release, "").expect("the running program is released");
    assert!(running.wait().expect("the first launcher ends").success());
    assert!(restart.wait().expect("the restart ends").success());
    let text = std::fs::read_to_string(&output).expect("the new version ran");
    assert!(
        text.contains(&format!("slot={}", Slot::B.directory())),
        "{text}"
    );
    assert_eq!(store.load().expect("the state is read").active, Slot::B);
}

/// The installer writes where the slots are; the launcher follows that over its own rule.
#[test]
#[cfg(unix)]
fn the_slot_root_written_by_the_installer_is_used() {
    let root = root("written");
    let app = root.join("app");
    std::fs::create_dir_all(&app).expect("the app folder is made");
    let launcher = app.join("sharex-launcher");
    std::fs::copy(LAUNCHER, &launcher).expect("the launcher is copied");
    let slots = root.join("slots");
    std::fs::write(app.join("slot-root"), format!("{}\n", slots.display()))
        .expect("the root is written");
    let store = SlotStore::new(slots.clone());
    slot_with_program(&store, Slot::A, &program("exit 0"));

    let output = root.join("out.txt");
    let mut command = Command::new(&launcher);
    command
        .env_remove("SHAREX_SLOT_ROOT")
        .env("SHAREX_TEST_OUTPUT", &output);
    let result = output_of_copy(&mut command);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = std::fs::read_to_string(&output).expect("the program ran");
    assert!(
        text.contains(&format!("root={}", slots.display())),
        "{text}"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn an_install_under_the_local_folder_keeps_the_slots_in_the_data_folder() {
    let home = PathBuf::from(std::env::var_os("HOME").expect("the home folder of the user"));
    let launcher = home.join(".local/lib/sharex/launcher/sharex");
    let root = default_slot_root(&launcher).expect("the slots are in the data folder of the user");
    let data = match std::env::var_os("XDG_DATA_HOME") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => home.join(".local/share"),
    };
    assert_eq!(root, data.join("sharex").join("updater"));
}

#[test]
#[cfg(not(target_os = "linux"))]
fn the_slots_are_not_in_the_data_folder_on_this_system() {
    // Only Linux keeps the slots in the data folder of the user: the other systems keep them next to the
    // launcher, so that an install under the local folder has no say in it.
    let home = PathBuf::from(std::env::var_os("HOME").expect("the home folder of the user"));
    let launcher = home.join(".local/lib/sharex/launcher/sharex");
    assert!(default_slot_root(&launcher).is_none());
}

#[test]
fn the_slots_are_next_to_the_launcher_when_it_is_not_in_the_local_folder() {
    assert_eq!(
        default_slot_root(Path::new("/opt/sharex/sharex-launcher")),
        None
    );
}

/// A portable zip just unzipped: the launcher at the top, under the name people start, the marker and ShareX in `app`.
fn portable_zip(root: &Path, app: &[u8]) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let launcher = root.join("sharex");
    std::fs::copy(LAUNCHER, &launcher).expect("the launcher is copied");
    std::fs::write(root.join("Portable"), b"").expect("the marker is written");
    std::fs::create_dir_all(root.join("app")).expect("the app folder is made");
    let program = root
        .join("app")
        .join(sharex_updater::sys::slot_executable_name());
    std::fs::write(&program, app).expect("the program is written");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
        .expect("the program may be run");
    launcher
}

/// Like [`run_portable`], for a start that may fail.
fn start_portable(launcher: &Path, output: &Path) -> Output {
    let mut command = Command::new(launcher);
    command.env_remove("SHAREX_SLOT_ROOT");
    command.env("SHAREX_TEST_OUTPUT", output);
    output_of_copy(&mut command)
}

/// Runs the launcher of a portable folder, as a double click does: nothing tells it where the slots are.
fn run_portable(launcher: &Path, output: &Path) -> String {
    let result = start_portable(launcher, output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    std::fs::read_to_string(output).expect("the program wrote what it knows")
}

#[test]
fn a_portable_zip_moves_its_app_into_a_slot_and_updates_into_the_other() {
    let root = root("portable");
    let store = SlotStore::new(root.clone());
    let launcher = portable_zip(&root, &program("exit 0"));
    let output = root.join("out.txt");

    let text = run_portable(&launcher, &output);
    assert!(
        text.contains(&format!("slot={}", Slot::B.directory())),
        "{text}"
    );
    assert!(
        text.contains(&format!("launcher={}", launcher.display())),
        "{text}"
    );
    assert!(
        text.lines().any(|line| line == "no_updates="),
        "a program in a slot is updated: {text}"
    );
    assert!(
        text.contains(&format!(
            "cwd={}",
            store.slot_dir(Slot::B).join("app").display()
        )),
        "{text}"
    );
    assert!(!root.join("app").exists(), "the app is in its slot");

    // An update stages into the other slot, and the next start runs and promotes it.
    let new = program("exit 0 # new");
    let archive = tarball(&new);
    let (manifest, artifact) = manifest_for(&new, &archive);
    let staged = stage_into_inactive_slot(&store, &manifest, &artifact, &archive)
        .expect("the payload is staged");
    assert_eq!(staged.slot, Slot::A);
    let text = run_portable(&launcher, &output);
    assert!(
        text.contains(&format!("slot={}", Slot::A.directory())),
        "{text}"
    );
    assert_eq!(store.load().expect("the state is read").active, Slot::A);
}

#[test]
fn a_portable_folder_that_cannot_hold_slots_still_starts() {
    use std::os::unix::fs::PermissionsExt;
    let root = root("portable-shared");
    let launcher = portable_zip(&root, &program("exit 0"));
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o777))
        .expect("the folder is shared");
    let output =
        std::env::temp_dir().join(format!("sharex-launcher-shared-{}.txt", std::process::id()));

    let text = run_portable(&launcher, &output);
    assert!(
        text.contains(&format!("cwd={}", root.join("app").display())),
        "{text}"
    );
    assert!(
        text.contains(&format!("launcher={}", launcher.display())),
        "{text}"
    );
    assert!(root.join("app").exists(), "nothing was moved");
    assert!(!root.join("slots.json").exists(), "nothing was written");
    let _ = std::fs::remove_file(output);
}

/// A first start that was stopped before it could move `app` into a slot: the next one finishes the move.
#[test]
fn a_first_start_that_was_cut_short_is_finished_by_the_next_one() {
    use std::os::unix::fs::PermissionsExt;
    let root = root("cut-short");
    let launcher = portable_zip(&root, &program("exit 0"));
    let app = root.join("app");
    let output = root.join("out.txt");

    // A folder that may not be written cannot be moved to another parent: the state is saved and `app` stays.
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o500)).expect("locked");
    let first = start_portable(&launcher, &output);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(app.exists(), "app stayed where it was");

    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o700)).expect("unlocked");
    for start in ["second", "third"] {
        let result = start_portable(&launcher, &output);
        assert!(
            result.status.success(),
            "{start}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let text = std::fs::read_to_string(&output).expect("the program ran");
        // The state of the first try names slot B, so the move that works takes the other one.
        assert!(
            text.contains(&format!(
                "cwd={}",
                root.join("slot_a").join("app").display()
            )),
            "{start}: {text}"
        );
    }
    assert!(!app.exists());
}

/// A program in a slot that no state names, as a start cut short between the move and the state used to leave it:
/// it is neither run nor deleted, and unzipping again brings ShareX back.
#[test]
fn a_program_stranded_in_a_slot_without_a_state_is_not_deleted() {
    let root = root("stranded");
    let launcher = portable_zip(&root, &program("exit 0"));
    let stranded = root.join("slot_b").join("app");
    std::fs::create_dir_all(root.join("slot_b")).expect("the slot is made");
    std::fs::rename(root.join("app"), &stranded).expect("the app is moved");
    let exe = stranded.join(sharex_updater::sys::slot_executable_name());

    let output = root.join("out.txt");
    let result = start_portable(&launcher, &output);
    assert!(
        !result.status.success(),
        "nothing says what the program should be"
    );
    assert!(!output.exists(), "it did not run");
    assert!(exe.is_file(), "and it was not deleted");

    // The zip is unzipped over the folder again.
    let app = root.join("app");
    std::fs::create_dir_all(&app).expect("the app folder is made");
    std::fs::copy(&exe, app.join(sharex_updater::sys::slot_executable_name())).expect("unzipped");
    let result = start_portable(&launcher, &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(output.exists());
}

/// Slot folders that hold other things are somebody's files: ShareX runs from `app` and leaves them alone.
#[test]
fn slot_folders_of_somebody_else_are_left_alone() {
    let root = root("foreign");
    let launcher = portable_zip(&root, &program("exit 0"));
    for name in ["slot_a", "slot_b"] {
        std::fs::create_dir_all(root.join(name)).expect("the folder is made");
        std::fs::write(root.join(name).join("notes.txt"), name).expect("the file is written");
    }

    let output = root.join("out.txt");
    for _ in 0..2 {
        let result = start_portable(&launcher, &output);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    assert!(root.join("app").exists());
    for name in ["slot_a", "slot_b"] {
        assert_eq!(
            std::fs::read_to_string(root.join(name).join("notes.txt")).expect("still there"),
            name
        );
    }
}

/// Slot A holds somebody's files and slot B is free, so `app` runs outside the slots: the program is told no slot
/// and no root, and to stage no update, or it would stage into B and offer a restart that runs the old `app` again.
#[test]
fn a_start_outside_the_slots_names_no_slot_and_stages_no_update() {
    let root = root("outside-slots");
    let launcher = portable_zip(&root, &program("exit 0"));
    std::fs::create_dir_all(root.join("slot_a")).expect("the folder is made");
    std::fs::write(root.join("slot_a").join("notes.txt"), "mine").expect("the file is written");

    let output = root.join("out.txt");
    let mut command = Command::new(&launcher);
    // What a start before left in the environment does not carry over.
    command
        .env("SHAREX_SLOT_ROOT", "")
        .env("SHAREX_ACTIVE_SLOT", "slot_b")
        .env("SHAREX_TEST_OUTPUT", &output);
    let result = output_of_copy(&mut command);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = std::fs::read_to_string(&output).expect("the program ran");
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines.contains(&format!("launcher={}", launcher.display()).as_str()),
        "{text}"
    );
    assert!(
        lines.contains(&format!("cwd={}", root.join("app").display()).as_str()),
        "{text}"
    );
    for expected in ["root=", "slot=", "no_updates=1"] {
        assert!(lines.contains(&expected), "{expected}: {text}");
    }
    assert!(!root.join("slot_b").exists(), "slot B stays free");
}

/// A folder that became open to others after ShareX moved into its slot: no slot is run, only a fresh `app`.
#[test]
fn a_folder_others_may_write_never_runs_a_slot() {
    use std::os::unix::fs::PermissionsExt;
    let root = root("opened-up");
    let launcher = portable_zip(&root, &program("exit 0"));
    let output = root.join("out.txt");
    assert!(start_portable(&launcher, &output).status.success());
    std::fs::remove_file(&output).expect("removed");

    // Somebody else puts a newer program in the other slot.
    let planted = root.join("slot_a").join("app");
    std::fs::create_dir_all(&planted).expect("the slot is made");
    std::fs::write(
        planted.join(sharex_updater::sys::slot_executable_name()),
        program("exit 0"),
    )
    .expect("planted");
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o777)).expect("opened");

    let result = start_portable(&launcher, &output);
    assert!(!result.status.success());
    assert!(!output.exists(), "no slot was run");

    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).expect("closed");
}

#[test]
fn a_linked_app_folder_is_refused() {
    let root = root("linked");
    let launcher = portable_zip(&root, &program("exit 0"));
    let elsewhere = self::root("linked-target").join("app");
    std::fs::rename(root.join("app"), &elsewhere).expect("moved");
    std::os::unix::fs::symlink(&elsewhere, root.join("app")).expect("linked");

    let output = root.join("out.txt");
    let result = start_portable(&launcher, &output);
    assert!(!result.status.success());
    assert!(!output.exists(), "the link was not followed");
}
