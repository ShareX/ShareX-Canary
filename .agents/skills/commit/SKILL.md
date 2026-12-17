---
name: commit
description: Commit the current changes to the active branch using Conventional Commits 1.0.0 (`<type>[scope][!]: <description>`). Use when asked to commit or save work to git.
---

# Commit (Conventional Commits 1.0.0)

Commit the current changes to the branch that is already checked out, following [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/#specification). If text was passed to this command, use it as the basis for the message: $ARGUMENTS

## Steps

1. Run `git status`, `git diff HEAD`, and `git log -5 --oneline`.
2. If there is nothing to commit, say so and stop. If HEAD is detached or a merge or rebase is in progress, say so and stop.
3. If files are already staged, commit only those. Otherwise stage all changes by file name. Leave out secrets such as `.env` files and credentials, and tell the user about anything left out.
4. Format the commit message per Conventional Commits 1.0.0 below and run `git commit -m "<header>"` (plus `-m "<body>"` / `-m "<footer>"` when needed).
5. Report the short hash, the branch, and the commit header.

## Format

```text
<type>[optional scope][!]: <description>

[optional body]

[optional footer(s)]
```

### Header rules
- Keep the header on one line, <= 72 characters, imperative, with no trailing period and no emoji.
- `<type>` is a lowercase noun followed immediately by optional `(<scope>)`, optional `!`, a colon, and a single space.
- `<scope>` is an optional noun in parentheses describing the crate or area (e.g., `region`, `editor`, `uploaders`, `core`, `app`, `ui`, `l10n`, `ci`, `release`, `process`).
- `<description>` concisely describes what changed in plain words (`fix(uploaders): respect Retry-After header`, not `fix: update http.rs`).

### Allowed types

| Type | SemVer effect | When to use |
| --- | --- | --- |
| `feat` | `MINOR` | New user-facing feature or capability |
| `fix` | `PATCH` | Bug fix |
| `perf` | `PATCH` | Performance improvement |
| `refactor` | — | Code restructuring without behavior change |
| `docs` | — | Documentation only |
| `test` | — | Adding or updating tests |
| `build` | — | Build system, Cargo profiles, or dependencies |
| `ci` | — | CI/CD workflows and scripts |
| `chore` | — | Maintenance, tooling, or release bumps (`chore(release): vX.Y.Z`) |
| `style` | — | Formatting or lint-only cleanup |
| `revert` | — | Reverting a previous commit |

### Breaking changes (`MAJOR`)
- Indicate a breaking change with `!` right before `:` (`feat(api)!: remove legacy v1 config loader`) and/or an uppercase `BREAKING CHANGE: <description>` (or `BREAKING-CHANGE: <description>`) footer after a blank line.
- `BREAKING CHANGE` / `BREAKING-CHANGE` must always be uppercase.

### Body & footers
- Begin an optional body one blank line after the header; explain *why* when not obvious.
- Begin optional footers one blank line after the body (or header if no body).
- Use git-trailer format (`Token: value` or `Token #value`, using `-` instead of spaces in tokens except `BREAKING CHANGE`):
  - `Fixes: #123`
  - `Closes: #123`
  - `Refs: #123`
- Never add `Co-Authored-By` trailers or mention AI/models.

## Rules

- Do not create or switch branches.
- Do not push, amend, or rebase.
