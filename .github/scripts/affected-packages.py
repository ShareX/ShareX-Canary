#!/usr/bin/env python3
"""Print the `cargo test` package arguments a pull request needs.

Usage: affected-packages.py <base-commit> <head-commit>

Prints `--workspace` when a change can reach every package (the root Cargo.toml or Cargo.lock, the toolchain or cargo
config, the CI files, or scripts/legacy.rev, the C# app the tests compare with). Other files outside a package (docs)
are ignored, except the ones a package reads across a package boundary (EXTRA_TOUCHED). Otherwise prints
`-p <name>` for each package that changed plus every workspace package that depends on one of them, directly or not
(normal, dev and build dependencies). Prints nothing when no package changed.
"""

import json
import subprocess
import sys
from pathlib import Path


# Changes here can affect every package.
GLOBAL_FILES = {
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain",
    "rust-toolchain.toml",
    ".github/workflows/rust.yml",
    "scripts/legacy.rev",
    "scripts/fetch-legacy.sh",
    "crates/profile_dirs.rs",
}
GLOBAL_DIRS = (".cargo/", ".github/scripts/")

# Files a package reads with include_str! or include_bytes! from outside its own directory, where no dependency
# edge leads back to it, so the reverse-dependency walk below cannot reach the reader on its own. A path ending
# in `/` is a directory prefix. Without these, renaming the file or a key in it leaves CI green and breaks the
# reader's next build instead.
EXTRA_TOUCHED = {
    # sharex-uploaders' api_keys test checks the script sets exactly the SHAREX_* keys the module reads.
    "scripts/api-keys-env.ps1": {"sharex-uploaders"},
    # sharex-app and sharex-nsh-app embed the native messaging host manifests; neither depends on the host.
    "crates/sharex-native-messaging-host/assets/": {"sharex-app", "sharex-nsh-app"},
    # sharex-nsh-app embeds the logo from sharex-app's assets without depending on sharex-app.
    "crates/sharex-app/assets/ShareX_Logo.png": {"sharex-nsh-app"},
}


def run(*args: str) -> str:
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


def main() -> int:
    base, head = sys.argv[1], sys.argv[2]
    changed = [line for line in run("git", "diff", "--name-only", base, head).splitlines() if line]

    root = Path(run("git", "rev-parse", "--show-toplevel").strip())
    meta = json.loads(run("cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"))
    members = set(meta["workspace_members"])
    packages = [p for p in meta["packages"] if p["id"] in members]
    # `as_posix`: git names files with `/`, also on Windows.
    dirs = {Path(p["manifest_path"]).parent.resolve().relative_to(root.resolve()).as_posix(): p["name"] for p in packages}

    touched: set[str] = set()
    for path in changed:
        if path in GLOBAL_FILES or path.startswith(GLOBAL_DIRS):
            print("--workspace")
            return 0
        owner = next((name for d, name in dirs.items() if path.startswith(d + "/")), None)
        if owner is not None:
            touched.add(owner)
        for extra, readers in EXTRA_TOUCHED.items():
            if path == extra or (extra.endswith("/") and path.startswith(extra)):
                touched.update(readers)

    # Reverse dependencies among workspace packages (path dependencies only, which is how the workspace links).
    dependants: dict[str, set[str]] = {p["name"]: set() for p in packages}
    for p in packages:
        for dep in p["dependencies"]:
            if dep.get("path") and dep["name"] in dependants:
                dependants[dep["name"]].add(p["name"])

    affected = set(touched)
    queue = list(touched)
    while queue:
        for user in dependants.get(queue.pop(), ()):
            if user not in affected:
                affected.add(user)
                queue.append(user)

    print(" ".join(f"-p {name}" for name in sorted(affected)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
