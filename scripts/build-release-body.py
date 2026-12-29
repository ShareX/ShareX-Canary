#!/usr/bin/env python3
"""Builds RELEASE_BODY.md for a ShareX-Canary GitHub Release with inline changelog notes and SHA-256 checksums.

    python3 scripts/build-release-body.py \
        --dir Output \
        --version 0.5.2 \
        --tag v0.5.2 \
        --changelog CHANGELOG.md \
        --out RELEASE_BODY.md

ShareX-Canary publishes its own changelog inline in each GitHub Release description (like v0.4.1), never linking to
the C# ShareX changelog on getsharex.com. Curated release notes come from the matching version section in CHANGELOG.md;
when a tag is pushed without a matching CHANGELOG.md section, optional fallback notes (for example from GitHub's
generate-notes API) are embedded instead.
"""

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path


CHECKSUM_HEADER = "### Checksums (SHA-256)\n\n| File | SHA256 |\n| --- | --- |"


MACOS_AD_HOC_NOTE = (
    "> **macOS:** The app is ad-hoc signed. It has no Apple Developer ID signature or notarization."
)


def normalize_version(version: str) -> str:
    v = version.strip()
    if v.startswith("v") and len(v) > 1 and v[1].isdigit():
        return v[1:]
    return v


def heading_matches_version(line: str, version: str) -> bool:
    """Return True if a level-2 markdown heading (`## ...`) is for the exact version."""
    m = re.match(r"^##\s+(.*)$", line.strip())
    if not m:
        return False
    title = m.group(1).strip()
    ver = normalize_version(version)
    if not ver:
        return False
    escaped = re.escape(ver)
    # Heading match: `ShareX 0.5.1`, `[ShareX 0.5.1](...)`, `[v0.5.1](...)`, `v0.5.1`, `0.5.1`
    pattern = re.compile(
        rf"^(?:\[)?(?:ShareX\s+)?v?{escaped}(?:\])?(?=$|[\s(\-\u2013\u2014:])",
        re.IGNORECASE,
    )
    return bool(pattern.match(title))


def extract_changelog_section(changelog_text: str, version: str) -> str:
    """Extract the body of the matching `## ...` release section from CHANGELOG.md."""
    lines = changelog_text.splitlines()
    collecting = False
    collected: list[str] = []

    for line in lines:
        if re.match(r"^##\s+", line):
            if collecting:
                break
            if heading_matches_version(line, version):
                collecting = True
                continue
        elif collecting:
            collected.append(line)

    return "\n".join(collected).strip()


def format_notes_block(notes: str, from_generated: bool = False) -> str:
    """Normalize changelog or generated-notes markdown so it sits cleanly above the checksums table."""
    text = notes.strip()
    if not text:
        return ""

    if from_generated:
        # GitHub's generate-notes API starts with `## What's Changed`; align its heading level with `### Checksums`.
        text = re.sub(r"^##\s+What's Changed\b", "### Changelog", text, count=1)

    first_line = text.splitlines()[0].lstrip()
    if first_line.startswith(("#", ">")):
        return text

    return f"### Changelog\n\n{text}"


def digest_of(path: Path) -> str:
    hasher = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            hasher.update(chunk)
    return hasher.hexdigest().upper()


def build_checksums_from_dir(asset_dir: Path) -> str:
    rows: list[str] = []
    if asset_dir.is_dir():
        files = sorted(
            (p for p in asset_dir.iterdir() if p.is_file() and not p.name.endswith(".sha256")),
            key=lambda p: p.name.encode("utf-8"),
        )
        for path in files:
            rows.append(f"| {path.name} | `{digest_of(path)}` |")

    if rows:
        return CHECKSUM_HEADER + "\n" + "\n".join(rows)
    return CHECKSUM_HEADER


def build_checksums_from_assets_json(assets_path: Path) -> str:
    """Build the sorted SHA-256 checksum table from GitHub release assets JSON."""
    raw = json.loads(assets_path.read_text(encoding="utf-8"))
    if isinstance(raw, dict):
        assets = raw.get("assets")
    else:
        assets = raw
    if not isinstance(assets, list):
        raise ValueError(f"{assets_path}: expected a JSON array of assets or an object with 'assets'")

    entries: dict[str, str] = {}
    for asset in assets:
        if not isinstance(asset, dict):
            raise ValueError(f"{assets_path}: asset entry must be a JSON object")
        name = asset.get("name")
        digest = asset.get("digest") or ""
        if not isinstance(name, str) or not name:
            raise ValueError(f"{assets_path}: asset missing valid 'name'")
        if name in entries:
            raise ValueError(f"{assets_path}: duplicate asset name {name!r}")
        if not isinstance(digest, str) or not re.fullmatch(r"sha256:[0-9a-fA-F]{64}", digest):
            raise ValueError(f"{assets_path}: asset {name!r} missing valid sha256 digest (got {digest!r})")
        entries[name] = digest.split(":", 1)[1].upper()

    rows = [
        f"| {name} | `{entries[name]}` |"
        for name in sorted(entries, key=lambda item: item.encode("utf-8"))
    ]
    if rows:
        return CHECKSUM_HEADER + "\n" + "\n".join(rows)
    return CHECKSUM_HEADER


