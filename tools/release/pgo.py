#!/usr/bin/env python3
"""Builds the engine with profile-guided optimization (PGO; D-2's amendment of 2026-12-02).

    python3 tools/release/pgo.py --out FILE [--target TRIPLE] [--features LIST] [--cargo CARGO]

1. Builds `voyager` instrumented (`-Cprofile-generate`).
2. Runs its `bench`: D-39's fixed-depth, single-threaded search. The run is deterministic, so
   the profile is the same on every machine, and so is the binary built from it.
3. Merges the profile with the toolchain's own `llvm-profdata` (rustup's `llvm-tools`
   component, added here if it is missing).
4. Builds `voyager` again with the profile (`-Cprofile-use`) and copies it to FILE.

The profile decides how code is laid out, inlined and branched, never what it computes:
`bench` prints the same node count as a plain `cargo build --release` (INVARIANT 37).

The CPU baseline is `RUSTFLAGS` when that is set, and replaces .cargo/config.toml's as it would
for cargo (docs/development.md, "Building"); otherwise it is the config's, D-2's x86-64-v3. The profile
flags are added to it. A build this machine can't run (x86-64-v4 without AVX-512) is profiled
with an instrumented build on the baseline instead.

The Makefile's `all` (OpenBench's build, D-41) and release.yml (D-45) both build through this.
Python 3.9 and the standard library only: OpenBench's workers run Amazon Linux 2023.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# SIGILL on Unix (a negative return code is the signal), STATUS_ILLEGAL_INSTRUCTION on Windows.
ILLEGAL_INSTRUCTION = {-4, 0xC000001D}


def say(message: str) -> None:
    print(f"pgo: {message}", file=sys.stderr, flush=True)


def output(cmd: list) -> str:
    return subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True).stdout


def config_rustflags() -> list:
    """The `build.rustflags` array in .cargo/config.toml: D-2's baseline."""
    text = (ROOT / ".cargo" / "config.toml").read_text()
    found = re.search(r"^rustflags\s*=\s*\[([^\]]*)\]", text, re.MULTILINE)
    if not found:
        sys.exit("pgo: no build.rustflags in .cargo/config.toml")
    return re.findall(r'"([^"]*)"', found.group(1))


def baseline_rustflags() -> list:
    """The flags cargo would use: the environment's, else the config's."""
    encoded = os.environ.get("CARGO_ENCODED_RUSTFLAGS")
    if encoded:
        return encoded.split("\x1f")
    if os.environ.get("RUSTFLAGS", "").strip():
        return os.environ["RUSTFLAGS"].split()
    return config_rustflags()


def host_triple() -> str:
    found = re.search(r"^host: (\S+)$", output(["rustc", "-vV"]), re.MULTILINE)
    if not found:
        sys.exit("pgo: `rustc -vV` names no host")
    return found.group(1)


def profdata_tool(host: str) -> Path:
    """The `llvm-profdata` that matches rustc's LLVM, from the llvm-tools component."""
    sysroot = Path(output(["rustc", "--print", "sysroot"]).strip())
    name = "llvm-profdata.exe" if os.name == "nt" else "llvm-profdata"
    tool = sysroot / "lib" / "rustlib" / host / "bin" / name
    if not tool.exists() and shutil.which("rustup"):
        say("adding rustup's llvm-tools component, which provides llvm-profdata")
        subprocess.run(["rustup", "component", "add", "llvm-tools"], cwd=ROOT, check=True)
    if not tool.exists():
        sys.exit(f"pgo: {tool} is missing: run `rustup component add llvm-tools`")
    return tool


def build(args, rustflags: list) -> Path:
    """Builds the engine with `rustflags` for `args.target`, and returns the executable.

    The flags travel in CARGO_ENCODED_RUSTFLAGS, so a profile path may hold spaces. With an
    explicit --target they reach the engine's code only, never build scripts or proc-macros:
    those stay plain host code, so the compiler can load them and they write no profile.
    """
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS="\x1f".join(rustflags))
    env.pop("RUSTFLAGS", None)
    cmd = [args.cargo, "build", "--release", "--locked", "-p", "voyager", "--bin", "voyager"]
    cmd += ["--target", args.target, "--message-format", "json-render-diagnostics"]
    if args.features:
        cmd += ["--features", args.features]
    result = subprocess.run(cmd, cwd=ROOT, env=env, check=True, stdout=subprocess.PIPE, text=True)
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-artifact" and message.get("executable"):
            if message["target"]["name"] == "voyager":
                return Path(message["executable"])
    sys.exit("pgo: cargo reported no voyager executable")


def train(args, rustflags: list, raw: Path) -> int:
    """Builds instrumented with `rustflags` and runs `bench`; returns its exit code."""
    shutil.rmtree(raw, ignore_errors=True)
    raw.mkdir(parents=True)
    engine = build(args, rustflags + [f"-Cprofile-generate={raw}"])
    say(f"profiling {engine} bench")
    return subprocess.run([str(engine), "bench"], cwd=raw).returncode


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--out", required=True, help="where the optimized engine goes")
    parser.add_argument("--target", help="target triple (default: the host's)")
    parser.add_argument("--features", default="", help="Cargo features (default: none)")
    parser.add_argument("--cargo", default="cargo", help="the cargo to run (default: cargo)")
    args = parser.parse_args()
    out = Path(args.out).resolve()
    host = host_triple()
    args.target = args.target or host
    tool = profdata_tool(host)
    flags = baseline_rustflags()

    with tempfile.TemporaryDirectory(prefix="voyager-pgo-") as scratch:
        raw = Path(scratch) / "raw"
        status = train(args, flags, raw)
        if status in ILLEGAL_INSTRUCTION and flags != config_rustflags():
            say("this CPU can't run that build; profiling the baseline build instead")
            # Code the two CPU levels compile differently gets no profile, and LLVM may warn
            # about it: the cost of the fallback, not an error.
            status = train(args, config_rustflags(), raw)
        if status != 0:
            sys.exit(f"pgo: the instrumented bench failed with exit code {status}")
        profiles = sorted(raw.glob("*.profraw"))
        if not profiles:
            sys.exit("pgo: the instrumented bench wrote no profile")
        merged = Path(scratch) / "merged.profdata"
        subprocess.run([str(tool), "merge", "-o", str(merged)] + [str(p) for p in profiles],
                       check=True)
        engine = build(args, flags + [f"-Cprofile-use={merged}"])

    out.parent.mkdir(parents=True, exist_ok=True)
    if engine.resolve() != out:
        shutil.copy2(engine, out)
    say(f"built {out}")


if __name__ == "__main__":
    main()
