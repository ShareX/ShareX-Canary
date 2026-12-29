import os
from pathlib import Path
import subprocess
import tempfile
import unittest

HELPER = Path(__file__).resolve().parents[1] / (
    ".agents/skills/publish-release/scripts/lock-release-target.sh"
)


class ReleaseTargetTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.remote = self.root / "remote.git"
        self.env = {
            key: value for key, value in os.environ.items()
            if key not in ("GH_CONFIG_DIR", "GIT_CONFIG_COUNT", "GIT_CONFIG_PARAMETERS")
        }
        self.git("init", "--bare", str(self.remote))
        self.git("init", "-b", "develop")
        self.git("remote", "add", "origin", str(self.remote))
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.com",
                 "commit", "--allow-empty", "-m", "base")
        self.base = self.git("rev-parse", "HEAD").strip()
        self.git("push", "origin", "develop")

    def git(self, *args):
        return subprocess.run(
            ["git", *args], cwd=self.root, env=self.env, capture_output=True, text=True, check=True
        ).stdout

    def call(self, fn, *args):
        return subprocess.run(
            ["bash", "-c", 'source "$1"; shift; "$@"', "test", str(HELPER), fn, *args],
            cwd=self.root, env=self.env, capture_output=True, text=True,
        )

    def test_auto_commit_rejected_before_any_git_changes(self):
        result = subprocess.run(
            ["bash", str(HELPER.with_name("run-release-sequence.sh")), "--auto-commit"],
            cwd=self.root, env=self.env, capture_output=True, text=True,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("--auto-commit is incompatible", result.stderr)
        self.assertEqual(self.git("rev-parse", "HEAD").strip(), self.base)

    def test_lock_matches_tracking_and_expected_sha(self):
        result = self.call("lock_release_target", "origin", "develop", self.base.upper(), "0")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), self.base)
        result = self.call("lock_release_target", "origin", "develop", "a" * 40, "0")
        self.assertIn("does not match --expected-sha", result.stderr)
        self.assertNotEqual(result.returncode, 0)

    def test_remote_drift_is_detected_without_updating_tracking(self):
        self.assertEqual(self.call("verify_release_target", "origin", "develop", self.base, "0").returncode, 0)
        new = self.git("--git-dir", str(self.remote), "-c", "user.name=Test", "-c", "user.email=test@example.com",
                       "commit-tree", f"{self.base}^{{tree}}", "-p", self.base, "-m", "remote update").strip()
        self.git("--git-dir", str(self.remote), "update-ref", "refs/heads/develop", new)
        result = self.call("verify_release_target", "origin", "develop", self.base, "0")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("target drifted", result.stderr)
        self.assertEqual(self.git("rev-parse", "origin/develop").strip(), self.base)
        self.git("fetch", "origin", "develop")
        result = self.call("lock_release_target", "origin", "develop", "", "0")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("does not match origin/develop", result.stderr)

    def test_offline_fallback_is_preview_only(self):
        self.git("remote", "set-url", "origin", str(self.root / "missing"))
        result = self.call("lock_release_target", "origin", "develop", "", "1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Using cached", result.stderr)
        self.assertNotEqual(self.call("verify_release_target", "origin", "develop", self.base, "0").returncode, 0)
