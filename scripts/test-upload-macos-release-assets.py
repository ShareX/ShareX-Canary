#!/usr/bin/env python3
"""Tests for scripts/upload-macos-release-assets.sh."""

import hashlib
import json
import os
import shutil
import stat
import subprocess
import tempfile
import unittest
import zipfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SCRIPT = REPO_ROOT / "scripts" / "upload-macos-release-assets.sh"
MANIFEST_SCRIPT = REPO_ROOT / "scripts" / "build-release-manifest.py"

VERSION = "0.7.0"
TAG = f"v{VERSION}"
COMMIT_SHA = "a" * 40
RUN_ID = "123456789"
DMG_NAME = f"ShareX-Canary-{VERSION}-macos-arm64.dmg"
ZIP_NAME = f"ShareX-Canary-{VERSION}-macos-arm64.zip"


def sha256_upper(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest().upper()


def write_zip(path: Path, files: dict[str, bytes]) -> None:
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, content in files.items():
            archive.writestr(name, content)


class UploadMacosReleaseAssetsTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="sharex-upload-macos-test-"))
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def make_artifact_dir(
        self,
        *,
        repo: str = "ShareX/ShareX-Canary",
        version: str = VERSION,
        commit_sha: str = COMMIT_SHA,
        is_release: bool = True,
        run_id: str = RUN_ID,
    ) -> Path:
        art = self.tmp / "artifact"
        art.mkdir(parents=True, exist_ok=True)
        dmg = art / DMG_NAME
        z = art / ZIP_NAME
        dmg.write_bytes(b"fake-dmg-payload")
        write_zip(z, {"ShareX.app/Contents/MacOS/sharex": b"fake-macos-binary"})

        dmg_sha = sha256_upper(dmg.read_bytes())
        zip_sha = sha256_upper(z.read_bytes())
        (art / "SHA256SUMS.txt").write_text(
            f"{dmg_sha.lower()}  {DMG_NAME}\n{zip_sha.lower()}  {ZIP_NAME}\n",
            encoding="utf-8",
        )
        meta = {
            "repo": repo,
            "commit_sha": commit_sha,
            "version": version,
            "arch": "arm64",
            "target": "aarch64-apple-darwin",
            "profile": "release-fast",
            "is_release": is_release,
            "signed": "adhoc",
            "notarized": False,
            "runner": "meepbook-macos",
            "run_id": run_id,
            "run_url": f"https://github.com/ShareX/ShareX-GPUI-macos-ci/actions/runs/{run_id}",
            "files": {DMG_NAME: dmg_sha, ZIP_NAME: zip_sha},
        }
        (art / "metadata.json").write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")
        return art

    def make_base_manifest(self) -> Path:
        base_dir = self.tmp / "base-assets"
        base_dir.mkdir(parents=True, exist_ok=True)
        (base_dir / f"ShareX-Canary-{VERSION}-windows-x64-setup.exe").write_bytes(b"win-setup")
        (base_dir / f"ShareX-Canary-{VERSION}-linux-x64.AppImage").write_bytes(b"linux-appimage")
        out = self.tmp / "sharex-release.json"
        res = subprocess.run(
            [
                "python3",
                str(MANIFEST_SCRIPT),
                "--dir",
                str(base_dir),
                "--version",
                VERSION,
                "--seq",
                "9",
                "--channel",
                "stable",
                "--issued-at",
                "2026-12-29T00:00:00Z",
                "--out",
                str(out),
            ],
            capture_output=True,
            text=True,
        )
        self.assertEqual(res.returncode, 0, res.stderr)
        return out

    def test_offline_dry_run_valid_with_manifest_merge(self) -> None:
        art = self.make_artifact_dir()
        manifest = self.make_base_manifest()
        res = subprocess.run(
            [
                "bash",
                str(SCRIPT),
                "--tag",
                TAG,
                "--artifact-dir",
                str(art),
                "--expected-sha",
                COMMIT_SHA,
                "--manifest",
                str(manifest),
                "--dry-run",
            ],
            capture_output=True,
            text=True,
        )
        self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
        self.assertIn("Verified macOS artifact:", res.stdout)
        self.assertIn("[dry-run] Merged sharex-release.json SHA256:", res.stdout)
        self.assertIn("[dry-run] Would upload", res.stdout)

    def test_offline_dry_run_requires_expected_sha(self) -> None:
        art = self.make_artifact_dir()
        res = subprocess.run(
            ["bash", str(SCRIPT), "--tag", TAG, "--artifact-dir", str(art), "--dry-run"],
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("--expected-sha is required", res.stderr)

    def test_offline_dry_run_rejects_tampered_dmg(self) -> None:
        art = self.make_artifact_dir()
        (art / DMG_NAME).write_bytes(b"tampered")
        res = subprocess.run(
            [
                "bash",
                str(SCRIPT),
                "--tag",
                TAG,
                "--artifact-dir",
                str(art),
                "--expected-sha",
                COMMIT_SHA,
                "--dry-run",
            ],
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("SHA256 mismatch", res.stderr)

    def test_offline_dry_run_rejects_mismatched_sha_and_repo_and_non_release(self) -> None:
        art = self.make_artifact_dir()
        res_sha = subprocess.run(
            [
                "bash",
                str(SCRIPT),
                "--tag",
                TAG,
                "--artifact-dir",
                str(art),
                "--expected-sha",
                "b" * 40,
                "--dry-run",
            ],
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(res_sha.returncode, 0)
        self.assertIn("commit_sha", res_sha.stderr)

        shutil.rmtree(art)
        art = self.make_artifact_dir(repo="fiscava/ShareX-Lite")
        res_repo = subprocess.run(
            [
                "bash",
                str(SCRIPT),
                "--tag",
                TAG,
                "--artifact-dir",
                str(art),
                "--expected-sha",
                COMMIT_SHA,
                "--dry-run",
            ],
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(res_repo.returncode, 0)
        self.assertIn("'repo' mismatch", res_repo.stderr)

        shutil.rmtree(art)
        art = self.make_artifact_dir(is_release=False)
        res_rel = subprocess.run(
            [
                "bash",
                str(SCRIPT),
                "--tag",
                TAG,
                "--artifact-dir",
                str(art),
                "--expected-sha",
                COMMIT_SHA,
                "--dry-run",
            ],
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(res_rel.returncode, 0)
        self.assertIn("'is_release' must be true", res_rel.stderr)

    def test_offline_dry_run_rejects_extra_file_and_symlink(self) -> None:
        art = self.make_artifact_dir()
        (art / "unexpected.txt").write_text("hi", encoding="utf-8")
        res = subprocess.run(
            [
                "bash",
                str(SCRIPT),
                "--tag",
                TAG,
                "--artifact-dir",
                str(art),
                "--expected-sha",
                COMMIT_SHA,
                "--dry-run",
            ],
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("entries mismatch", res.stderr)

        (art / "unexpected.txt").unlink()
        target = self.tmp / "real.dmg"
        shutil.move(art / DMG_NAME, target)
        os.symlink(target, art / DMG_NAME)
        res_sym = subprocess.run(
            [
                "bash",
                str(SCRIPT),
                "--tag",
                TAG,
                "--artifact-dir",
                str(art),
                "--expected-sha",
                COMMIT_SHA,
                "--dry-run",
            ],
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(res_sym.returncode, 0)
        self.assertIn("not a regular file", res_sym.stderr)

    def test_end_to_end_draft_transfer_with_fake_gh(self) -> None:
        art = self.make_artifact_dir()
        base_manifest = self.make_base_manifest()
        changelog = self.tmp / "CHANGELOG.md"
        changelog.write_text(
            f"# Changelog\n\n## [ShareX {VERSION}](https://github.com/ShareX/ShareX-Canary/releases/tag/{TAG}) - 2026-12-29\n\n"
            "### Highlights\n\n- **Unified release:** Linux, Windows, and macOS published together.\n",
            encoding="utf-8",
        )

        win_bytes = b"win-setup"
        linux_bytes = b"linux-appimage"
        state_file = self.tmp / "state.json"
        initial_state = {
            "isDraft": True,
            "url": f"https://github.com/ShareX/ShareX-Canary/releases/tag/{TAG}",
            "name": f"ShareX {VERSION}",
            "body": "### Checksums (SHA-256)\n\n| File | SHA256 |\n| --- | --- |\n",
            "assets": {
                f"ShareX-Canary-{VERSION}-windows-x64-setup.exe": {
                    "id": 101,
                    "bytes_hex": win_bytes.hex(),
                    "size": len(win_bytes),
                    "digest": f"sha256:{sha256_upper(win_bytes).lower()}",
                },
                f"ShareX-Canary-{VERSION}-linux-x64.AppImage": {
                    "id": 102,
                    "bytes_hex": linux_bytes.hex(),
                    "size": len(linux_bytes),
                    "digest": f"sha256:{sha256_upper(linux_bytes).lower()}",
                },
                "sharex-release.json": {
                    "id": 103,
                    "bytes_hex": base_manifest.read_bytes().hex(),
                    "size": base_manifest.stat().st_size,
                    "digest": f"sha256:{sha256_upper(base_manifest.read_bytes()).lower()}",
                },
            },
        }
        state_file.write_text(json.dumps(initial_state), encoding="utf-8")

        fake_bin = self.tmp / "bin"
        fake_bin.mkdir()
        fake_gh = fake_bin / "gh"
        fake_gh.write_text(
            f"""#!/usr/bin/env python3
import hashlib, json, os, sys
from pathlib import Path

STATE = Path({str(state_file)!r})
ART = Path({str(art)!r})
STAGING_TAG = "staging-sharex-canary-{VERSION}-run-{RUN_ID}"
COMMIT = {COMMIT_SHA!r}

args = sys.argv[1:]
state = json.loads(STATE.read_text(encoding="utf-8"))

def asset_list():
    return [
        {{"id": v["id"], "name": k, "size": v["size"], "digest": v["digest"]}}
        for k, v in state["assets"].items()
    ]

if args[:2] == ["release", "view"]:
    print(json.dumps({{
        "isDraft": state["isDraft"],
        "url": state["url"],
        "name": state["name"],
        "body": state["body"],
        "assets": asset_list(),
    }}))
    raise SystemExit(0)

if args[:2] == ["release", "upload"]:
    files = [a for a in args[3:] if not a.startswith("-")]
    # skip repo value after --repo
    filtered = []
    skip = False
    for a in args[3:]:
        if skip:
            skip = False
            continue
        if a == "--repo":
            skip = True
            continue
        if a == "--clobber":
            continue
        filtered.append(a)
    next_id = 500
    for fp in filtered:
        p = Path(fp)
        data = p.read_bytes()
        digest = "sha256:" + hashlib.sha256(data).hexdigest()
        state["assets"][p.name] = {{
            "id": next_id,
            "bytes_hex": data.hex(),
            "size": len(data),
            "digest": digest,
        }}
        next_id += 1
    STATE.write_text(json.dumps(state), encoding="utf-8")
    raise SystemExit(0)

if args[:2] == ["release", "edit"]:
    for i, a in enumerate(args):
        if a == "--notes-file":
            state["body"] = Path(args[i + 1]).read_text(encoding="utf-8")
    STATE.write_text(json.dumps(state), encoding="utf-8")
    raise SystemExit(0)

if args[:2] == ["run", "view"]:
    print(json.dumps({{
        "status": "completed",
        "conclusion": "success",
        "event": "workflow_dispatch",
        "workflowName": "ShareX-Canary macOS CI",
        "url": "https://github.com/ShareX/ShareX-GPUI-macos-ci/actions/runs/{RUN_ID}",
    }}))
    raise SystemExit(0)

if args[0] == "api":
    endpoint = [a for a in args[1:] if a.startswith("repos/")][0]
    if endpoint.endswith("/git/ref/tags/{TAG}"):
        print(json.dumps({{"object": {{"type": "commit", "sha": COMMIT}}}}))
        raise SystemExit(0)
    if "/compare/develop..." in endpoint:
        print("identical" if "--jq" in args else json.dumps({{"status": "identical"}}))
        raise SystemExit(0)
    if endpoint.startswith("repos/ShareX/ShareX-GPUI-macos-ci/releases?"):
        staging_assets = []
        for idx, name in enumerate([{DMG_NAME!r}, {ZIP_NAME!r}, "SHA256SUMS.txt", "metadata.json"], start=201):
            raw = (ART / name).read_bytes()
            staging_assets.append({{
                "id": idx,
                "name": name,
                "size": len(raw),
                "digest": "sha256:" + hashlib.sha256(raw).hexdigest(),
            }})
        print(json.dumps([{{"tag_name": STAGING_TAG, "draft": True, "assets": staging_assets}}]))
        raise SystemExit(0)
    if endpoint.startswith("repos/ShareX/ShareX-GPUI-macos-ci/releases/assets/"):
        aid = int(endpoint.rsplit("/", 1)[1])
        names = {{201: {DMG_NAME!r}, 202: {ZIP_NAME!r}, 203: "SHA256SUMS.txt", 204: "metadata.json"}}
        sys.stdout.buffer.write((ART / names[aid]).read_bytes())
        raise SystemExit(0)
    if endpoint.startswith("repos/ShareX/ShareX-Canary/releases?"):
        print(json.dumps([{{"tag_name": "{TAG}", "draft": state["isDraft"], "assets": asset_list()}}]))
        raise SystemExit(0)
    if endpoint.startswith("repos/ShareX/ShareX-Canary/releases/assets/"):
        aid = int(endpoint.rsplit("/", 1)[1])
        for v in state["assets"].values():
            if v["id"] == aid:
                sys.stdout.buffer.write(bytes.fromhex(v["bytes_hex"]))
                raise SystemExit(0)
        raise SystemExit(1)

raise SystemExit(f"Unexpected fake gh call: {{args}}")
""",
            encoding="utf-8",
        )
        fake_gh.chmod(fake_gh.stat().st_mode | stat.S_IEXEC)

        env = dict(os.environ)
        env["PATH"] = f"{fake_bin}:{env['PATH']}"

        # First verify it refuses a published release without --allow-published.
        pub_state = dict(initial_state, isDraft=False)
        state_file.write_text(json.dumps(pub_state), encoding="utf-8")
        res_pub = subprocess.run(
            ["bash", str(SCRIPT), "--tag", TAG, "--run-id", RUN_ID, "--changelog", str(changelog)],
            env=env,
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(res_pub.returncode, 0)
        self.assertIn("already published", res_pub.stderr)

        # Now run against the draft release.
        state_file.write_text(json.dumps(initial_state), encoding="utf-8")
        res = subprocess.run(
            ["bash", str(SCRIPT), "--tag", TAG, "--run-id", RUN_ID, "--changelog", str(changelog)],
            env=env,
            capture_output=True,
            text=True,
        )
        self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
        self.assertIn("OK: updated", res.stdout)
        self.assertIn("isDraft=True", res.stdout)

        final_state = json.loads(state_file.read_text(encoding="utf-8"))
        self.assertTrue(final_state["isDraft"])
        self.assertEqual(
            set(final_state["assets"].keys()),
            {
                f"ShareX-Canary-{VERSION}-windows-x64-setup.exe",
                f"ShareX-Canary-{VERSION}-linux-x64.AppImage",
                DMG_NAME,
                ZIP_NAME,
                "sharex-release.json",
            },
        )
        merged_manifest = json.loads(bytes.fromhex(final_state["assets"]["sharex-release.json"]["bytes_hex"]))
        self.assertEqual(merged_manifest["seq"], 9)
        self.assertEqual([a["id"] for a in merged_manifest["artifacts"]], ["linux-x64-appimage", "macos-arm64-app", "windows-x64-setup"])
        mac_entry = next(a for a in merged_manifest["artifacts"] if a["id"] == "macos-arm64-app")
        self.assertEqual(mac_entry["file"], ZIP_NAME)
        self.assertEqual(mac_entry["files"][0]["path"], "ShareX.app/Contents/MacOS/sharex")

        body = final_state["body"]
        self.assertIn("### Highlights", body)
        self.assertIn("Unified release:", body)
        self.assertNotIn("getsharex.com/changelog", body)
        dmg_digest = sha256_upper(bytes.fromhex(final_state["assets"][DMG_NAME]["bytes_hex"]))
        zip_digest = sha256_upper(bytes.fromhex(final_state["assets"][ZIP_NAME]["bytes_hex"]))
        man_digest = sha256_upper(bytes.fromhex(final_state["assets"]["sharex-release.json"]["bytes_hex"]))
        self.assertIn(f"| {DMG_NAME} | `{dmg_digest}` |", body)
        self.assertIn(f"| {ZIP_NAME} | `{zip_digest}` |", body)
        self.assertIn(f"| sharex-release.json | `{man_digest}` |", body)


if __name__ == "__main__":
    unittest.main()
