#!/usr/bin/env python3
"""Per-platform completion from the Windows, Linux and macOS columns of docs/rust/FEATURES.md.

Rows marked n/a or Not planned are left out. Deferred cells (the uploader checks, picked up outside of development)
are counted in their own column and left out of the percentages and the row count. "Verified" counts Done as 1 and Partial as one half: a platform column only
says Done after the feature was run and works on that platform. "Built" also counts Not checked,
which is written code that has not been run there yet. Prints the lines for the table in docs/rust/STATUS.md.
"""
import collections
import sys

PLATFORMS = ("Windows", "Linux", "macOS")
STATES = ("Done", "Partial", "Not started", "Not checked", "Deferred")


def cells(line):
    return [c.strip() for c in line.strip().strip("|").split("|")]


def state(text):
    for s in STATES:
        if text.startswith(s):
            return s
    return None


def count(path):
    totals = {p: collections.Counter() for p in PLATFORMS}
    columns = None
    with open(path, encoding="utf-8") as f:
        for line in f:
            if not line.startswith("|"):
                columns = None
                continue
            row = cells(line)
            if all(p in row for p in PLATFORMS):
                columns = {p: row.index(p) for p in PLATFORMS}
            elif columns:
                for p in PLATFORMS:
                    if columns[p] < len(row) and state(row[columns[p]]):
                        totals[p][state(row[columns[p]])] += 1
    return totals


def main(path):
    totals = count(path)
    for p in PLATFORMS:
        c = totals[p]
        n = sum(c.values()) - c["Deferred"]
        verified = 100 * (c["Done"] + 0.5 * c["Partial"]) / n
        built = 100 * (c["Done"] + c["Partial"] + c["Not checked"]) / n
        print(
            f"| {p} | {verified:.0f}% | {built:.0f}% | {c['Done']} | {c['Partial']} | {c['Not checked']} "
            f"| {c['Not started']} | {c['Deferred']} | {n} |"
        )


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "docs/rust/FEATURES.md")
