#!/usr/bin/env python3
"""INVARIANT 6's gate, and the third-party notices a release ships (D-45, S8.1).

    python3 tools/release/notices.py --check          # the licence gate (CI runs this)
    python3 tools/release/notices.py --write FILE     # the gate, then THIRD-PARTY-NOTICES.txt

The gate reads `cargo metadata` and fails unless every package in Cargo.lock has a licence
expression made only of the permissive SPDX ids in ALLOWED. Every package counts, not only the
binary's: the release's source tarball vendors all of them, dev-dependencies included. A GPL id
fails, and so does an id nobody has reviewed. Adding one to ALLOWED is a licensing decision
(D-4, D-45), not a fix.

The notices cover what the binaries contain: the normal-dependency closure of `voyager` on the
release targets (proc-macros included, though they only run at build time). For each package
they carry its own licence files, identical texts printed once, plus SUPPLEMENTS for copyright
lines a package's licence file leaves out, and the net's provenance.

Standard library only, like docs/decisions/build_index.py. Run it from the repo root.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# The release targets (D-2's x86-64 baseline on the two operating systems release.yml builds).
TARGETS = ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc")

ALLOWED = {
    "MIT",
    "Apache-2.0",
    "LLVM-exception",  # only ever as `Apache-2.0 WITH LLVM-exception`
    "Unicode-3.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "Unlicense",
}

LICENSE_FILE = re.compile(r"^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)", re.IGNORECASE)

# pyrrhic-rs's LICENSE names only its own author, but D-33's amendment records that it is a
# transliteration of Pyrrhic and Fathom. Their copyright lines, verbatim from their LICENSE files
# (both MIT, the same text as below), fetched 2026-11-29.
SUPPLEMENTS = {
    "pyrrhic-rs": """\
pyrrhic-rs is transliterated from Pyrrhic (https://github.com/AndyGrant/Pyrrhic), which derives
from Fathom (https://github.com/jdart1/Fathom). Both are MIT-licensed, and their notices are:

Pyrrhic:
    (c) 2015 basil, all rights reserved,
    Modifications Copyright (c) 2016-2019 by Jon Dart
    Modifications Copyright (c) 2020-2024 by Andrew Grant

Fathom:
    Copyright (c) 2013-2018 Ronald de Man
    Copyright (c) 2015 basil00
    Copyright (c) 2016-2025 by Jon Dart
""",
}


def metadata(target: str | None) -> dict:
    cmd = ["cargo", "metadata", "--locked", "--format-version", "1"]
    if target:
        cmd += ["--filter-platform", target]
    out = subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True).stdout
    return json.loads(out)


def license_ids(expression: str) -> set[str]:
    """Every SPDX id in an expression. `/` is the old spelling of OR."""
    tokens = re.split(r"[\s()/]+", expression)
    return {t for t in tokens if t and t not in {"OR", "AND", "WITH"}}


def gate(meta: dict) -> list[str]:
    """Packages whose licence isn't entirely made of ALLOWED ids."""
    errors = []
    for pkg in meta["packages"]:
        expr = pkg.get("license")
        if not expr:
            errors.append(f"{pkg['name']} {pkg['version']}: no SPDX licence expression")
            continue
        bad = license_ids(expr) - ALLOWED
        if bad:
            errors.append(
                f"{pkg['name']} {pkg['version']}: {expr!r} uses {', '.join(sorted(bad))}"
            )
    return errors


def binary_closure(meta: dict) -> set[str]:
    """Package ids reachable from `voyager` through normal dependencies, outside the workspace.

    A workspace package (`voyager-sys`) is Voyager's own code under Voyager's licence, which the
    notices state first, so it isn't listed as third-party."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = next(p["id"] for p in meta["packages"] if p["name"] == "voyager" and p["source"] is None)
    seen, stack = set(), [root]
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    workspace = {p["id"] for p in meta["packages"] if p["source"] is None}
    return seen - workspace


def notices(packages: list[dict]) -> str:
    texts: dict[str, str] = {}  # sha256 -> text
    users: dict[str, list[str]] = {}  # sha256 -> "name version (file)"
    rows = []
    for pkg in sorted(packages, key=lambda p: (p["name"], p["version"])):
        directory = Path(pkg["manifest_path"]).parent
        files = sorted(f for f in directory.iterdir() if f.is_file() and LICENSE_FILE.match(f.name))
        if not files:
            sys.exit(f"notices: {pkg['name']} {pkg['version']} ships no licence file in {directory}")
        rows.append(f"  {pkg['name']} {pkg['version']}  ({pkg['license']})")
        for f in files:
            text = f.read_text(encoding="utf-8").strip() + "\n"
            digest = hashlib.sha256(text.encode()).hexdigest()
            texts.setdefault(digest, text)
            users.setdefault(digest, []).append(f"{pkg['name']} {pkg['version']} ({f.name})")

    provenance = json.loads((ROOT / "crates/voyager/net/PROVENANCE.json").read_text())
    data = provenance["data"]
    # One source until v2m-60; a mix of several, each with its origin, from k1m-80 on.
    origins = [data["origin"]] if "origin" in data else [s["origin"] for s in data["sources"]]
    out = [
        "Voyager third-party notices",
        "===========================",
        "",
        "Voyager is licensed MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE). Its binaries also",
        "contain the following packages, each under the licence shown:",
        "",
        *rows,
        "",
        "Embedded network",
        "----------------",
        "",
        f"The NNUE network is Voyager's own, licensed {provenance['net']['license']}. It was trained on",
        "positions from " + "; and from ".join(origins) + ".",
        *(f"It contains information from {s['origin']}, which is made available under the licence "
          f"{s['license']} (https://opendatacommons.org/licenses/odbl/1-0/)." for s in data.get("sources", []) if "license" in s),
        "Its full provenance is in PROVENANCE.json, beside this file.",
        "",
    ]
    for name, text in SUPPLEMENTS.items():
        if any(p["name"] == name for p in packages):
            out += [f"Additional notices for {name}", "-" * len(f"Additional notices for {name}"), "", text]
    for digest, text in texts.items():
        out += ["=" * 79, "Used by: " + ", ".join(users[digest]), "=" * 79, "", text]
    return "\n".join(out)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="run the licence gate only")
    mode.add_argument("--write", metavar="FILE", help="run the gate, then write the notices")
    args = parser.parse_args()

    errors = gate(metadata(None))
    if errors:
        print("INVARIANT 6: licences outside the allowlist (D-4, D-45):", file=sys.stderr)
        for e in errors:
            print(f"  {e}", file=sys.stderr)
        sys.exit(1)

    if args.check:
        print("licence gate: every package in Cargo.lock is permissively licensed")
        return

    packages: dict[str, dict] = {}
    for target in TARGETS:
        meta = metadata(target)
        by_id = {p["id"]: p for p in meta["packages"]}
        for pid in binary_closure(meta):
            packages[pid] = by_id[pid]
    Path(args.write).write_text(notices(list(packages.values())), encoding="utf-8")
    print(f"wrote {args.write}: {len(packages)} packages")


if __name__ == "__main__":
    main()
