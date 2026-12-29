---
name: publish-release
description: Publish a requested ShareX release from ShareX-Canary: verify zero open GitHub issues and PRs (review, fix, and merge first), update the changelog with sharex-changelog, bump Cargo.toml version, tag vX.Y.Z, monitor CI, verify ShareX-Canary-named release assets and the release manifest, apply channel policy, and publish the changelog. Local builds or packaging do not authorize publishing.
---

# ShareX Publish Release

Use this skill only when explicitly asked to publish a ShareX release. Local builds or packaging requests do not authorize bumping versions, pushing tags, or publishing GitHub releases.

Release asset names follow `ShareX-Canary-<version>-<os>-<arch>` across Windows, macOS, and Linux, and the GitHub Release body embeds the ShareX Canary changelog directly from `CHANGELOG.md` above the SHA-256 checksum table (never linking to the C# changelog on `getsharex.com/changelog`). See [references/artifact-naming.md](references/artifact-naming.md) for the complete asset matrix and Windows PowerShell fallback.

> [!NOTE]
> `.github/workflows/build.yml` (`name: Release`) builds and packages Windows and Linux release assets on `v*` tags (matching `--workflow Release` by default) and creates the GitHub Release as a **draft**. macOS ARM64 builds run in the private companion repo `ShareX/macos-builder` (`.github/workflows/sharex-canary-macos.yml`, self-hosted `meepbook-macos` runner) and are transferred into the draft release with `scripts/upload-macos-release-assets.sh` before publishing so Windows, Linux, and macOS ship together. `.github/workflows/rust.yml` runs the PR/branch/nightly CI checks. For manual dispatch testing without publishing a GitHub release, run `build.yml` with `dry_run=true`.

## Overview

Run the release sequence in strict order. Write the changelog section (Step 2, using `../sharex-changelog/SKILL.md`) **before** passing `--assume-changelog-done` to `run-release-sequence.sh`; the script refuses to bump or tag until `CHANGELOG.md` contains the `vX.Y.Z` section.

Once known issues have been disclosed, one clear owner “ship it” authorizes preparation, version bump and tag, monitoring, macOS transfer, verification, publication, and moving `main`. Ask again only if a new defect or unexpected risk appears. Plan for Mike to approve the protected GitHub `windows-signing` environment about 20 minutes after the tag push.

0. **Step 0 — Zero open issues & zero open PRs gate (mandatory before releasing):**
   - Check all open GitHub issues (`gh issue list --repo ShareX/ShareX-Canary --state open`) and open pull requests (`gh pr list --repo ShareX/ShareX-Canary --state open`).
   - Review, fix, and merge (or close with explanation) every open issue and PR until the repository has **0 open issues and 0 open PRs** before drafting the changelog or cutting the release.
   - `run-release-sequence.sh` enforces this automatically before Step 1 and aborts with the list of remaining open issues/PRs if either count is non-zero (override with `--allow-open-issues-prs` only when explicitly instructed by the user).
1. **Step 1 — Maintenance & git safety:** Verify HEAD is not detached, checkout is on the release branch (`develop` by default), working tree is clean aside from an uncommitted `CHANGELOG.md` edit (refuses other dirty files unless `--auto-commit` is passed), fetch tags from `origin`, and fast-forward pull (`git pull --no-rebase --ff-only`).
2. **Step 2 — Changelog via `sharex-changelog` (`.agents/skills/sharex-changelog/SKILL.md`):**
   - Resolve the target release version (`Cargo.toml` `[workspace.package] version` + `--bump auto|x|y|z`, `--version X.Y.Z`, or `--no-bump`). Under [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/#specification), `--bump auto` infers `x` (major) on `!` or uppercase `BREAKING CHANGE:` / `BREAKING-CHANGE:`, `y` (minor) on `feat`, and `z` (patch) otherwise.
   - Follow `.agents/skills/sharex-changelog/SKILL.md` to draft and insert `## [ShareX X.Y.Z](https://github.com/<owner>/<repo>/releases/tag/vX.Y.Z) - YYYY-MM-DD` into root `CHANGELOG.md` (override with `--changelog-path`). Do **not** write ShareX Canary entries to `../sharex.github.io/changelog.md` (that is the C# ShareX changelog).
   - Step 3 stages and commits `CHANGELOG.md` alongside `Cargo.toml` and `Cargo.lock` so the tagged commit always contains the changelog that `.github/workflows/build.yml` embeds in the GitHub Release description.
   - `run-release-sequence.sh` checks `CHANGELOG.md` for `ShareX X.Y.Z` and aborts if missing (pass `--skip-changelog` only for an explicit bypass).
3. **Step 3 — Build pre-check, version bump, commit, and tag (`bump-version-commit-tag.sh`):**
   - Lock and print the exact commit after maintenance and before pre-checks. The local branch must match the fetched remote branch. Pass `--expected-sha <40-hex>` to require the reviewed commit. Even with `--skip-maintenance`, a live run refreshes the remote-tracking ref. Immediately before invoking the bump script, the sequence checks local HEAD and reads the remote ref again and aborts on drift.
   - A dry run checks the branch with read-only queries, falling back to its cached remote-tracking ref if offline.
   - Check active Actions artifact storage before pre-checks and tagging. The check totals non-expired artifacts in visible, non-archived private organization repositories and the target repo. For a personal owner it checks the target repo. It prints MiB by repo and warns at 350 MiB or aborts at 450 MiB by default, leaving headroom against a 500 MB private Actions tier. This is an artifact estimate and GitHub billing can include other usage.
   - Use `--storage-warn-mb` and `--storage-max-mb` to set the thresholds in MiB, or `--skip-storage-check` to opt out. A live run stops if usage cannot be read. In `--dry-run` an unavailable query is reported without writes.
   - Run pre-checks (`cargo test --workspace --lib --tests --bins --locked --profile ci` and `cargo check --release -p sharex -p sharex-launcher -p sharex-trigger -p sharexcli -p sharex-native-messaging-host --locked` and `python3 scripts/third-party-notices.py --check`, which checks the notices can be written, skip with `--skip-precheck`).
   - For UI, hotkey, or tray changes, dispatch one Windows portable build from the target commit with `build.yml`, `platforms=windows` and `dry_run=true`. Download and smoke-test the portable build on `SHAREX-NB1` through the authorized Windows host connection. OpenBot's `user_computer` is a relay to a separately shared host, so a Linux shell command does not run on that Windows desktop.
   - For a live portable or setup upgrade, ask the old ShareX Canary app to exit and wait about five seconds. If it is still running, force-stop only the processes whose executable paths exactly match the old Canary app or launcher. Verify those processes have exited before starting the new binary. The C# ShareX executable can have the same name, so match the full path every time.
   - Update `[workspace.package] version = "X.Y.Z"` in root `Cargo.toml` and sync `Cargo.lock`.
   - Verify `vX.Y.Z` does not already exist locally or on the push remote.
   - Commit `Cargo.toml`, `Cargo.lock`, and `CHANGELOG.md` with `chore(release): vX.Y.Z` (validated against Conventional Commits 1.0.0), push the branch, and create + push annotated tag `vX.Y.Z`.
4. **Step 4 — Monitor tag workflow (`--monitor`) and draft-stage macOS ARM64 handoff:**
   - Locate the tag-triggered run for `vX.Y.Z` and poll every 120 seconds (`--monitor-interval`) until completion. `build.yml` publishes Windows + Linux assets and `sharex-release.json` to a **draft** release (`draft: true`).
   - The monitor detects a job stuck before checkout for over 10 minutes when a sibling from the same job family and runner labels cleared startup in under 2 minutes. It cancels the workflow run, waits for cancellation to complete, then reruns only the wedged job or reruns failed jobs if the cancellation interrupted another running job. Each matrix job gets at most two automatic wedge retries.
   - Dispatch `sharex-canary-macos.yml` in `ShareX/macos-builder` with the exact 40-hex tag commit `sha`, `version=X.Y.Z`, and matching `profile` (`release-fast` for `0.*`/prerelease, `release` for stable `1.0+`).
   - Once the private `meepbook` run completes and stages `staging-sharex-canary-X.Y.Z-run-<RUN_ID>`, transfer the verified macOS `.dmg` and `.zip` into the draft release, merge `macos-arm64-app` into `sharex-release.json`, and rebuild the release body's SHA-256 table across all assets:
     ```bash
     ./scripts/upload-macos-release-assets.sh --tag vX.Y.Z --run-id <RUN_ID>
     ```
   - With `--run-id`, the transfer downloads assets from the companion draft staging release through the Releases API.
5. **Step 5 — Failure recovery:**
   - On workflow failure, `run-release-sequence.sh` downloads the first failing job's log to `release-run-<run-id>-job-<job-id>.log`.
   - Fix the root cause in code or workflow, commit and push the fix, and retry with the **next patch version** (`--bump z`). Never reuse a failed tag.
6. **Step 6 — Verify release assets, the manifest & release body:**
   - Wait for GitHub release `vX.Y.Z` (`--release-wait 30` minutes).
   - Verify all expected `ShareX-Canary-X.Y.Z-*` assets for the requested target set (`--assets all|windows|windows-x64|linux|macos`, default `all`). Never publish before the macOS ARM64 `.dmg` and `.zip` have been transferred into the draft release.
   - Verify the release manifest `sharex-release.json` is on the release and includes `macos-arm64-app`: it is the one file the updater reads before it installs anything, so a release of `ShareX/ShareX-Canary` without it cannot be installed.
   - Ensure the release body embeds the inline changelog from `CHANGELOG.md` (matching `v0.4.1`) followed by `### Checksums (SHA-256)` and the sorted `| File | SHA256 |` table covering Windows, Linux, macOS, and `sharex-release.json`, and never links to `https://getsharex.com/changelog`.
7. **Step 7 — Apply release channel policy:**
   - **Channel policy (default):**
     - `ShareX/ShareX-Canary` → **Release / latest** for a stable tag `vX.Y.Z` (`--prerelease=false --latest`), so the people on the Release channel get the update
     - A tag that names a pre-release (`vX.Y.Z-rc1`, `vX.Y.Z-alpha2`, `vX.Y.Z-beta1`) → **Pre-release** on every repository (`--prerelease --latest=false`)
     - `ShareX/ShareX` → **Release / latest** (`--prerelease=false --latest`)
     - Override with `--set-prerelease` or `--no-prerelease`. Publishes draft releases (`--draft=false`) unless `--keep-draft` is passed, and verifies latest via `gh api repos/<owner>/<repo>/releases/latest`.
   - **External changelog repo (only if `--changelog-path` points outside this repo):** commits and pushes the external changelog file (skip with `--no-changelog-push`). For the default in-repo `CHANGELOG.md`, it was already committed and pushed in Step 3.
8. **Step 8 — Move `main` up to the release:**
   - `main` holds the latest stable release of `ShareX/ShareX-Canary`; `develop` holds the work after it. Never delete `main`.
   - Once a stable release is published, the script fast-forwards `main` to the commit of the tag (not to the tip of `develop`). It skips pre-releases, `--keep-draft` and other repositories.
   - If `main` has commits that are not in the release, the script leaves it alone and exits with an error. The release itself is already published by then: do not retry it. Merge `main` into `develop` for the next release, and never force-push.
   - A release published by hand (a kept draft or the GitHub website) does not run this step. Run `git fetch --tags origin`, then `git push origin "vX.Y.Z^{commit}:refs/heads/main"`.

## Primary Command

From the `ShareX-Canary` repository root, after writing the `sharex-changelog` entry in `CHANGELOG.md`:

```bash
./.agents/skills/publish-release/scripts/run-release-sequence.sh \
  --assume-changelog-done \
  --monitor \
  --bump auto \
  --yes
```

Interactive run (prints commit range for `sharex-changelog`, waits for `done`, then prompts if needed):

```bash
./.agents/skills/publish-release/scripts/run-release-sequence.sh --monitor
```

Dry-run preview (makes no edits, commits, tags, or GitHub/changelog pushes):

```bash
./.agents/skills/publish-release/scripts/run-release-sequence.sh \
  --skip-maintenance \
  --skip-changelog \
  --skip-precheck \
  --bump y \
  --dry-run \
  --yes
```

Target a specific workflow and asset subset (e.g. Windows x64 first release):

```bash
./.agents/skills/publish-release/scripts/run-release-sequence.sh \
  --assume-changelog-done \
  --monitor \
  --workflow "Release" \
  --assets windows-x64 \
  --bump z \
  --yes
```

## Useful Flags

- `--bump <auto|x|y|z|major|minor|patch>` / `--version <X.Y.Z>` / `--no-bump`: choose how the release version is determined from root `Cargo.toml` (`auto` infers SemVer bump from Conventional Commits since the last `v*` tag).
- `--branch <name>`: required branch name (default: `develop`).
- `--repo <owner/name>` / `--push-remote <name>`: override GitHub target repo (resolved from `origin` URL by default, supporting `git@github-<alias>:Owner/Repo.git`) and git push remote (`origin`).
- `--assume-changelog-done` / `--skip-changelog` / `--changelog-path <path>` / `--no-changelog-push`: control `sharex-changelog` verification (default `CHANGELOG.md`) and optional external changelog repo publishing.
- `--allow-open-issues-prs`: bypass the Step 0 zero open issues / zero open PRs gate (use only when explicitly authorized by the user).
- `--skip-maintenance` / `--auto-commit`: skip git pull/fetch prep, or auto-commit pending tree changes before pulling.
- `--skip-precheck`: skip `cargo test` and `cargo check --release` before bumping.
- `--monitor` / `--monitor-interval <sec>` / `--release-wait <min>` / `--workflow <name>`: control tag-workflow polling and release wait timeout.
- `--assets <all|windows|windows-x64|linux|macos>`: select which `ShareX/ShareX` asset matrix to require.
- `--set-prerelease` / `--no-prerelease` / `--keep-draft`: override channel policy or leave the release as a draft.
- `--no-tag` / `--no-push` / `--allow-empty` / `--dry-run` / `--yes`: partial or preview execution.

## Guardrails

- Never run `publish-release` unless the user explicitly asked to publish a release.
- Never start a release while open issues or open PRs remain on `ShareX/ShareX-Canary`; review, fix, and merge/close them first to reach 0 open issues and 0 open PRs (unless the user explicitly approves `--allow-open-issues-prs`).
- Never link ShareX Canary releases to `https://getsharex.com/changelog` or push Canary entries to `../sharex.github.io/changelog.md`; embed the Canary changelog inline from `CHANGELOG.md`.
- Never rewrite existing maintainer lines in `CHANGELOG.md` (`sharex-changelog` rule).
- Never modify dependency versions in `Cargo.toml` — `bump-version-commit-tag.sh` updates only `[workspace.package] version`.
- Never use bare `gh repo view` without `--repo` to infer the target repository; `resolve-github-repo.sh` resolves from the `origin` remote URL first.
- Never publish a release of `ShareX/ShareX-Canary` without `sharex-release.json` on it: the updater requires it.
- Abort on detached HEAD, non-`X.Y.Z` versions, or existing local/remote `vX.Y.Z` tags.
- Report the final version, commit hash, branch/tag push status, workflow run URL, release URL, verified asset count, release channel, changelog push status, and whether `main` moved.

## Known Foot-Guns

- **Workspace version in `Cargo.toml`:** `crates/sharex/Cargo.toml` and `crates/sharex-app/Cargo.toml` use `version.workspace = true`, so `env!("CARGO_PKG_VERSION")` across `sharex` and `sharex-app` (`update_check::CURRENT_VERSION`) comes from `[workspace.package] version` in root `Cargo.toml`. Always sync `Cargo.lock` after bumping so `--locked` CI builds pass.
- **`update_check.rs` checks `ShareX/ShareX-Canary` releases:** A stable tag `vX.Y.Z` of `ShareX/ShareX-Canary` is published as a stable release and as the latest one (`--prerelease=false --latest`), so the app of the stable channel finds it. Only a tag that names a pre-release (`vX.Y.Z-rc1`, `vX.Y.Z-alpha2`, `vX.Y.Z-beta1`) is a pre-release, and the app leaves the pre-releases alone unless it is asked for them. Pass `--set-prerelease` or `--no-prerelease` to settle the channel by hand.
- **Uncommitted `CHANGELOG.md` before Step 1:** `run-release-sequence.sh` allows `CHANGELOG.md` to be the only modified file during Step 1 maintenance and stages it alongside `Cargo.toml` and `Cargo.lock` in Step 3 so the release tag includes it. Any other dirty file still aborts Step 1 unless `--auto-commit` is passed.
