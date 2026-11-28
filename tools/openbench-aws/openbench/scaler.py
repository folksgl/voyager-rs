#!/usr/bin/env python3
"""Voyager's OpenBench scaler and idler (tools/openbench-aws/README.md).

Run every two minutes on the server by `ob-scaler.timer`, from the OpenBench checkout, with
OpenBench's own virtualenv. OpenBench has no API listing its queue, so this reads the database
through Django, the way OpenBench itself does.

Each run:
1. Enforces D-41's cap: an SPRT test that has played OB_MAX_GAMES games without a verdict is
   finished, unresolved (OpenBench caps only fixed-game tests).
2. Sets the worker Auto Scaling group's desired capacity: OB_WORKERS while any test is active,
   0 otherwise.
3. Forgets Machine rows unseen for a day. Every Spot worker registers a new one.
4. Asks for this server to stop, by exiting with status 3, once nothing has been active and
   nobody has used the web UI for OB_IDLE_MINUTES. The systemd unit runs this as the
   `openbench` user (the database's owner) and does the shutdown itself, as root.

Configuration comes from the environment (the systemd unit sets it): OB_ASG, OB_WORKERS,
OB_MAX_GAMES, OB_IDLE_MINUTES, OB_STATE (where the last-activity time is kept), OB_ACCESS_LOG
(gunicorn's access log), AWS_DEFAULT_REGION. OB_DRY_RUN=1 prints instead of acting.
"""

import datetime
import os
import sys
import time

sys.path.insert(0, os.getcwd())
os.environ.setdefault('DJANGO_SETTINGS_MODULE', 'OpenSite.settings')

import django  # noqa: E402

django.setup()

from django.utils import timezone  # noqa: E402

from OpenBench.models import Machine, Test  # noqa: E402

ASG = os.environ.get('OB_ASG', '')
WORKERS = int(os.environ.get('OB_WORKERS', '5'))
MAX_GAMES = int(os.environ.get('OB_MAX_GAMES', '40000'))
IDLE_MINUTES = int(os.environ.get('OB_IDLE_MINUTES', '120'))
STATE = os.environ.get('OB_STATE', '/var/lib/openbench/last-active')
ACCESS_LOG = os.environ.get('OB_ACCESS_LOG', '/var/log/openbench/access.log')
DRY_RUN = os.environ.get('OB_DRY_RUN') == '1'


def log(message):
    print('ob-scaler: %s' % message, flush=True)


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
    log('%d active test(s)' % running)
    set_workers(group, WORKERS if running else 0)

    stale = timezone.now() - datetime.timedelta(days=1)
    forgotten, _ = Machine.objects.filter(updated__lt=stale).delete()
    if forgotten:
        log('forgot %d stale machine(s)' % forgotten)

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
