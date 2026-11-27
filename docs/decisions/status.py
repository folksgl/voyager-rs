#!/usr/bin/env python3
"""Query and update BUILD_STATUS.md, and validate it against the decision records.

Usage:
    python3 status.py                 # summary, percent complete per stage
    python3 status.py --ready         # todo items whose blockers are all done
    python3 status.py --blocked       # unstarted items and what is holding them
    python3 status.py --stage 1       # one stage in detail
    python3 status.py --next          # brief for the next item: its row, decisions, rules
    python3 status.py --next S4.9     # the same brief for a named item
    python3 status.py --done S1.4     # set an item's status (also --wip, --todo)
    python3 status.py --check         # validate only; non-zero exit on any problem

BUILD_STATUS.md is the single source of truth for completion state. This script edits
only the Status cell; everything else in a row is written by hand and checked here.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
STATUS = HERE / "BUILD_STATUS.md"

STATES = ("todo", "wip", "done")
ROW = re.compile(r"^\|\s*(S\d+\.\d+)\s*\|")
NONE = {"-", "—", ""}


class Item:
    """One row of the status table."""

    def __init__(self, line_no: int, cells: list[str]) -> None:
        self.line_no = line_no
        self.id = cells[0]
        self.status = cells[1]
        self.title = cells[2]
        self.decisions = split_refs(cells[3])
        self.blockers = split_refs(cells[4])
        self.effort = cells[5] if len(cells) > 5 else ""

    @property
    def sort_key(self) -> tuple[int, int]:
        stage, minor = self.id[1:].split(".")
        return int(stage), int(minor)

    @property
    def stage(self) -> int:
        return self.sort_key[0]


def split_refs(cell: str) -> list[str]:
    if cell.strip() in NONE:
        return []
    return [part.strip() for part in cell.split(",") if part.strip()]


def load() -> tuple[list[str], list[Item]]:
    if not STATUS.exists():
        sys.exit(f"{STATUS.name} not found")
    lines = STATUS.read_text(encoding="utf-8").splitlines()
    items: list[Item] = []
    for line_no, line in enumerate(lines):
        if not ROW.match(line):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) < 5:
            sys.exit(f"{STATUS.name}:{line_no + 1}: row has {len(cells)} cells, need at least 5")
        items.append(Item(line_no, cells))
    return lines, sorted(items, key=lambda i: i.sort_key)


def check(items: list[Item]) -> list[str]:
    problems: list[str] = []
    by_id: dict[str, Item] = {}
    for item in items:
        if item.id in by_id:
            problems.append(f"line {item.line_no + 1}: duplicate id {item.id}")
        by_id[item.id] = item

    records = {path.name.split("-")[0] + "-" + path.name.split("-")[1].lstrip("0") for path in HERE.glob("D-*.md")}

    for item in items:
        where = f"{item.id} (line {item.line_no + 1})"
        if item.status not in STATES:
            problems.append(f"{where}: status {item.status!r} is not one of {'/'.join(STATES)}")
        for dec in item.decisions:
            if dec not in records:
                problems.append(f"{where}: names unknown decision {dec}")
        for blocker in item.blockers:
            if blocker == item.id:
                problems.append(f"{where}: blocks itself")
            elif blocker not in by_id:
                problems.append(f"{where}: names unknown blocker {blocker}")
        # An item cannot honestly be done on top of work that is not.
        if item.status == "done":
            unmet = [b for b in item.blockers if b in by_id and by_id[b].status != "done"]
            if unmet:
                problems.append(f"{where}: marked done, but {', '.join(unmet)} is not")

    problems += cycles(by_id)
    return problems


def cycles(by_id: dict[str, Item]) -> list[str]:
    """Depth-first search for a cycle in the blocker graph."""
    WHITE, GREY, BLACK = 0, 1, 2
    colour = dict.fromkeys(by_id, WHITE)
    found: list[str] = []

    def visit(node: str, path: list[str]) -> None:
        colour[node] = GREY
        for nxt in by_id[node].blockers:
            if nxt not in by_id:
                continue
            if colour[nxt] == GREY:
                loop = path[path.index(nxt):] if nxt in path else [nxt]
                found.append("blocker cycle: " + " -> ".join([*loop, nxt]))
            elif colour[nxt] == WHITE:
                visit(nxt, [*path, nxt])
        colour[node] = BLACK

    for node in by_id:
        if colour[node] == WHITE:
            visit(node, [node])
    return found


def ready(items: list[Item]) -> list[Item]:
    done = {i.id for i in items if i.status == "done"}
    return [i for i in items if i.status == "todo" and all(b in done for b in i.blockers)]


def blocked(items: list[Item]) -> list[tuple[Item, list[str]]]:
    done = {i.id for i in items if i.status == "done"}
    out = []
    for item in items:
        if item.status == "done":
            continue
        unmet = [b for b in item.blockers if b not in done]
        if unmet:
            out.append((item, unmet))
    return out


def show(item: Item, note: str = "") -> str:
    mark = {"todo": "[ ]", "wip": "[~]", "done": "[x]"}[item.status]
    line = f"  {mark} {item.id:<6} {item.title}"
    return f"{line}\n{'':<12}{note}" if note else line


def print_ready(nxt: list[Item]) -> None:
    """List unblocked items, lowest stage first.

    Stage order is build order (BUILD_ORDER.md). An item in a later stage with no
    blockers is unblocked, not urgent — it is work whose prerequisites happen to be
    cheap, not work the schedule wants next.
    """
    print(f"\n  ready to start ({len(nxt)}):")
    lead = nxt[0].stage if nxt else 0
    for item in nxt:
        if item.stage != lead:
            print(f"        -- unblocked, but stage {item.stage}; not next in build order --")
            lead = item.stage
        print(show(item))


WIKI = HERE.parents[2] / "reference"
WIKI_SITE = "https://www.chessprogramming.org/"


def record_path(decision: str) -> Path | None:
    """The record file for `D-7` (named `D-07-...md`) or `D-42`."""
    number = int(decision.split("-")[1])
    matches = sorted(HERE.glob(f"D-{number:02d}-*.md"))
    return matches[0] if matches else None


def frontmatter_value(front: str, key: str) -> str:
    match = re.search(rf"^{key}:\s*(.*)$", front, re.M)
    return match.group(1).strip().strip("'\"") if match else ""


def frontmatter_list(front: str, key: str) -> list[str]:
    match = re.search(rf"^{key}:\n((?:- .*\n)+)", front, re.M)
    return [line[2:].strip() for line in match.group(1).splitlines()] if match else []


def owned_invariants(decisions: set[str]) -> list[str]:
    """INVARIANTS.md entries whose closing `(D-x, ...)` names one of `decisions`."""
    out: list[str] = []
    block: list[str] = []
    for line in [*(HERE / "INVARIANTS.md").read_text(encoding="utf-8").splitlines(), ""]:
        if re.match(r"^\d+\. ", line) or not line.strip() or line.startswith("#"):
            if block:
                text = " ".join(part.strip() for part in block)
                owners = re.search(r"\(([^()]*)\)\s*$", text)
                if owners and decisions & set(re.findall(r"D-\d+", owners.group(1))):
                    out.append(text)
            block = [line] if re.match(r"^\d+\. ", line) else []
        elif block:
            block.append(line)
    return out


def owned_constants(decisions: set[str]) -> list[str]:
    """CONSTANTS.md section headings that name one of `decisions`."""
    headings = re.findall(r"^#+ (.*)$", (HERE / "CONSTANTS.md").read_text(encoding="utf-8"), re.M)
    return [h for h in headings if decisions & set(re.findall(r"D-\d+", h))]


def brief(items: list[Item], item_id: str | None) -> int:
    """Everything a fresh session needs to start an item, in one read."""
    by_id = {i.id: i for i in items}
    if item_id:
        item = next((i for i in items if i.id.lower() == item_id.lower()), None)
        if item is None:
            print(f"unknown item {item_id}", file=sys.stderr)
            return 1
    else:
        wips = [i for i in items if i.status == "wip"]
        candidates = wips or ready(items)
        if not candidates:
            print("nothing is ready: every todo item has an unfinished blocker")
            return 0
        item = candidates[0]

    print(f"\n{item.id} [{item.status}] {item.title}")
    print(f"  effort {item.effort or '?'}; decisions {', '.join(item.decisions) or 'none'}")
    blockers = [f"{b} ({by_id[b].status})" for b in item.blockers if b in by_id]
    print(f"  blockers: {', '.join(blockers) or 'none'}")
    unblocks = [i.id for i in items if item.id in i.blockers and i.status != "done"]
    print(f"  unblocks: {', '.join(unblocks) or 'nothing'}")

    refs: list[str] = []
    for decision in item.decisions:
        path = record_path(decision)
        if path is None:
            print(f"\n## {decision}: no record found")
            continue
        _, front, body = path.read_text(encoding="utf-8").split("---\n", 2)
        refs += [r for r in frontmatter_list(front, "refs") if r not in refs]
        section = re.search(r"^## Decision\n(.*?)(?=^## |\Z)", body, re.S | re.M)
        print(f"\n## {decision}: {frontmatter_value(front, 'title')} ({path.name})")
        print((section.group(1).strip() if section else "(no Decision section)") + "\n")

    decisions = set(item.decisions)
    invariants = owned_invariants(decisions)
    if invariants:
        print("## Invariants these decisions own (INVARIANTS.md)\n")
        for text in invariants:
            print(text + "\n")
    constants = owned_constants(decisions)
    if constants:
        print("## Constants (CONSTANTS.md sections): " + "; ".join(constants) + "\n")
    if refs:
        local = [r for r in refs if (WIKI / r).exists()]
        remote = [r for r in refs if r not in local]
        print("## Wiki refs")
        if local:
            print(f"  in ../reference/ (chess-wiki skill): {', '.join(local)}")
        if remote:
            print(f"  only at {WIKI_SITE}<Page>: {', '.join(r[:-3] for r in remote)}")
        print()
    print(f"The full reasoning and the alternatives that lost are in each record. When the item "
          f"is finished: status.py --done {item.id}\n")
    return 0


def summary(items: list[Item]) -> None:
    stages = sorted({i.stage for i in items})
    total_done = 0
    print(f"\nVoyager build status — {STATUS.name}\n")
    for stage in stages:
        members = [i for i in items if i.stage == stage]
        done = sum(1 for i in members if i.status == "done")
        wip = sum(1 for i in members if i.status == "wip")
        total_done += done
        filled = round(20 * done / len(members))
        bar = "#" * filled + "." * (20 - filled)
        extra = f"  ({wip} in progress)" if wip else ""
        print(f"  stage {stage}  {bar}  {done}/{len(members)}{extra}")
    print(f"\n  overall: {total_done}/{len(items)} done ({100 * total_done // len(items)}%)")

    print_ready(ready(items))
    wips = [i for i in items if i.status == "wip"]
    if wips:
        print("\n  in progress:")
        for item in wips:
            print(show(item))
    print("\n  status.py --next [ID] | --ready | --blocked | --stage N | --done <ID>\n")


def set_status(lines: list[str], items: list[Item], item_id: str, state: str) -> int:
    match = next((i for i in items if i.id.lower() == item_id.lower()), None)
    if match is None:
        print(f"unknown item {item_id}", file=sys.stderr)
        return 1
    if match.status == state:
        print(f"{match.id} is already {state}")
        return 0
    if state == "done":
        by_id = {i.id: i for i in items}
        unmet = [b for b in match.blockers if b in by_id and by_id[b].status != "done"]
        if unmet:
            print(
                f"refusing: {match.id} is blocked by {', '.join(unmet)}, which is not done",
                file=sys.stderr,
            )
            return 1
    line = lines[match.line_no]
    head, sep, rest = line.partition("|")
    id_cell, sep2, tail = rest.partition("|")
    old_cell, sep3, remainder = tail.partition("|")
    width = len(old_cell)
    lines[match.line_no] = f"{head}{sep}{id_cell}{sep2}{f' {state} ':<{width}}{sep3}{remainder}"
    STATUS.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{match.id}: {match.status} -> {state}   ({match.title})")
    return 0


def main() -> int:
    args = sys.argv[1:]
    lines, items = load()
    if not items:
        sys.exit(f"{STATUS.name}: no item rows found")

    for state in STATES:
        if f"--{state}" in args:
            i = args.index(f"--{state}")
            if i + 1 >= len(args):
                sys.exit(f"--{state} needs an item id, e.g. --{state} S1.4")
            return set_status(lines, items, args[i + 1], state)

    if "--check" in args:
        problems = check(items)
        for problem in problems:
            print(problem, file=sys.stderr)
        print(f"{len(items)} items checked, {len(problems)} problem(s)")
        return 1 if problems else 0

    if "--next" in args:
        i = args.index("--next")
        named = args[i + 1] if i + 1 < len(args) and not args[i + 1].startswith("--") else None
        return brief(items, named)

    if "--ready" in args:
        print_ready(ready(items))
        print()
        return 0

    if "--blocked" in args:
        rows = blocked(items)
        print(f"\n  blocked ({len(rows)}):")
        for item, unmet in rows:
            print(show(item, f"waiting on {', '.join(unmet)}"))
        print()
        return 0

    if "--stage" in args:
        i = args.index("--stage")
        if i + 1 >= len(args):
            sys.exit("--stage needs a number, e.g. --stage 1")
        stage = int(args[i + 1])
        members = [x for x in items if x.stage == stage]
        if not members:
            sys.exit(f"no stage {stage}")
        done = {x.id for x in items if x.status == "done"}
        print(f"\n  stage {stage}:")
        for item in members:
            unmet = [b for b in item.blockers if b not in done]
            print(show(item, f"waiting on {', '.join(unmet)}" if unmet else ""))
        print()
        return 0

    summary(items)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
