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
3. Sets the worker Auto Scaling group's desired capacity: `target_vcpus` while any test is active
   and neither a spend cap nor the run budget is reached, 0 otherwise. The group's capacity is in
   vCPUs: each instance type weighs its vCPU count. A test held by a cap stays queued, and doesn't
   keep the server awake.
4. Forgets Machine rows unseen for a day that no result refers to. Every Spot worker registers a
   new one. OpenBench protects a machine with results (`Result.machine` is PROTECT), and trying
   to delete one raised and killed the run before the idle check, so the server never stopped.
5. Sends an email, through the SNS topic named in the `alerts_param` parameter, when a cap or the
   run budget holds the fleet, a worker reports an engine error (crash, illegal move, time loss,
   build failure, wrong bench), or the last active test finishes.
6. Asks for this server to stop, by exiting with status 3, once nothing has been active and
   nobody has used the web UI for OB_IDLE_MINUTES. The systemd unit runs this as the
   `openbench` user (the database's owner) and does the shutdown itself, as root.

The run budget (`ob budget USD`, BUDGET beside the ledger) is a spending stop for the tests queued
now. It starts counting when it's set, and clears itself once the queue empties.

Configuration comes from `scaler.json` beside this file (uploaded by Terraform with the rest of
`openbench/`, copied here by `ob reconfigure`): `target_vcpus`, `max_games`, `price_vcpu_h`,
`monthly_cap_usd`, `window_cap_usd`, `window_start` (YYYY-MM) and `alerts_param`. A cap of 0 or a
missing one means no cap. Without `scaler.json` no cap can be checked, so no workers start. The
environment (the systemd unit) sets OB_ASG, OB_IDLE_MINUTES, OB_STATE (where the last-activity
time is kept), OB_ACCESS_LOG (gunicorn's access log) and AWS_DEFAULT_REGION. OB_DRY_RUN=1 prints
instead of acting, and leaves the ledger as it was.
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

from django.db.models import Q, Sum  # noqa: E402
from django.utils import timezone  # noqa: E402

from OpenBench.models import LogEvent, Machine, Result, Test  # noqa: E402

CONFIG_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'scaler.json')
ASG = os.environ.get('OB_ASG', '')
IDLE_MINUTES = int(os.environ.get('OB_IDLE_MINUTES', '120'))
STATE = os.environ.get('OB_STATE', '/var/lib/openbench/last-active')
SPEND = os.path.join(os.path.dirname(STATE), 'spend.json')
BUDGET = os.path.join(os.path.dirname(STATE), 'run-budget.json')
ALERTS = os.path.join(os.path.dirname(STATE), 'alerts.json')
ACCESS_LOG = os.environ.get('OB_ACCESS_LOG', '/var/log/openbench/access.log')
DRY_RUN = os.environ.get('OB_DRY_RUN') == '1'

# A gap between runs longer than this (a stopped server, a missed timer) counts as this long:
# the timer runs every two minutes, and a stopped server has no workers.
MAX_GAP_SECONDS = 600
# vCPUs for an instance type whose name doesn't say: the largest worker type's.
DEFAULT_VCPUS = 96


def log(message):
    print('ob-scaler: %s' % message, flush=True)


def load_config():
    try:
        with open(CONFIG_PATH) as handle:
            return json.load(handle)
    except FileNotFoundError:
        return {}
    except (OSError, ValueError) as error:
        log('%s is unreadable (%s): no workers will start' % (CONFIG_PATH, error))
        return {}


CONFIG = load_config()
# No configuration means no fleet: without scaler.json there is no spend cap either.
TARGET_VCPUS = int(CONFIG.get('target_vcpus', 0))
MAX_GAMES = int(CONFIG.get('max_games', os.environ.get('OB_MAX_GAMES', '40000')))
PRICE = float(CONFIG.get('price_vcpu_h', 0.015))
MONTHLY_CAP = float(CONFIG.get('monthly_cap_usd', 0))
WINDOW_CAP = float(CONFIG.get('window_cap_usd', 0))
WINDOW_START = str(CONFIG.get('window_start', '0000-00'))
ALERTS_PARAM = str(CONFIG.get('alerts_param', ''))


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


def vcpus_of(instance_type):
    """vCPUs from the type's name: every Nxlarge has 4N (c8a.12xlarge has 48). The weights in
    main.tf come from the same rule."""
    size = instance_type.partition('.')[2]
    count = size[:-len('xlarge')] if size.endswith('xlarge') else ''
    return 4 * int(count) if count.isdigit() else DEFAULT_VCPUS


def set_workers(group, count):
    if group is None:
        log('no OB_ASG: not scaling')
        return
    if group['DesiredCapacity'] == count:
        return
    log('worker vCPUs %d -> %d' % (group['DesiredCapacity'], count))
    if not DRY_RUN:
        import boto3

        boto3.client('autoscaling').set_desired_capacity(
            AutoScalingGroupName=ASG, DesiredCapacity=count, HonorCooldown=False)


def fleet_vcpus(group):
    """vCPUs of every instance the group still lists. Pending and terminating ones count too,
    which can only overstate the spend."""
    if group is None:
        return 0
    return sum(vcpus_of(i.get('InstanceType', '')) for i in group['Instances'])


def read_ledger():
    try:
        with open(SPEND) as handle:
            ledger = json.load(handle)
    except (OSError, ValueError):
        ledger = {}
    ledger.setdefault('months', {})
    return ledger


def record_spend(group, now):
    """Adds the fleet's vCPU-hours since the last run to the month. Returns the estimated spend
    this month and since `window_start`, in dollars, the fleet's vCPUs now, and every vCPU-hour
    recorded.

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
    return months[month] * PRICE, window * PRICE, vcpus, sum(months.values())


def write_json(path, value):
    with open(path + '.tmp', 'w') as handle:
        json.dump(value, handle, indent=1, sort_keys=True)
    os.replace(path + '.tmp', path)


def read_json(path):
    try:
        with open(path) as handle:
            return json.load(handle)
    except (OSError, ValueError):
        return None


def budget_reached(budget, vcpu_hours, price):
    """Why the run budget {usd, start} must hold the fleet, or None. `start` is the ledger's
    vCPU-hour total when it was set."""
    spent = (vcpu_hours - float(budget['start'])) * price
    if spent >= float(budget['usd']):
        return 'run budget: $%.2f spent of $%.2f' % (spent, float(budget['usd']))
    return None


def run_budget(running, vcpu_hours):
    """Why the run budget holds the fleet, or None. The budget arms at the first active test,
    and is removed once the queue empties after that, so it can't hold the next run."""
    budget = read_json(BUDGET)
    if not budget:
        return None
    if running and not budget.get('armed'):
        budget['armed'] = True
        if not DRY_RUN:
            write_json(BUDGET, budget)
    elif not running and budget.get('armed'):
        log('the queue is empty: clearing the run budget')
        if not DRY_RUN:
            os.remove(BUDGET)
        return None
    return budget_reached(budget, vcpu_hours, PRICE)


def spend_capped(month_usd, window_usd):
    """Why the fleet must stay at 0, or None."""
    if MONTHLY_CAP > 0 and month_usd >= MONTHLY_CAP:
        return 'this month $%.2f >= cap $%.2f' % (month_usd, MONTHLY_CAP)
    if WINDOW_CAP > 0 and window_usd >= WINDOW_CAP:
        return 'since %s $%.2f >= cap $%.2f' % (WINDOW_START, window_usd, WINDOW_CAP)
    return None


def alert(subject, body):
    """Emails the alerts topic's subscribers. Never raises: an alert must not stop the scaler."""
    log('alert: %s' % subject)
    if DRY_RUN or not ALERTS_PARAM:
        return
    try:
        import boto3

        topic = boto3.client('ssm').get_parameter(Name=ALERTS_PARAM)['Parameter']['Value']
        boto3.client('sns').publish(TopicArn=topic, Subject=subject[:100], Message=body)
    except Exception as error:
        log('could not send the alert: %s' % error)


def engine_errors():
    """Per test, the crashes and time losses its workers have reported."""
    rows = Result.objects.filter(Q(crashes__gt=0) | Q(timeloss__gt=0)).values('test_id') \
        .annotate(crashes=Sum('crashes'), timeloss=Sum('timeloss'))
    return {str(r['test_id']): [r['crashes'], r['timeloss']] for r in rows}


def send_alerts(running, held, now):
    """Alerts on what changed since the last run. The first run only records where things stand."""
    old = read_json(ALERTS)
    last = LogEvent.objects.order_by('-id').values_list('id', flat=True).first() or 0
    new = {'event': last, 'errors': engine_errors(), 'held': held or '', 'running': running,
           'since': old.get('since', now) if old and old.get('running') else now}
    if old:
        problems = ['test %d, machine %d: %s (log: Media/%s)' % (e.test_id, e.machine_id, e.summary, e.log_file or '-')
                    for e in LogEvent.objects.filter(id__gt=old['event']).exclude(machine_id=0).order_by('id')]
        # A crash can be counted without an event: the worker's report of it can be lost.
        for test, counts in new['errors'].items():
            if any(n > o for n, o in zip(counts, old['errors'].get(test, [0, 0]))):
                problems.append('test %s: %d crash(es) and %d time loss(es) in total' % (test, *counts))
        if problems:
            alert('OpenBench: engine errors', '\n'.join(problems) +
                  "\n\nThe broken games and the workers' logs are under worker-logs/ in the OpenBench bucket.")
        if held and not old['held']:
            alert('OpenBench fleet held: spending stop', '%s.\nQueued tests wait. Raise the cap in '
                  'scaler.json, or run `ob budget off` for the run budget.' % held)
        if old['running'] and not running:
            finished = Test.objects.filter(finished=True, deleted=False,
                                           updated__gte=datetime.datetime.fromtimestamp(old['since'], datetime.timezone.utc))
            alert('OpenBench: all tests finished', '\n'.join(
                'test %d, %s against %s: %d games, W %d L %d D %d'
                % (t.id, t.dev.name, t.base.name, t.games, t.wins, t.losses, t.draws) for t in finished.order_by('id')))
    if not DRY_RUN:
        write_json(ALERTS, new)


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
    month_usd, window_usd, vcpus, vcpu_hours = record_spend(group, now)
    capped = spend_capped(month_usd, window_usd) or run_budget(running, vcpu_hours)
    log('%d active test(s)' % running)
    if vcpus or capped:
        log('spend estimate at $%.4f/vCPU-h: this month $%.2f, since %s $%.2f'
            % (PRICE, month_usd, WINDOW_START, window_usd))
    if capped and running:
        log('spend cap reached (%s): holding the workers at 0' % capped)
    wanted = running if not capped else 0
    set_workers(group, TARGET_VCPUS if wanted else 0)
    try:
        send_alerts(running, capped if running else None, now)
    except Exception as error:  # an alert must never block the idle check below
        log('could not check for alerts: %s' % error)
    running = wanted

    stale = timezone.now() - datetime.timedelta(days=1)
    try:
        # `machine` is Result.machine's related_name: only machines no result refers to.
        unused = Machine.objects.filter(updated__lt=stale, machine__isnull=True)
        forgotten = unused.count() if DRY_RUN else unused.delete()[0]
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
