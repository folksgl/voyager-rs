#!/usr/bin/env python3
"""Build, check and package a Voyager release (D-45, S8.1). release.yml drives it; every step
also runs locally from the repo root.

    python3 tools/release/package.py verify BINARY --os linux --cpu v3 --out DIR
        Checks one built binary and copies it to DIR with a verified.json record. The checks:
        `bench` equals the `Bench:` line of HEAD's commit message (D-39), and `uci` lists no
        `type spin` option beyond Hash, Threads, Move Overhead and UCI_Elo (INVARIANT 31: no
        tune build ships). A v4 binary is only run where the CPU has AVX-512 (Linux only); otherwise it is
        recorded as not run, never as passed.

    python3 tools/release/package.py source OUTDIR
        The source tarball: `git archive HEAD` plus `cargo vendor`, with a .cargo/config.toml
        that builds from vendor/ offline. voyager-nnue's crate comes with it, so the tarball
        builds offline.

    python3 tools/release/package.py verify-source TARBALL
        Unpacks the tarball into a fresh directory, builds it with --offline, and checks the
        bench.

    python3 tools/release/package.py assemble --bins DIR --out DIR [--tag vX.Y.Z]
        Everything a release ships: one archive per verified binary, the source tarball,
        SHA256SUMS and notes.md. `--tag` must equal `v` + the workspace version.

Standard library only (Python 3.11+ for tomllib).
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NET = ROOT / "crates/voyager/net"

# D-36's release options that are spins. Anything else of `type spin` is a D-36 search
# parameter, which only the `tune` build lists (the rule `ob spsa-inputs` uses too).
RELEASE_SPINS = {"Hash", "Threads", "Move Overhead", "UCI_Elo"}

# What x86-64-v4 adds to v3, as /proc/cpuinfo spells it.
V4_FLAGS = {"avx512f", "avx512bw", "avx512cd", "avx512dq", "avx512vl"}

README = """\
Voyager {version}
{underline}

A UCI chess engine. Run it from a chess GUI or match runner that speaks UCI (for example Cute
Chess, Arena, Banksia or fastchess); it has no interface of its own.

Which binary
------------
x86-64-v3  AVX2 and BMI2: Intel Haswell (2013) or AMD Excavator (2015) and newer. Use this one
           unless you know your CPU has AVX-512.
x86-64-v4  AVX-512 (F, BW, CD, DQ, VL): Intel Skylake-X, Ice Lake, Sapphire Rapids and newer
           server or workstation parts, AMD Zen 4 and newer. Faster where it runs; on a CPU
           without AVX-512 it stops with an illegal-instruction error.

Both play the same moves: `voyager bench` prints the same node count ({bench}) on either.

Options
-------
Hash            transposition table size in MiB (default 16)
Threads         search threads (default 1)
Move Overhead   milliseconds kept back from each move for GUI and network lag (default 10)
Ponder          think on the opponent's time when the GUI asks
SyzygyPath      directories holding Syzygy tablebase files, separated by ':' on Linux and ';' on
                Windows (default empty: no tablebases). On Windows, leave out the drive
                letter: \\syzygy for a folder on the engine's drive, or a path relative to its
                working directory. Use only checksum-verified tables.
UCI_LimitStrength  play weaker, at UCI_Elo (default off)
UCI_Elo         the Lichess Rapid rating to play like, 853 to 2629 (default 1500). Each level
                opens from what players of its rating chose, then searches a fitted number of
                nodes and draws its move among the root moves' scores.

