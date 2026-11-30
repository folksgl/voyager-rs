#!/usr/bin/env python3
"""Voyager's OpenBench scaler and idler (tools/openbench-aws/README.md).

Run every two minutes on the server by `ob-scaler.timer`, from the OpenBench checkout, with
OpenBench's own virtualenv. OpenBench has no API listing its queue, so this reads the database
through Django, the way OpenBench itself does.

Each run:
1. Enforces D-41's cap: an SPRT test that has played `max_games` games without a verdict is
   finished, unresolved (OpenBench caps only fixed-game tests).
2. Keeps the spend ledger: the workers' vCPU-hours since the last run are added to the month's
   total (SPEND, a JSON file next to OB_STATE), and priced at `price_vcpu_h`.
3. Sets the worker Auto Scaling group's desired capacity: `workers` while any test is active and
   neither spend cap is reached, 0 otherwise. A test held by a cap stays queued, and doesn't keep
   the server awake.
4. Forgets Machine rows unseen for a day that no result refers to. Every Spot worker registers a
   new one. OpenBench protects a machine with results (`Result.machine` is PROTECT), and trying
   to delete one raised and killed the run before the idle check, so the server never stopped.
5. Asks for this server to stop, by exiting with status 3, once nothing has been active and
   nobody has used the web UI for OB_IDLE_MINUTES. The systemd unit runs this as the
   `openbench` user (the database's owner) and does the shutdown itself, as root.

Configuration comes from `scaler.json` beside this file (uploaded by Terraform with the rest of
`openbench/`, copied here by `ob reconfigure`): `workers`, `max_games`, `price_vcpu_h`,
`monthly_cap_usd`, `window_cap_usd`, `window_start` (YYYY-MM) and `vcpus` (per instance type).
A cap of 0 or a missing one means no cap. Without `scaler.json`, the environment supplies
`workers` and `max_games` as OB_WORKERS and OB_MAX_GAMES, and no cap applies. The environment
(the systemd unit) also sets OB_ASG, OB_IDLE_MINUTES, OB_STATE (where the last-activity time is
kept), OB_ACCESS_LOG (gunicorn's access log) and AWS_DEFAULT_REGION. OB_DRY_RUN=1 prints instead
of acting, and leaves the ledger as it was.
"""

import datetime
import json
import os
import sys
import time

sys.path.insert(0, os.getcwd())
os.environ.setdefault('DJANGO_SETTINGS_MODULE', 'OpenSite.settings')

import django  # noqa: E402

django.setup()

from django.utils import timezone  # noqa: E402

from OpenBench.models import Machine, Test  # noqa: E402

CONFIG_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'scaler.json')
ASG = os.environ.get('OB_ASG', '')
IDLE_MINUTES = int(os.environ.get('OB_IDLE_MINUTES', '120'))
STATE = os.environ.get('OB_STATE', '/var/lib/openbench/last-active')
SPEND = os.path.join(os.path.dirname(STATE), 'spend.json')
ACCESS_LOG = os.environ.get('OB_ACCESS_LOG', '/var/log/openbench/access.log')
DRY_RUN = os.environ.get('OB_DRY_RUN') == '1'

# A gap between runs longer than this (a stopped server, a missed timer) counts as this long:
# the timer runs every two minutes, and a stopped server has no workers.
MAX_GAP_SECONDS = 600
# vCPUs for an instance type the configuration doesn't list: the largest worker type's.
DEFAULT_VCPUS = 48


def log(message):
    print('ob-scaler: %s' % message, flush=True)


def load_config():
    try:
        with open(CONFIG_PATH) as handle:
            return json.load(handle)
    except FileNotFoundError:
        return {}
    except (OSError, ValueError) as error:
        log('%s is unreadable (%s): using the environment, with no spend cap' % (CONFIG_PATH, error))
        return {}


CONFIG = load_config()
WORKERS = int(CONFIG.get('workers', os.environ.get('OB_WORKERS', '5')))
MAX_GAMES = int(CONFIG.get('max_games', os.environ.get('OB_MAX_GAMES', '40000')))
PRICE = float(CONFIG.get('price_vcpu_h', 0.015))
MONTHLY_CAP = float(CONFIG.get('monthly_cap_usd', 0))
WINDOW_CAP = float(CONFIG.get('window_cap_usd', 0))
WINDOW_START = str(CONFIG.get('window_start', '0000-00'))
VCPUS = CONFIG.get('vcpus', {})


def enforce_cap(active):
    for test in active.filter(test_mode='SPRT', games__gte=MAX_GAMES):
        log('test %d reached %d games without a verdict: finishing it' % (test.id, test.games))
        if not DRY_RUN:
            test.finished = True
            test.save(update_fields=['finished'])


