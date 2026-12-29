#!/usr/bin/env python3
"""Estimate active Actions artifact storage before a release."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import subprocess
import sys

MIB = 1024 ** 2


def api(endpoint, *, paginate=False):
    flags = ["--paginate", "--slurp"] if paginate else []
    result = subprocess.run(
        ["gh", "api", *flags, endpoint], capture_output=True, text=True, timeout=30
    )
    if result.returncode:
        raise RuntimeError(f"{endpoint}: {result.stderr.strip()}")
    return json.loads(result.stdout)


def active_sizes(target):
    owner = target.split("/")[0]
    repos = {target.lower(): target}
    try:
        pages = api(f"orgs/{owner}/repos?type=private&per_page=100", paginate=True)
    except RuntimeError:
        if api(f"users/{owner}")["type"] != "User":
            raise
        print(f"{owner} is a personal account. Checking the target repository only.")
    else:
        for page in pages:
            for repo in page:
                if repo["private"] and not repo["archived"]:
                    repos.setdefault(repo["full_name"].lower(), repo["full_name"])

    def size(repo):
        pages = api(f"repos/{repo}/actions/artifacts?per_page=100", paginate=True)
        return sum(
            artifact["size_in_bytes"]
            for page in pages
            for artifact in page["artifacts"]
            if artifact["expired"] is False
        )

    names = sorted(repos.values(), key=str.lower)
    with ThreadPoolExecutor(max_workers=6) as pool:
        return dict(zip(names, pool.map(size, names)))


def check(target, warn, maximum):
    sizes = active_sizes(target)
    total = sum(sizes.values())
    print(f"Active Actions artifacts: {total / MIB:.2f} MiB")
    for repo, size in sizes.items():
        if size:
            print(f"  {repo}: {size / MIB:.2f} MiB")
    if total >= maximum * MIB:
        print(f"Error: active artifacts meet or exceed the {maximum} MiB limit.", file=sys.stderr)
        return 1
    if total >= warn * MIB:
        print(f"Warning: active artifacts meet or exceed {warn} MiB.", file=sys.stderr)
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo")
    parser.add_argument("warn", type=int)
    parser.add_argument("maximum", type=int)
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()
    if not 0 < args.warn <= args.maximum:
        parser.error("storage thresholds must satisfy 0 < warn <= max")
    try:
        return check(args.repo, args.warn, args.maximum)
    except (RuntimeError, OSError, ValueError, subprocess.TimeoutExpired) as exc:
        if args.dry_run:
            print(f"[dry-run] Actions storage could not be checked: {exc}", file=sys.stderr)
            return 0
        print(f"Error: Actions storage could not be checked: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