Licence
-------
MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE). THIRD-PARTY-NOTICES.txt lists the packages the
binary contains; PROVENANCE.json describes the embedded network.
"""


def run(cmd: list[str], **kw) -> str:
    return subprocess.run(cmd, check=True, capture_output=True, text=True, **kw).stdout


def version() -> str:
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    return manifest["workspace"]["package"]["version"]


def expected_bench() -> int:
    message = run(["git", "log", "-1", "--format=%B"], cwd=ROOT)
    found = re.findall(r"^Bench: *([0-9]+)\s*$", message, re.MULTILINE)
    if not found:
        sys.exit("HEAD's commit message has no `Bench: <N>` line")
    return int(found[-1])


def bench_of(binary: Path, cwd: Path | None = None) -> int:
    out = run([str(binary), "bench"], cwd=cwd)
    found = re.findall(r"^Nodes searched: *([0-9]+)", out, re.MULTILINE)
    if not found:
        sys.exit(f"{binary} bench printed no `Nodes searched` line:\n{out}")
    return int(found[-1])


def spin_options(binary: Path) -> set[str]:
    out = subprocess.run(
        [str(binary)], input="uci\nquit\n", check=True, capture_output=True, text=True
    ).stdout
    if "uciok" not in out.split():
        sys.exit(f"{binary} answered `uci` without uciok:\n{out}")
    return set(re.findall(r"^option name (.+?) type spin", out, re.MULTILINE))


def cpu_flags() -> set[str] | None:
    try:
        text = Path("/proc/cpuinfo").read_text()
    except OSError:
        return None
    line = re.search(r"^flags\s*:(.*)$", text, re.MULTILINE)
    return set(line.group(1).split()) if line else None


def cpu_model() -> str:
    try:
        text = Path("/proc/cpuinfo").read_text()
        found = re.search(r"^model name\s*:\s*(.+)$", text, re.MULTILINE)
        if found:
            return found.group(1).strip()
    except OSError:
        pass
    return platform.processor() or "unknown"


def cmd_verify(args) -> None:
    binary = Path(args.binary)
    expected = expected_bench()
    flags = cpu_flags()
    runnable = args.cpu == "v3" or (flags is not None and V4_FLAGS <= flags)
    record = {
        "os": args.os,
        "cpu": args.cpu,
        "rustc": run(["rustc", "-V"]).strip(),
        "runner_cpu": cpu_model(),
        "bench": None,
    }
    if runnable:
        nodes = bench_of(binary)
        if nodes != expected:
            sys.exit(f"{binary}: bench {nodes}, but the commit says Bench: {expected}")
        extra = spin_options(binary) - RELEASE_SPINS
        if extra:
            sys.exit(f"{binary} lists tune parameters (INVARIANT 31): {', '.join(sorted(extra))}")
        record["bench"] = nodes
        print(f"{args.os}-{args.cpu}: bench {nodes} matches; uci lists release options only")
    else:
        reason = "this runner's CPU lacks AVX-512" if flags is not None else "no CPU flags to check"
        print(f"{args.os}-{args.cpu}: not run ({reason})")

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    shutil.copy2(binary, out / binary.name)
    (out / "verified.json").write_text(json.dumps(record, indent=2) + "\n")
    github_output = os.environ.get("GITHUB_OUTPUT")
    if github_output:
        with open(github_output, "a") as f:
            f.write(f"runnable={'true' if runnable else 'false'}\n")


def commit_time() -> int:
    return int(run(["git", "log", "-1", "--format=%ct"], cwd=ROOT).strip())


def normalise(info: tarfile.TarInfo, mtime: int) -> tarfile.TarInfo:
    info.uid = info.gid = 0
    info.uname = info.gname = ""
    info.mtime = mtime
    return info


def cmd_source(args) -> Path:
    ver = version()
    name = f"voyager-{ver}"
    out = Path(args.outdir).resolve()
    out.mkdir(parents=True, exist_ok=True)
    tarball = out / f"{name}-source.tar.gz"
    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp) / name
        stage.mkdir()
        archive = subprocess.run(
            ["git", "archive", "--format=tar", "HEAD"], cwd=ROOT, check=True, capture_output=True
        ).stdout
        with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
            tar.extractall(stage, filter="data")

        snippet = run(["cargo", "vendor", "--locked", "--versioned-dirs", "vendor"], cwd=stage)
        config = tomllib.loads((stage / ".cargo/config.toml").read_text())
        rustflags = json.dumps(config["build"]["rustflags"])
        (stage / ".cargo/config.toml").write_text(
            "# The release source tarball's Cargo config (tools/release/package.py, D-45).\n"
            "#\n"
            "# D-2's CPU baseline, as in the repository. For the x86-64-v4 build, set\n"
            "# RUSTFLAGS='-C target-cpu=x86-64-v4', which replaces it, and pass --target (see\n"
            "# docs/development.md's Building section).\n"
            "[build]\n"
            f"rustflags = {rustflags}\n"
            "\n"
            "# Every dependency, voyager-nnue included, builds from vendor/: no network needed.\n"
            f"{snippet.strip()}\n"
        )

        mtime = commit_time()
        with tarfile.open(tarball, "w:gz", compresslevel=9) as tar:
            for path in sorted(stage.rglob("*")):
                info = tar.gettarinfo(path, arcname=f"{name}/{path.relative_to(stage)}")
                normalise(info, mtime)
                if info.isfile():
                    with open(path, "rb") as f:
                        tar.addfile(info, f)
                else:
                    tar.addfile(info)
    print(f"wrote {tarball} ({tarball.stat().st_size / 1e6:.1f} MB)")
    return tarball


def cmd_verify_source(args) -> None:
    tarball = Path(args.tarball).resolve()
    expected = expected_bench()
    with tempfile.TemporaryDirectory() as tmp:
        with tarfile.open(tarball) as tar:
            tar.extractall(tmp, filter="data")
        (top,) = Path(tmp).iterdir()
        env = {k: v for k, v in os.environ.items() if k not in {"RUSTFLAGS", "CARGO_TARGET_DIR"}}
        subprocess.run(
            ["cargo", "build", "--release", "--offline", "--locked", "-p", "voyager",
             "--bin", "voyager"],
            cwd=top, env=env, check=True,
        )
        exe = top / "target/release" / ("voyager.exe" if os.name == "nt" else "voyager")
        nodes = bench_of(exe)
    if nodes != expected:
        sys.exit(f"the source tarball builds an engine with bench {nodes}, not {expected}")
    print(f"{tarball.name}: builds offline, bench {nodes} matches")


def changelog_section(ver: str, required: bool) -> str:
    path = ROOT / "CHANGELOG.md"
    text = path.read_text() if path.exists() else ""
    found = re.search(rf"^## {re.escape(ver)}\b.*?$(.*?)(?=^## |\Z)", text, re.MULTILINE | re.DOTALL)
    if found:
        return found.group(1).strip()
    if required:
        sys.exit(f"CHANGELOG.md has no `## {ver}` section")
    return f"_Dry run: CHANGELOG.md has no `## {ver}` section yet._"


def add_file(archive, path: Path, arcname: str, mode: int, mtime: int) -> None:
    if isinstance(archive, zipfile.ZipFile):
        archive.write(path, arcname)
    else:
        info = archive.gettarinfo(path, arcname=arcname)
        normalise(info, mtime)
        info.mode = mode
        with open(path, "rb") as f:
            archive.addfile(info, f)


def cmd_assemble(args) -> None:
    ver = version()
    if args.tag and args.tag != f"v{ver}":
        sys.exit(f"tag {args.tag} doesn't match the workspace version {ver}")
    expected = expected_bench()
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    mtime = commit_time()

    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        notices = tmp / "THIRD-PARTY-NOTICES.txt"
        subprocess.run(
            [sys.executable, str(ROOT / "tools/release/notices.py"), "--write", str(notices)],
            check=True,
        )
        readme = tmp / "README.txt"
        heading = f"Voyager {ver}"
        readme.write_text(README.format(version=ver, underline="=" * len(heading), bench=expected))
        extras = [
            (ROOT / "LICENSE-MIT", "LICENSE-MIT"),
            (ROOT / "LICENSE-APACHE", "LICENSE-APACHE"),
            (notices, "THIRD-PARTY-NOTICES.txt"),
            (NET / "PROVENANCE.json", "PROVENANCE.json"),
            (readme, "README.txt"),
        ]

        records = []
        for record_path in sorted(Path(args.bins).glob("*/verified.json")):
            record = json.loads(record_path.read_text())
            binary = next(p for p in record_path.parent.iterdir() if p.name.startswith("voyager"))
            stem = f"voyager-{ver}-{record['os']}-x86-64-{record['cpu']}"
            if record["os"] == "windows":
                path = out / f"{stem}.zip"
                with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
                    add_file(z, binary, f"{stem}/voyager.exe", 0o755, mtime)
                    for src, name in extras:
                        add_file(z, src, f"{stem}/{name}", 0o644, mtime)
            else:
                path = out / f"{stem}.tar.gz"
                with tarfile.open(path, "w:gz", compresslevel=9) as t:
                    add_file(t, binary, f"{stem}/voyager", 0o755, mtime)
                    for src, name in extras:
                        add_file(t, src, f"{stem}/{name}", 0o644, mtime)
            records.append((path.name, record))
            print(f"wrote {path}")
        if len(records) != 4:
            sys.exit(f"expected 4 binaries (linux and windows, v3 and v4), found {len(records)}")
        for name, record in records:
            if record["cpu"] == "v3" and record["bench"] != expected:
                sys.exit(f"{name}: the v3 build's bench was not verified")

    source = cmd_source(argparse.Namespace(outdir=out))

    sums = []
    for path in sorted(out.iterdir()):
        if path.suffix in {".gz", ".zip"}:
            sums.append(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}")
    (out / "SHA256SUMS").write_text("\n".join(sums) + "\n")

    provenance = json.loads((NET / "PROVENANCE.json").read_text())
    commit = run(["git", "rev-parse", "HEAD"], cwd=ROOT).strip()
    rows = []
    for name, record in records:
        if record["bench"] is not None:
            status = f"bench {record['bench']:,} verified on {record['runner_cpu']}"
        elif record["os"] == "linux":
            status = f"built, **not run**: the runner ({record['runner_cpu']}) has no AVX-512"
        else:
            status = "built, **not run**: v4 binaries run only on a Linux runner with AVX-512"
        rows.append(f"| `{name}` | {status} |")
    rustc = sorted({record["rustc"] for _, record in records})
    notes = "\n".join([
        changelog_section(ver, required=bool(args.tag)),
        "",
        "## Build",
        "",
        f"- Commit `{commit}`, `Bench: {expected}` (D-39: `voyager bench` prints this node count"
        " on every binary).",
        f"- {', '.join(rustc)}, `--release --locked`, no Cargo features.",
        f"- Network `{provenance['net']['file']}`, sha256 `{provenance['net']['sha256']}`.",
        f"- `{source.name}` vendors every dependency and builds offline with"
        " `cargo build --release --offline`; it was built that way and benched before this"
        " release was created.",
        "",
        "| Archive | Checked |",
        "|---|---|",
        *rows,
        "",
        "Checksums are in `SHA256SUMS`.",
        "",
    ])
    (out / "notes.md").write_text(notes)
    print(f"wrote {out / 'SHA256SUMS'} and {out / 'notes.md'}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)

    p = sub.add_parser("verify", help="check one built binary")
    p.add_argument("binary")
    p.add_argument("--os", required=True, choices=["linux", "windows"])
    p.add_argument("--cpu", required=True, choices=["v3", "v4"])
    p.add_argument("--out", required=True)
    p.set_defaults(func=cmd_verify)

    p = sub.add_parser("source", help="build the vendored source tarball")
    p.add_argument("outdir")
    p.set_defaults(func=cmd_source)

    p = sub.add_parser("verify-source", help="build the source tarball offline and bench it")
    p.add_argument("tarball")
    p.set_defaults(func=cmd_verify_source)

    p = sub.add_parser("assemble", help="archives, source, checksums and notes")
    p.add_argument("--bins", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--tag")
    p.set_defaults(func=cmd_assemble)

    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