def extract_notes_from_body(body_text: str) -> str:
    """Extract release notes above the SHA-256 checksums table from an existing release body."""
    lines = body_text.splitlines()
    kept: list[str] = []
    for line in lines:
        stripped = line.strip()
        if re.match(r"^###\s+Checksums\b", stripped, re.IGNORECASE):
            break
        if re.match(r"^\|\s*File\s*\|\s*SHA256\s*\|$", stripped, re.IGNORECASE):
            break
        if "getsharex.com/changelog" in stripped:
            continue
        kept.append(line)
    return "\n".join(kept).strip()


def extract_checksum_rows_from_body(body_text: str) -> str:
    """Extract existing `| File | SHA256 |` markdown rows from an existing GitHub release body."""
    lines = body_text.splitlines()
    rows: list[str] = []
    in_table = False

    for line in lines:
        stripped = line.strip()
        if not in_table:
            if re.match(r"^\|\s*File\s*\|\s*SHA256\s*\|$", stripped, re.IGNORECASE):
                in_table = True
            continue
        if re.match(r"^\|\s*-+\s*\|\s*-+\s*\|$", stripped):
            continue
        if stripped.startswith("|") and stripped.endswith("|"):
            rows.append(stripped)
        elif rows:
            break

    if rows:
        return CHECKSUM_HEADER + "\n" + "\n".join(rows)
    return ""


def build_release_body(
    *,
    version: str = "",
    changelog_path: Path | None = None,
    generated_notes_path: Path | None = None,
    notes_from: Path | None = None,
    asset_dir: Path | None = None,
    assets_json_path: Path | None = None,
    checksums_from: Path | None = None,
    macos_ad_hoc: bool = False,
) -> str:
    notes_block = ""
    if version:
        if changelog_path is not None and changelog_path.is_file():
            section = extract_changelog_section(changelog_path.read_text(encoding="utf-8"), version)
            if section:
                notes_block = format_notes_block(section, from_generated=False)

        if not notes_block and generated_notes_path is not None and generated_notes_path.is_file():
            generated = generated_notes_path.read_text(encoding="utf-8").strip()
            if generated:
                notes_block = format_notes_block(generated, from_generated=True)

    if not notes_block and notes_from is not None and notes_from.is_file():
        existing_notes = extract_notes_from_body(notes_from.read_text(encoding="utf-8"))
        if existing_notes:
            notes_block = existing_notes

    checksums_block = ""
    if assets_json_path is not None:
        checksums_block = build_checksums_from_assets_json(assets_json_path)
    elif asset_dir is not None:
        checksums_block = build_checksums_from_dir(asset_dir)
    elif checksums_from is not None and checksums_from.is_file():
        checksums_block = extract_checksum_rows_from_body(checksums_from.read_text(encoding="utf-8"))

    signing_note = MACOS_AD_HOC_NOTE if macos_ad_hoc and MACOS_AD_HOC_NOTE not in notes_block else ""
    parts = [part for part in (notes_block, signing_note, checksums_block) if part]
    if not parts:
        return ""
    return "\n\n".join(parts) + "\n"


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Build RELEASE_BODY.md with inline changelog and SHA-256 checksums.")
    parser.add_argument("--macos-ad-hoc", action="store_true", help="Disclose ad-hoc macOS signing.")
    parser.add_argument("--dir", dest="asset_dir", type=Path, help="Directory of release assets to hash.")
    parser.add_argument(
        "--assets-json",
        dest="assets_json_path",
        type=Path,
        help="GitHub release assets JSON (from `gh release view --json assets`) to build the SHA-256 table from.",
    )
    parser.add_argument(
        "--checksums-from",
        type=Path,
        help="Existing release body markdown file to preserve the SHA-256 table from.",
    )
    parser.add_argument(
        "--notes-from",
        type=Path,
        help="Existing release body markdown file to preserve inline notes from if --changelog has no match.",
    )
    parser.add_argument("--version", default="", help="Release version (e.g. 0.5.2 or 0.5.2-rc1).")
    parser.add_argument("--tag", default="", help="Release tag (e.g. v0.5.2); used if --version is omitted.")
    parser.add_argument("--changelog", type=Path, default=Path("CHANGELOG.md"), help="Path to CHANGELOG.md.")
    parser.add_argument(
        "--generated-notes-file",
        type=Path,
        help="Optional fallback markdown file (e.g. from GitHub releases/generate-notes).",
    )
    parser.add_argument("--out", type=Path, help="Output file path (defaults to stdout).")
    parser.add_argument(
        "--check-changelog",
        action="store_true",
        help="Exit 0 if --changelog has a non-empty section for --version/--tag, else exit 1.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    version = normalize_version(args.version or args.tag)

    if args.check_changelog:
        if not version or not args.changelog.is_file():
            return 1
        section = extract_changelog_section(args.changelog.read_text(encoding="utf-8"), version)
        return 0 if section else 1

    try:
        body = build_release_body(
            version=version,
            changelog_path=args.changelog,
            generated_notes_path=args.generated_notes_file,
            notes_from=args.notes_from,
            asset_dir=args.asset_dir,
            assets_json_path=args.assets_json_path,
            checksums_from=args.checksums_from,
            macos_ad_hoc=args.macos_ad_hoc,
        )
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print(f"Error: {error}", file=sys.stderr)
        return 1

    if args.out is not None:
        args.out.write_text(body, encoding="utf-8")
    else:
        sys.stdout.write(body)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
