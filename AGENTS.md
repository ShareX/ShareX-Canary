# AGENTS.md

- Never force-push `rust`.
- Commit your changes automatically when a task is done; don't wait to be asked. Keep each commit to one logical
  change.
- After committing, push the task branch, open a pull request against `rust` in `ShareX/ShareX-Rust` (not the
  `upstream` remote), and merge it yourself with a merge commit (no squash or rebase).
- Commit messages follow [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/#specification):
  `<type>[optional scope][!]: <description>`, for example `feat(region): add layer-shell overlay surface` or
  `fix(uploaders): respect Retry-After header`. Put issue references in footers (`Fixes: #123`, `Refs: #123`), not in
  the header.
