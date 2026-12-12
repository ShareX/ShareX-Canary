#!/usr/bin/env python3
"""Translation status of the UI strings in crates/sharex-l10n/locales.

A key is missing in a language when the language's file does not have it or has it empty (the app shows English for
it). The languages are the ones in locales/main; a catalog without a language's file counts all its keys as missing.

    python3 scripts/l10n-status.py                    # missing keys per language
    python3 scripts/l10n-status.py --lang de          # the keys German is missing, with their English text
    python3 scripts/l10n-status.py --lang all         # the same for every language that misses a key
    python3 scripts/l10n-status.py --catalog main     # only the main catalog
    python3 scripts/l10n-status.py --check            # exit status 1 when a key is missing

The build already rejects keys English does not have and placeholders that differ from English (build.rs), so this
script reports only what is not translated yet.
"""
import argparse
import pathlib
import re
import sys

LOCALES = pathlib.Path(__file__).resolve().parent.parent / "crates" / "sharex-l10n" / "locales"
ENTRY = re.compile(r'^  ([A-Za-z0-9_]+): "(.*)"\s*$')
HEADER = re.compile(r"^[a-z_]+:\s*$")


def read(path):
    """The file's keys and values, in file order. Values stay escaped as written."""
    entries = {}
    for number, line in enumerate(path.read_text(encoding="utf-8-sig").splitlines(), 1):
        match = ENTRY.match(line)
        if match:
            entries[match.group(1)] = match.group(2)
        elif line.strip() and not line.lstrip().startswith("#") and not HEADER.match(line):
            sys.exit(f"{path}:{number}: not a key, comment or catalog line: {line!r}")
    return entries


def load(catalog_filter):
    """English by catalog, and the missing keys by language and catalog."""
    catalogs = sorted(p for p in LOCALES.iterdir() if p.is_dir())
    if catalog_filter:
        catalogs = [c for c in catalogs if c.name in catalog_filter]
        unknown = set(catalog_filter) - {c.name for c in catalogs}
        if unknown:
            sys.exit(f"unknown catalog: {', '.join(sorted(unknown))}")
    languages = sorted(p.stem for p in (LOCALES / "main").glob("*.yml") if p.stem != "en")
    english = {c.name: read(c / "en.yml") for c in catalogs}
    missing = {}
    for lang in languages:
        missing[lang] = {}
        for c in catalogs:
            path = c / f"{lang}.yml"
            translated = read(path) if path.exists() else {}
            missing[lang][c.name] = [k for k in english[c.name] if not translated.get(k)]
    return english, missing


def summary(english, missing):
    total = sum(len(e) for e in english.values())
    print(f"{total} English keys in {len(english)} catalogs\n")
    print(f"{'Language':<10}{'Missing':>8}{'Done':>8}  Missing by catalog")
    for lang, by_catalog in sorted(missing.items(), key=lambda item: (-sum(map(len, item[1].values())), item[0])):
        count = sum(len(keys) for keys in by_catalog.values())
        done = 100 * (total - count) / total if total else 100
        where = ", ".join(f"{c} {len(keys)}" for c, keys in by_catalog.items() if keys)
        print(f"{lang:<10}{count:>8}{done:>7.1f}%  {where}")


def details(english, missing, languages):
    for lang in languages:
        by_catalog = missing[lang]
        print(f"== {lang}: {sum(len(k) for k in by_catalog.values())} missing")
        for catalog, keys in by_catalog.items():
            for key in keys:
                print(f"  {catalog}.{key}: \"{english[catalog][key]}\"")
        print()


def main():
    parser = argparse.ArgumentParser(description="Report the UI strings each language has not translated.")
    parser.add_argument("--lang", action="append", help="list the missing keys of this language (repeatable, or all)")
    parser.add_argument("--catalog", action="append", help="only this catalog (repeatable)")
    parser.add_argument("--check", action="store_true", help="exit with status 1 when any key is missing")
    args = parser.parse_args()

    english, missing = load(args.catalog)
    if args.lang:
        if "all" in args.lang:
            languages = [l for l in sorted(missing) if any(missing[l].values())]
        else:
            languages = args.lang
        unknown = [l for l in languages if l not in missing]
        if unknown:
            sys.exit(f"unknown language: {', '.join(unknown)} (known: {', '.join(sorted(missing))})")
        details(english, missing, languages)
    else:
        summary(english, missing)

    if args.check and any(keys for by_catalog in missing.values() for keys in by_catalog.values()):
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
