from collections import Counter
from datetime import datetime, timezone
import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "monitor", Path(__file__).with_name("monitor-release-run.py")
)
monitor = importlib.util.module_from_spec(spec)
spec.loader.exec_module(monitor)

START = "2026-01-01T00:00:00Z"
QUICK = "2026-01-01T00:01:59Z"
NOW = datetime(2026, 1, 1, 0, 10, 1, tzinfo=timezone.utc)


def jobs():
    return [
        {"id": 1, "name": "Windows package (x64)", "labels": ["windows-latest"],
         "status": "in_progress", "started_at": START,
         "steps": [{"name": "Set up job", "status": "completed", "conclusion": "success"},
                   {"name": "Run actions/checkout@abc", "status": "completed",
                    "conclusion": "success", "completed_at": QUICK},
                   {"name": "Package", "status": "in_progress"}]},
        {"id": 2, "name": "Windows package (arm64)", "labels": ["windows-latest"],
         "status": "in_progress", "started_at": START,
         "steps": [{"name": "Set up job", "status": "completed"},
                   {"name": "Run actions/checkout@abc", "status": "in_progress"}]},
    ]


class MonitorTests(unittest.TestCase):
    def test_checkout_startup_and_runner_label_match(self):
        rows = jobs()
        wedged = rows[1]
        for steps in (wedged["steps"], [], [{"name": "Set up job", "status": "in_progress"}]):
            wedged["steps"] = steps
            self.assertEqual(monitor.find_wedge(rows, Counter(), NOW), wedged)
        wedged["labels"] = ["windows-11-arm"]
        self.assertIsNone(monitor.find_wedge(rows, Counter(), NOW))
        wedged.update(labels=["windows-latest"], name="Windows (arm64)")
        self.assertIsNone(monitor.find_wedge(rows, Counter(), NOW))

    def test_slow_compile_waiting_approval_and_retry_cap(self):
        rows = jobs()
        wedged = rows[1]
        self.assertIsNone(monitor.find_wedge(rows, Counter({wedged["name"]: 2}), NOW))
        self.assertIsNotNone(monitor.find_wedge(rows, Counter({wedged["name"]: 1}), NOW))
        self.assertIsNone(monitor.find_wedge(rows, Counter(), NOW.replace(second=0)))
        wedged["status"] = "waiting"
        self.assertIsNone(monitor.find_wedge(rows, Counter(), NOW))
        wedged["status"] = "in_progress"
        wedged["steps"][-1]["status"] = "completed"
        self.assertIsNone(monitor.find_wedge(rows, Counter(), NOW))

    def test_finished_fast_sibling_and_attempt_history(self):
        rows = jobs()
        rows[0].update(status="completed", conclusion="success", steps=[], completed_at=QUICK)
        earlier = dict(rows[1], id=0, status="completed", conclusion="cancelled")
        self.assertEqual(monitor.find_wedge(monitor.latest_jobs([*rows, earlier]), Counter(), NOW), rows[1])
        rows[0]["completed_at"] = "2026-01-01T00:02:00Z"
        self.assertIsNone(monitor.find_wedge(rows, Counter(), NOW))

    def test_cancel_then_retry_only_wedge_or_interrupted_jobs(self):
        original = jobs()
        wedged = original[1]
        for conclusion, runner, expected in (
            ("success", "GitHub Actions 1", "--job"),
            ("cancelled", "GitHub Actions 1", "--failed"),
            ("cancelled", None, "--failed"),  # Queued sibling cancelled before it acquired a runner.
        ):
            with self.subTest(conclusion=conclusion, runner=runner), patch.object(monitor, "gh") as gh, patch.object(
                monitor, "wait_for_state", side_effect=[
                    {"status": "completed", "conclusion": "cancelled"}, {"attempt": 2},
                ]
            ) as wait, patch.object(monitor, "job_rows", return_value=[
                dict(original[0], status="completed", conclusion=conclusion, runner_name=runner),
                dict(wedged, status="completed", conclusion="cancelled"),
            ]), patch("builtins.print"):
                self.assertEqual(monitor.recover_wedge("12", "org/repo", {"attempt": 1}, wedged),
                                 {"attempt": 2})
                self.assertEqual(gh.call_args_list[0].args, ("run", "cancel", "12", "--repo", "org/repo"))
                self.assertIn(expected, gh.call_args_list[1].args)
                self.assertFalse(wait.call_args_list[0].args[2]({"status": "in_progress"}))
                self.assertTrue(wait.call_args_list[0].args[2]({"status": "completed"}))
                self.assertFalse(wait.call_args_list[1].args[2]({"attempt": 1}))
                self.assertTrue(wait.call_args_list[1].args[2]({"attempt": 2}))

    def test_macos_outage_excludes_step_failures_other_platforms_and_manual_cancel(self):
        state = {"conclusion": "failure"}
        mac = {"name": "macOS (arm64)", "labels": ["macos-latest"],
               "status": "completed", "conclusion": "startup_failure", "steps": []}
        self.assertTrue(monitor.macos_runner_outage(state, [mac]))
        self.assertFalse(monitor.macos_runner_outage({"conclusion": "cancelled"}, [mac]))
        self.assertFalse(monitor.macos_runner_outage(state, [
            mac, dict(mac, name="Linux (x64)", labels=["ubuntu-24.04"]),
        ]))
        mac["steps"] = [{"name": "Package ShareX.app", "started_at": START, "conclusion": "failure"}]
        self.assertFalse(monitor.macos_runner_outage(state, [mac]))

    def test_macos_retry_waits_for_next_attempt_and_respects_cap(self):
        failed = {"status": "completed", "conclusion": "failure", "url": "url", "attempt": 1}
        second_failure = dict(failed, attempt=2)
        success = dict(failed, conclusion="success", attempt=3)
        for cap, expected, attempts in ((1, 1, 1), (0, 0, 2)):
            with self.subTest(cap=cap), patch.object(monitor, "run_state", return_value=failed), patch.object(
                monitor, "job_rows", return_value=[]
            ), patch.object(monitor, "macos_runner_outage", return_value=True), patch.object(
                monitor, "retry_macos", side_effect=[second_failure, success]
            ) as retry, patch("builtins.print"):
                self.assertEqual(monitor.monitor("12", "org/repo", 10, 60, cap), expected)
                self.assertEqual(retry.call_count, attempts)