def worker_group():
    """The worker Auto Scaling group's description, or None without OB_ASG."""
    if not ASG:
        return None
    import boto3

    groups = boto3.client('autoscaling').describe_auto_scaling_groups(AutoScalingGroupNames=[ASG])
    return groups['AutoScalingGroups'][0]


def set_workers(group, count):
    if group is None:
        log('no OB_ASG: not scaling')
        return
    if group['DesiredCapacity'] == count:
        return
    log('workers %d -> %d' % (group['DesiredCapacity'], count))
    if not DRY_RUN:
        import boto3

        boto3.client('autoscaling').set_desired_capacity(
            AutoScalingGroupName=ASG, DesiredCapacity=count, HonorCooldown=False)


def fleet_vcpus(group):
    """vCPUs of every instance the group still lists. Pending and terminating ones count too,
    which can only overstate the spend."""
    if group is None:
        return 0
    return sum(int(VCPUS.get(i.get('InstanceType', ''), DEFAULT_VCPUS)) for i in group['Instances'])


def read_ledger():
    try:
        with open(SPEND) as handle:
            ledger = json.load(handle)
    except (OSError, ValueError):
        ledger = {}
    ledger.setdefault('months', {})
    return ledger


def record_spend(group, now):
    """Adds the fleet's vCPU-hours since the last run to the month, and returns the estimated
    spend this month and since `window_start`, in dollars.

    Each interval is charged at the larger of the vCPU counts seen at its two ends, so a fleet
    that starts or stops between runs is charged for the whole interval."""
    ledger = read_ledger()
    vcpus = fleet_vcpus(group)
    elapsed = min(max(now - float(ledger.get('last', now)), 0.0), MAX_GAP_SECONDS)
    rate = max(vcpus, int(ledger.get('vcpus', 0)))
    month = time.strftime('%Y-%m', time.gmtime(now))
    months = ledger['months']
    months[month] = months.get(month, 0.0) + rate * elapsed / 3600.0
    ledger.update(last=now, vcpus=vcpus)
    if not DRY_RUN:
        os.makedirs(os.path.dirname(SPEND), exist_ok=True)
        with open(SPEND + '.tmp', 'w') as handle:
            json.dump(ledger, handle, indent=1, sort_keys=True)
        os.replace(SPEND + '.tmp', SPEND)
    window = sum(hours for m, hours in months.items() if m >= WINDOW_START)
    return months[month] * PRICE, window * PRICE, vcpus


def spend_capped(month_usd, window_usd):
    """Why the fleet must stay at 0, or None."""
    if MONTHLY_CAP > 0 and month_usd >= MONTHLY_CAP:
        return 'this month $%.2f >= cap $%.2f' % (month_usd, MONTHLY_CAP)
    if WINDOW_CAP > 0 and window_usd >= WINDOW_CAP:
        return 'since %s $%.2f >= cap $%.2f' % (WINDOW_START, window_usd, WINDOW_CAP)
    return None


def last_ui_request():
    try:
        return os.path.getmtime(ACCESS_LOG)
    except OSError:
        return 0.0


def mark_active(now):
    os.makedirs(os.path.dirname(STATE), exist_ok=True)
    with open(STATE, 'w') as handle:
        handle.write('%d\n' % now)


def last_active():
    try:
        with open(STATE) as handle:
            return float(handle.read().strip())
    except (OSError, ValueError):
        return time.time()


def main():
    now = time.time()
    active = Test.objects.filter(approved=True, finished=False, deleted=False)
    enforce_cap(active)
    running = active.count()
    group = worker_group()
    month_usd, window_usd, vcpus = record_spend(group, now)
    capped = spend_capped(month_usd, window_usd)
    log('%d active test(s)' % running)
    if vcpus or capped:
        log('spend estimate at $%.4f/vCPU-h: this month $%.2f, since %s $%.2f'
            % (PRICE, month_usd, WINDOW_START, window_usd))
    if capped and running:
        log('spend cap reached (%s): holding the workers at 0' % capped)
        running = 0
    set_workers(group, WORKERS if running else 0)

    stale = timezone.now() - datetime.timedelta(days=1)
    try:
        # `machine` is Result.machine's related_name: only machines no result refers to.
        forgotten, _ = Machine.objects.filter(updated__lt=stale, machine__isnull=True).delete()
        if forgotten:
            log('forgot %d stale machine(s)' % forgotten)
    except Exception as error:  # never let housekeeping block the idle check below
        log('could not forget stale machines: %s' % error)

    # Every request writes the access log, workers' included, so it counts as a person using
    # the web UI only while no worker is up.
    workers_up = bool(group and group['Instances'])
    if running or (not workers_up and last_ui_request() > last_active()):
        mark_active(now)
    idle = (now - last_active()) / 60
    if idle >= IDLE_MINUTES:
        log('idle %.0f min: stopping the server' % idle)
        if not DRY_RUN:
            sys.exit(3)


if __name__ == '__main__':
    main()
