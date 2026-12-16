# Legacy drift

`legacy/` is the C# Avalonia app that we match for parity. The repository does not track it: `scripts/legacy.rev` names
a commit of this repository that has it, and `scripts/fetch-legacy.sh` writes that commit's `legacy/` folder into the
checkout (git-ignored), fetching the commit first when a shallow or older clone lacks it. Run it once, and again after
`scripts/legacy.rev` changes. Without `legacy/`, the tests that
compare with the C# sources skip; CI fetches it on Linux and sets `SHAREX_REQUIRE_LEGACY`, so there they cannot skip.

When a newer C# app changes a legacy file we already matched, nothing used to say so. `docs/rust/legacy-fingerprints.json`
records, per FEATURES.md row, which legacy paths were compared and a fingerprint of them.

The fingerprint is the `git hash-object --stdin` of the sorted `git ls-tree -r <rev> -- <paths>` output (blob ids and
paths), so it is deterministic. `<rev>` is the commit in `scripts/legacy.rev`.

- `scripts/legacy-drift.sh check [--fail]`: one line per area, OK or DRIFT (changed file count and first paths; `hash
  unknown` when no commit of those paths has the recorded fingerprint). `--fail` exits 1 on any drift.
- `scripts/legacy-drift.sh record <id>`: after you re-compared an area, store the current fingerprint and today's date.
- `scripts/legacy-drift.sh add <id> "<name>" <legacy-path>...` adds an area; `list` prints them. Unknown ids only warn.

Rule: recording a fingerprint is part of marking a FEATURES.md row Done. After moving `scripts/legacy.rev`, run
`scripts/legacy-drift.sh check` and look at every DRIFT line.

## Moving to a newer C# app

`scripts/legacy.rev` is the last commit of `rust` that tracked `legacy/`. To take a newer C# app, the new commit has to
be in this repository with the C# app at `legacy/`, as before, and must stay reachable, or `fetch-legacy.sh` fails
for everyone and in CI. So keep it on one long-lived branch, `csharp-reference`, that is never deleted (it is not a
task branch; protect it): start it from that commit the first time, merge upstream ShareX into it, push it, and put the
merge commit in `scripts/legacy.rev`. Then run `scripts/fetch-legacy.sh` and `scripts/legacy-drift.sh check`, and
commit the pin and the fingerprints you re-recorded in one pull request.
