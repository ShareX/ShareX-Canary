#!/usr/bin/env python3
"""Monitor a tag workflow and recover runner startup wedges."""
import argparse
from collections import Counter
from datetime import datetime, timezone
import json
from pathlib import Path
import re
import subprocess
import sys
import time

FAST_START_SECONDS = 120
STUCK_START_SECONDS = 600
MAX_JOB_RETRIES = 2
TRANSITION_TIMEOUT = 300


def gh(*args):
    return subprocess.run(
        ["gh", *args], text=True, stdout=subprocess.PIPE, check=True, timeout=60
    ).stdout


def timestamp(value):
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def latest_jobs(jobs):
    """Keep the newest attempt of each matrix job, including siblings reused by a rerun."""
    by_name = {}
    for job in sorted(jobs, key=lambda job: job["id"]):
        by_name[job["name"]] = job
    return list(by_name.values())


def runner_family(job):
    match = re.fullmatch(r"(.+?) \([^)]+\)", job["name"])
    labels = tuple(sorted(job.get("labels") or []))
    return (match[1], labels) if match and labels else None


def checkout_step(job):
    return next(
        (step for step in job.get("steps") or []
         if re.match(r"^(?:Run )?actions/checkout(?:@|$)", step["name"], re.I)),
        None,
    )


def fast_start(job):
    checkout = checkout_step(job) or {}
    completed = None
    if checkout.get("conclusion") == "success":
        completed = checkout.get("completed_at")
    if not completed and job.get("conclusion") == "success":
        completed = job.get("completed_at")
    start = job.get("started_at")
    return bool(start and completed and
                0 <= (timestamp(completed) - timestamp(start)).total_seconds() < FAST_START_SECONDS)


def still_starting(job):
    if job["status"] != "in_progress" or not job.get("started_at"):
        return False
    checkout = checkout_step(job)
    if checkout and checkout["status"] == "completed":
        return False
    return all(
        step["name"] == "Set up job" or step is checkout or
        step["status"] not in {"in_progress", "completed"}
        for step in job.get("steps") or []
    )


def find_wedge(jobs, retries, now):
    for job in jobs:
        family = runner_family(job)
        if not family or retries[job["name"]] >= MAX_JOB_RETRIES or not still_starting(job):
            continue
        if (now - timestamp(job["started_at"])).total_seconds() <= STUCK_START_SECONDS:
            continue
        if any(sibling is not job and runner_family(sibling) == family and fast_start(sibling)
               for sibling in jobs):
            return job
    return None


def rerun_args(run_id, repo, wedged, interrupted):
    # Rerunning one job also restores its downstream dependencies. Other interrupted jobs need --failed.
    if interrupted:
        return ("run", "rerun", run_id, "--failed", "--repo", repo)
    return ("run", "rerun", "--job", str(wedged["id"]), "--repo", repo)


def job_rows(repo, run_id):
    endpoint = f"repos/{repo}/actions/runs/{run_id}/jobs?per_page=100&filter=all"
    pages = json.loads(gh("api", "--paginate", "--slurp", endpoint))
    return latest_jobs([job for page in pages for job in page["jobs"]])


def run_state(run_id, repo):
    return json.loads(gh("run", "view", run_id, "--repo", repo, "--json",
                         "status,conclusion,url,attempt"))


def wait_for_state(run_id, repo, condition):
    deadline = time.monotonic() + TRANSITION_TIMEOUT
    while time.monotonic() < deadline:
        state = run_state(run_id, repo)
        if condition(state):
            return state
        time.sleep(5)
    raise RuntimeError(f"Run {run_id} did not change state within {TRANSITION_TIMEOUT}s.")


