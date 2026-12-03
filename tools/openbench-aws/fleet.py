#!/usr/bin/env python3
"""What the Spot worker fleet did: capacity reached, evictions and start-up time.

usage: fleet.py HOURS ASG_NAME [GAMES_FILE]      (`ob fleet [HOURS]` runs it)

Reads CloudTrail (90 days back, up to 15 minutes late) and the worker group's activity log through
the aws CLI. GAMES_FILE, which `ob fleet` gets from the server's access log, has one line per worker
start: IP, time of its first request, time of its first game.
"""
import json
import re
import subprocess
import sys
from collections import Counter, defaultdict
from datetime import datetime, timedelta, timezone


def aws(*args):
    out = subprocess.run(["aws", *args, "--output", "json"], capture_output=True, text=True, check=True)
    return json.loads(out.stdout or "{}")


def when(text):
    return datetime.fromisoformat(text.replace("Z", "+00:00")).timestamp()


def vcpus(instance_type):
    """Every Nxlarge has 4N vCPUs, as in scaler.py and main.tf."""
    return 4 * int(instance_type.split(".")[1].removesuffix("xlarge"))


def events(name, since):
    reply = aws("cloudtrail", "lookup-events", "--start-time", since, "--lookup-attributes",
                f"AttributeKey=EventName,AttributeValue={name}", "--max-items", "20000")
    return [json.loads(e["CloudTrailEvent"]) for e in reply.get("Events", [])]


def instance_ids(event):
    items = (event.get("requestParameters") or {}).get("instancesSet") or {}
    return [i["instanceId"] for i in items.get("items", [])]


def quantile(values, q):
    return sorted(values)[int(q * (len(values) - 1))]


def main():
    hours, asg = float(sys.argv[1]), sys.argv[2]
    begin = datetime.now(timezone.utc) - timedelta(hours=hours)
    since, now = begin.strftime("%FT%TZ"), datetime.now(timezone.utc).timestamp()

    group = aws("autoscaling", "describe-auto-scaling-groups", "--auto-scaling-group-names", asg)
    target = group["AutoScalingGroups"][0]["MaxSize"]
    project = asg.removesuffix("-workers")

    workers, failures = {}, Counter()
    for e in events("RunInstances", since):
        if e.get("errorCode"):
            failures[e["errorCode"].split(".")[-1]] += 1
            continue
        for i in (e.get("responseElements") or {}).get("instancesSet", {}).get("items", []):
            tags = {t["key"]: t["value"] for t in (i.get("tagSet") or {}).get("items", [])}
            if tags.get("Name") == f"{project}-worker" or tags.get("aws:autoscaling:groupName") == asg:
                workers[i["instanceId"]] = (i["instanceType"], i["placement"]["availabilityZone"],
                                            when(e["eventTime"]), i.get("privateIpAddress"))
    evicted = {i: when(e["eventTime"]) for e in events("BidEvictedEvent", since)
               for i in e["serviceEventDetails"]["instanceIdSet"] if i in workers}
    ended = {i: when(e["eventTime"]) for e in events("TerminateInstances", since) for i in instance_ids(e)}
    rebalanced = 0
    for a in aws("autoscaling", "describe-scaling-activities", "--auto-scaling-group-name", asg,
                 "--max-items", "5000")["Activities"]:
        found = re.search(r"i-[0-9a-f]+", a["Description"])
        if found and a["Description"].startswith("Terminating") and "balance instances in zones" in a["Cause"]:
            rebalanced += found.group() in workers and found.group() not in evicted
    if not workers:
        print(f"no workers launched in the last {hours:g} h")
        return

    life = {i: (w[2], evicted.get(i) or ended.get(i) or now) for i, w in workers.items()}
    inst_hours = sum(e - s for s, e in life.values()) / 3600
    core_hours = sum((e - s) * vcpus(workers[i][0]) for i, (s, e) in life.items()) / 3600
    up, last = 0.0, 0.0  # hours with at least one worker
    for s, e in sorted(life.values()):
        up += max(0.0, e - max(s, last)) / 3600
        last = max(last, e)
    print(f"last {hours:g} h: {len(workers)} workers launched, {len(evicted)} evicted by AWS, "
          f"{rebalanced} ended by zone rebalancing")
    print(f"average {core_hours / up:.0f} of {target} vCPUs over the {up:.1f} h with any worker up "
          f"({core_hours:.0f} vCPU-hours)")
    print(f"{len(evicted) / inst_hours:.2f} evictions per instance-hour; median worker life "
          f"{quantile([(e - s) / 60 for s, e in life.values()], 0.5):.0f} min")
    print("failed launches: " + (", ".join(f"{n} {k}" for k, n in failures.most_common()) or "none"))

    pools = defaultdict(lambda: [0, 0, 0.0])
    for i, (kind, zone, start, _) in workers.items():
        row = pools[kind, zone]
        row[0] += 1
        row[1] += i in evicted
        row[2] += (life[i][1] - start) / 3600
    print(f"\n{'pool':26} {'launched':>8} {'evicted':>8} {'hours':>7}")
    for (kind, zone), (n, x, h) in sorted(pools.items(), key=lambda p: -p[1][2]):
        print(f"{zone + ' ' + kind:26} {n:8} {x:8} {h:7.1f}")

    if len(sys.argv) > 3:
        starts = defaultdict(list)
        for line in open(sys.argv[3]):
            f = line.split()
            if len(f) == 3 and re.fullmatch(r"[\d.]+", f[0]) and float(f[2]) > 0:
                starts[f[0]].append((float(f[1]), float(f[2])))
        delays = []
        for i, (_, _, start, ip) in workers.items():
            games = [g for s, g in starts[ip] if start <= s <= life[i][1] + 60]
            if games:
                delays.append((min(games) - start) / 60)
        if delays:
            print(f"\nlaunch to first game: median {quantile(delays, 0.5):.1f} min, "
                  f"90th percentile {quantile(delays, 0.9):.1f} min ({len(delays)} workers)")


if __name__ == "__main__":
    main()
