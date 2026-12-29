#!/usr/bin/env python3
"""Unit tests for scripts/build-release-body.py."""

import hashlib
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

SCRIPT_PATH = Path(__file__).resolve().with_name("build-release-body.py")
SPEC = importlib.util.spec_from_file_location("build_release_body", SCRIPT_PATH)
assert SPEC is not None and SPEC.loader is not None
MOD = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MOD)


SAMPLE_CHANGELOG = """# Changelog

## Unreleased

### Highlights

- **Upcoming item:** Not released yet.

## [ShareX 0.5.10](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.5.10) - 2026-12-30

### Highlights

- **Tenth patch:** Should never match 0.5.1.

## [ShareX 0.5.1](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.5.1) - 2026-12-22

### Highlights

- **Native Shell (NSH) transition:** First NSH Canary release.
- **Region capture:** High-contrast reticle and window snap.

## [ShareX 0.5.1-rc1](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.5.1-rc1) - 2026-12-21

* Release candidate bullet without a subheading.

## [ShareX 0.4.1](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.4.1) - 2026-12-20

> **IMPORTANT NOTICE:** Bridging release.

### Highlights since v0.4.0

- **Final GPUI release:** Moves GPUI updates to ShareX-GPUI.
"""


class BuildReleaseBodyTests(unittest.TestCase):
    def test_extracts_exact_version_without_prefix_collision(self) -> None:
        section = MOD.extract_changelog_section(SAMPLE_CHANGELOG, "0.5.1")
        self.assertIn("First NSH Canary release.", section)
        self.assertNotIn("Tenth patch", section)
        self.assertNotIn("Release candidate bullet", section)

    def test_extracts_prerelease_version_and_wraps_flat_bullets(self) -> None:
        section = MOD.extract_changelog_section(SAMPLE_CHANGELOG, "0.5.1-rc1")
        formatted = MOD.format_notes_block(section)
        self.assertTrue(formatted.startswith("### Changelog\n\n* Release candidate bullet"))

    def test_preserves_blockquote_and_subheadings_like_v0_4_1(self) -> None:
        section = MOD.extract_changelog_section(SAMPLE_CHANGELOG, "0.4.1")
        formatted = MOD.format_notes_block(section)
        self.assertTrue(formatted.startswith("> **IMPORTANT NOTICE:**"))
        self.assertIn("### Highlights since v0.4.0", formatted)

    def test_ad_hoc_macos_notice_only_when_requested(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            body = MOD.build_release_body(asset_dir=Path(tmp), macos_ad_hoc=True)
            self.assertIn(MOD.MACOS_AD_HOC_NOTE, body)
            self.assertLess(body.index(MOD.MACOS_AD_HOC_NOTE), body.index("### Checksums"))
            self.assertNotIn(MOD.MACOS_AD_HOC_NOTE, MOD.build_release_body(asset_dir=Path(tmp)))

    def test_full_release_body_from_changelog_and_dir(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            changelog = root / "CHANGELOG.md"
            changelog.write_text(SAMPLE_CHANGELOG, encoding="utf-8")

            out_dir = root / "Output"
            out_dir.mkdir()
            (out_dir / "ShareX-Canary-0.5.1-windows-x64-setup.exe").write_bytes(b"setup-bytes")
            (out_dir / "ShareX-Canary-0.5.1-linux-x64.AppImage").write_bytes(b"appimage-bytes")
            (out_dir / "ignored.sha256").write_text("deadbeef", encoding="utf-8")

            body = MOD.build_release_body(
                version="0.5.1",
                changelog_path=changelog,
                asset_dir=out_dir,
            )

            expected_linux = hashlib.sha256(b"appimage-bytes").hexdigest().upper()
            expected_win = hashlib.sha256(b"setup-bytes").hexdigest().upper()

            self.assertNotIn("getsharex.com/changelog", body)
            self.assertIn("### Highlights", body)
            self.assertIn("First NSH Canary release.", body)
            self.assertIn("### Checksums (SHA-256)", body)
            self.assertIn(f"| ShareX-Canary-0.5.1-linux-x64.AppImage | `{expected_linux}` |", body)
            self.assertIn(f"| ShareX-Canary-0.5.1-windows-x64-setup.exe | `{expected_win}` |", body)
            self.assertNotIn("ignored.sha256", body)
            self.assertLess(
                body.index("ShareX-Canary-0.5.1-linux-x64.AppImage"),
                body.index("ShareX-Canary-0.5.1-windows-x64-setup.exe"),
            )

    def test_falls_back_to_generated_notes_when_version_missing_from_changelog(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            changelog = root / "CHANGELOG.md"
            changelog.write_text(SAMPLE_CHANGELOG, encoding="utf-8")

            gen = root / "generated.md"
            gen.write_text("## What's Changed\n* fix(updater): auto-check every 5h by @McoreD in #2071\n", encoding="utf-8")

            out_dir = root / "Output"
            out_dir.mkdir()
            (out_dir / "sharex-release.json").write_bytes(b"{}")

            body = MOD.build_release_body(
                version="0.5.2",
                changelog_path=changelog,
                generated_notes_path=gen,
                asset_dir=out_dir,
            )

            self.assertNotIn("getsharex.com/changelog", body)
            self.assertIn("### Changelog\n* fix(updater): auto-check every 5h", body)
            self.assertIn("### Checksums (SHA-256)", body)

    def test_dry_run_without_version_outputs_only_checksums(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            out_dir = root / "Output"
            out_dir.mkdir()
            (out_dir / "sharex-release.json").write_bytes(b"{}")

            body = MOD.build_release_body(version="", asset_dir=out_dir)
            self.assertTrue(body.startswith("### Checksums (SHA-256)\n"))
            self.assertNotIn("getsharex.com/changelog", body)

    def test_preserves_checksums_from_existing_release_body(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            changelog = root / "CHANGELOG.md"
            changelog.write_text(SAMPLE_CHANGELOG, encoding="utf-8")

            old_body = root / "old.md"
            old_body.write_text(
                "**Changelog:** https://getsharex.com/changelog#v0.5.1\n\n"
                "| File | SHA256 |\n"
                "| --- | --- |\n"
                "| ShareX-Canary-0.5.1-windows-x64-setup.exe | `AABBCC` |\n",
                encoding="utf-8",
            )

            rebuilt = MOD.build_release_body(
                version="0.5.1",
                changelog_path=changelog,
                checksums_from=old_body,
            )
            self.assertNotIn("getsharex.com/changelog", rebuilt)
            self.assertIn("### Highlights", rebuilt)
            self.assertIn("### Checksums (SHA-256)", rebuilt)
            self.assertIn("| ShareX-Canary-0.5.1-windows-x64-setup.exe | `AABBCC` |", rebuilt)

    def test_check_changelog_cli_exit_codes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            changelog = Path(tmp) / "CHANGELOG.md"
            changelog.write_text(SAMPLE_CHANGELOG, encoding="utf-8")

            self.assertEqual(
                MOD.main(["--check-changelog", "--version", "0.5.1", "--changelog", str(changelog)]),
                0,
            )
            self.assertEqual(
                MOD.main(["--check-changelog", "--version", "0.9.9", "--changelog", str(changelog)]),
                1,
            )

    def test_repo_changelog_has_v0_5_1_and_v0_4_1(self) -> None:
        repo_changelog = SCRIPT_PATH.parent.parent / "CHANGELOG.md"
        self.assertTrue(repo_changelog.is_file(), "Root CHANGELOG.md should exist")
        self.assertEqual(
            MOD.main(["--check-changelog", "--version", "0.5.1", "--changelog", str(repo_changelog)]),
            0,
        )
        self.assertEqual(
            MOD.main(["--check-changelog", "--version", "0.4.1", "--changelog", str(repo_changelog)]),
            0,
        )

    def test_builds_sorted_checksums_from_assets_json_and_preserves_notes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            missing_changelog = root / "CHANGELOG.md"
            missing_changelog.write_text("# Changelog\n", encoding="utf-8")

            notes_from = root / "existing-body.md"
            notes_from.write_text(
                "### Changelog\n\n* Generated note from draft\n\n"
                "### Checksums (SHA-256)\n\n| File | SHA256 |\n| --- | --- |\n"
                "| old.bin | `0000` |\n",
                encoding="utf-8",
            )

            win_sha = "a" * 64
            mac_sha = "b" * 64
            man_sha = "c" * 64
            assets_json = root / "assets.json"
            assets_json.write_text(
                json.dumps(
                    {
                        "assets": [
                            {"name": "sharex-release.json", "digest": f"sha256:{man_sha}"},
                            {"name": "ShareX-Canary-0.7.0-windows-x64-setup.exe", "digest": f"sha256:{win_sha}"},
                            {"name": "ShareX-Canary-0.7.0-macos-arm64.dmg", "digest": f"sha256:{mac_sha}"},
                        ]
                    }
                ),
                encoding="utf-8",
            )

            body = MOD.build_release_body(
                version="0.7.0",
                changelog_path=missing_changelog,
                notes_from=notes_from,
                assets_json_path=assets_json,
            )
            self.assertIn("### Changelog\n\n* Generated note from draft", body)
            self.assertNotIn("old.bin", body)
            self.assertNotIn("getsharex.com/changelog", body)
            self.assertIn(f"| ShareX-Canary-0.7.0-macos-arm64.dmg | `{mac_sha.upper()}` |", body)
            self.assertIn(f"| ShareX-Canary-0.7.0-windows-x64-setup.exe | `{win_sha.upper()}` |", body)
            self.assertIn(f"| sharex-release.json | `{man_sha.upper()}` |", body)
            self.assertLess(
                body.index("ShareX-Canary-0.7.0-macos-arm64.dmg"),
                body.index("ShareX-Canary-0.7.0-windows-x64-setup.exe"),
            )
            self.assertLess(
                body.index("ShareX-Canary-0.7.0-windows-x64-setup.exe"),
                body.index("sharex-release.json"),
            )

    def test_assets_json_rejects_missing_digest_and_duplicates(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            missing_digest = root / "missing.json"
            missing_digest.write_text(json.dumps([{"name": "a.zip", "digest": ""}]), encoding="utf-8")
            self.assertEqual(MOD.main(["--assets-json", str(missing_digest)]), 1)

            dup = root / "dup.json"
            h = "a" * 64
            dup.write_text(
                json.dumps(
                    [
                        {"name": "a.zip", "digest": f"sha256:{h}"},
                        {"name": "a.zip", "digest": f"sha256:{h}"},
                    ]
                ),
                encoding="utf-8",
            )
            self.assertEqual(MOD.main(["--assets-json", str(dup)]), 1)


if __name__ == "__main__":
    unittest.main()