def recover_wedge(run_id, repo, state, wedged, jobs):
    active_ids = {job["id"] for job in jobs
                  if job["id"] != wedged["id"] and job["status"] == "in_progress"}
    print(f"Cancelling run {run_id}: {wedged['name']} is stuck before checkout completed.")
    gh("run", "cancel", run_id, "--repo", repo)
    completed = wait_for_state(run_id, repo, lambda run: run["status"] == "completed")
    if completed["conclusion"] != "cancelled":
        # The workflow may have finished while the cancellation was being requested.
        return completed
    jobs = job_rows(repo, run_id)
    interrupted = any(
        job["id"] != wedged["id"] and job.get("conclusion") == "cancelled"
        and (job["id"] in active_ids or job.get("runner_name"))
        for job in jobs
    )
    retry_target = "failed jobs" if interrupted else wedged["name"]
    print(f"Retrying {retry_target}.")
    gh(*rerun_args(run_id, repo, wedged, interrupted))
    return wait_for_state(run_id, repo, lambda run: run["attempt"] > state["attempt"])


def macos_runner_outage(state, jobs):
    if state["conclusion"] == "cancelled":
        return False
    failed = [
        job for job in jobs
        if job["status"] == "completed" and job.get("conclusion") not in {"success", "skipped", "neutral"}
    ]
    return bool(failed) and all(
        job["name"].startswith("macOS (")
        and "macos-latest" in (job.get("labels") or [])
        and job["conclusion"] in {"failure", "cancelled", "startup_failure", "timed_out"}
        and not any(
            step.get("conclusion") == "failure" or (
                step.get("started_at") and step["name"] != "Set up job"
            )
            for step in job.get("steps") or []
        )
        for job in failed
    )


def retry_macos(run_id, repo, state, backoff):
    print(f"Hosted macOS runner startup failed. Retrying failed jobs in {backoff}s.")
    time.sleep(backoff)
    # A maintainer might already have restarted the run during backoff.
    current = run_state(run_id, repo)
    if current["attempt"] > state["attempt"] or current["status"] != "completed":
        return current
    gh("run", "rerun", run_id, "--failed", "--repo", repo)
    return wait_for_state(run_id, repo, lambda run: run["attempt"] > state["attempt"])


def report_failure(run_id, repo, jobs):
    for job in jobs:
        if job.get("conclusion") in {"failure", "timed_out", "startup_failure"}:
            log = Path(f"release-run-{run_id}-job-{job['id']}.log")
            try:
                log.write_text(gh("run", "view", run_id, "--repo", repo,
                                  "--job", str(job["id"]), "--log"), encoding="utf-8")
            except (OSError, subprocess.SubprocessError):
                print(f"Could not save job log for {job['name']}.", file=sys.stderr)
            else:
                print(f"First failing job: {job['name']}. Saved log to {log}.", file=sys.stderr)
            break
    return 1


def monitor(run_id, repo, interval, macos_backoff=60, max_macos_retries=0):
    retries = Counter()
    macos_retries = 0
    state = run_state(run_id, repo)
    while True:
        print(f"Run {run_id}: {state['status']} ({state['conclusion'] or 'pending'}) {state['url']}")
        if state["status"] == "completed" and state["conclusion"] == "success":
            print("Release workflow succeeded.")
            return 0

        jobs = job_rows(repo, run_id)
        if state["status"] == "completed":
            if macos_runner_outage(state, jobs):
                if not max_macos_retries or macos_retries < max_macos_retries:
                    macos_retries += 1
                    state = retry_macos(run_id, repo, state, macos_backoff)
                    continue
                print(f"Reached the macOS runner retry limit ({max_macos_retries}).", file=sys.stderr)
            return report_failure(run_id, repo, jobs)

        wedged = find_wedge(jobs, retries, datetime.now(timezone.utc))
        if wedged:
            retries[wedged["name"]] += 1
            state = recover_wedge(run_id, repo, state, wedged, jobs)
            continue
        time.sleep(interval)
        state = run_state(run_id, repo)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    parser.add_argument("repo")
    parser.add_argument("interval", type=int)
    parser.add_argument("--macos-retry-backoff", type=int, default=60)
    parser.add_argument("--max-macos-retries", type=int, default=0)
    args = parser.parse_args()
    try:
        return monitor(args.run_id, args.repo, args.interval, args.macos_retry_backoff,
                       args.max_macos_retries)
    except (RuntimeError, OSError, subprocess.SubprocessError) as exc:
        print(f"Error monitoring release run: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
