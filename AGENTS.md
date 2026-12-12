# AGENTS.md

- Never force-push `rust`.
- Commit your changes automatically when a task is done; don't wait to be asked. Keep each commit to one logical
  change.
- After committing, push the task branch, open a pull request against `rust` in `ShareX/ShareX-Rust` (not the
  `upstream` remote), and merge it yourself with a merge commit (no squash or rebase).
- When a task is complete, update the debug build with an incremental `cargo build` (no `cargo clean`) so
  `target\debug\sharex.exe` is always up to date. If that `sharex.exe` is running, stop it first so the build can
  replace the file. Match the process by its path, never by name alone: the C# ShareX also runs as `ShareX.exe` and
  must be left alone.
- Commit messages follow [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/#specification):
  `<type>[optional scope][!]: <description>`, for example `feat(region): add layer-shell overlay surface` or
  `fix(uploaders): respect Retry-After header`. Put issue references in footers (`Fixes: #123`, `Refs: #123`), not in
  the header.
