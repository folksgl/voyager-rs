#!/usr/bin/env bash
# Plays anchor_games.py's matches on one AWS Spot machine (strength calibration v2, D-46).
#
#   anchor_box.sh up        launch the machine (key pair and SSH-only security group made once)
#   anchor_box.sh push      copy the engines, nets, fastchess, Voyager and the run files to it,
#                           with any games already pulled, so finished matches are skipped
#   anchor_box.sh run       check Voyager's bench on the machine, then start the matches
#   anchor_box.sh status    matches finished, the load, the end of the runner's log
#   anchor_box.sh pull      mirror the machine's games, and copy its finished matches to RUN/games
#   anchor_box.sh watch     pull every 3 minutes until every match has finished, then `down`;
#                           after a Spot interruption, `up`, `push` and `run` again (RELAUNCHES)
#   anchor_box.sh down      terminate the machine
#   anchor_box.sh clean     delete the key pair and the security group too
#
# Launching costs money: run `up` and `watch` only with the user's go-ahead. The machine powers
# itself off HOURS after launch whatever happens (instance-initiated shutdown terminates it). A
# Spot interruption terminates it too, and loses only the matches in progress: RUN/games holds
# only finished matches (a match is finished once its .part marker is gone), and `push` sends
# them back so the runner skips them. On 2026-12-07 a c7a.16xlarge was reclaimed after 73
# minutes, before anything had been pulled.
#
# Environment: REGION (us-east-1, whose Spot quota the OpenBench fleet in us-east-2 doesn't
# use), TYPES (instance types to try in order), AZS (zones to try for each, in order; empty lets
# AWS choose; `aws ec2 get-spot-placement-scores` ranks them), HOURS (6), RELAUNCHES (3),
# PARALLEL and CONCURRENCY (8 and 8:
# matches at a time and games per match), BENCH (the Bench: line Voyager must reproduce),
# ANCHORS (../anchors beside voyager-rs: the engines, outside this repository because several
# are GPL), RUN (ANCHORS/run: engines.tsv, pairings.tsv, openings-4ply.pgn) and VOYAGER (the
# binary to play, a plain release build: the levels stop on nodes, so speed doesn't matter).
# The machine runs Ubuntu 26.04 so that binaries built on this workspace's Ubuntu 26.04 run
# unchanged.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
REGION=${REGION:-us-east-1}
TYPES=${TYPES:-"c8a.16xlarge c7a.16xlarge c8a.8xlarge"}
AZS=${AZS:-}
HOURS=${HOURS:-6}
RELAUNCHES=${RELAUNCHES:-3}
PARALLEL=${PARALLEL:-8}
CONCURRENCY=${CONCURRENCY:-8}
ANCHORS=${ANCHORS:-$(cd "$REPO/.." && pwd)/anchors}
RUN=${RUN:-$ANCHORS/run}
VOYAGER=${VOYAGER:-$REPO/target/claude/release/voyager}
BENCH=${BENCH:-$(git -C "$REPO" log -1 --format=%B | sed -n 's/^Bench: //p')}
NAME=voyager-anchors
KEY=$HOME/.ssh/$NAME.pem
STATE=$RUN/box
AMI_PARAM=/aws/service/canonical/ubuntu/server/26.04/stable/current/amd64/hvm/ebs-gp3/ami-id

ec2() { aws ec2 --region "$REGION" "$@"; }
address() { cat "$STATE/address"; }
box() { ssh -i "$KEY" -o UserKnownHostsFile="$STATE/known_hosts" -o StrictHostKeyChecking=accept-new \
            -o ConnectTimeout=10 "ubuntu@$(address)" "$@"; }
# rsync's 24 is "some files vanished": a match finishing during a pull, which the next one gets.
sync() { rsync -az -e "ssh -i $KEY -o UserKnownHostsFile=$STATE/known_hosts -o ConnectTimeout=10" "$@" || [ $? -eq 24 ]; }
alive() {
    [ -f "$STATE/instance" ] || return 1
    case $(ec2 describe-instances --instance-ids "$(cat "$STATE/instance")"             --query 'Reservations[0].Instances[0].State.Name' --output text 2>/dev/null) in
        pending|running) return 0 ;;
        *) return 1 ;;
    esac
}

up() {
    mkdir -p "$STATE"
    if alive; then
        echo "anchor_box: $(cat "$STATE/instance") is still running; run down first" >&2; return 1
    fi
    rm -f "$STATE/instance" "$STATE/address"
    rm -rf "$STATE/mirror"
    if ! ec2 describe-key-pairs --key-names "$NAME" >/dev/null 2>&1; then
        (umask 077; ec2 create-key-pair --key-name "$NAME" --key-type ed25519 \
            --query KeyMaterial --output text > "$KEY")
    fi
    [ -f "$KEY" ] || { echo "anchor_box: key pair $NAME exists but $KEY doesn't; run clean" >&2; return 1; }
    local vpc sg ip ami id="" type az subnet
    vpc=$(ec2 describe-vpcs --filters Name=isDefault,Values=true --query 'Vpcs[0].VpcId' --output text)
    sg=$(ec2 describe-security-groups --filters Name=group-name,Values="$NAME" Name=vpc-id,Values="$vpc" \
        --query 'SecurityGroups[0].GroupId' --output text)
    if [ "$sg" = None ]; then
        sg=$(ec2 create-security-group --group-name "$NAME" --vpc-id "$vpc" \
            --description "SSH to the strength anchor games machine" --query GroupId --output text)
    fi
    ip=$(curl -fsS https://checkip.amazonaws.com)
    ec2 authorize-security-group-ingress --group-id "$sg" --protocol tcp --port 22 \
        --cidr "$ip/32" >/dev/null 2>&1 || true
    ami=$(aws ssm get-parameter --region "$REGION" --name "$AMI_PARAM" --query Parameter.Value --output text)
    for type in $TYPES; do
      for az in ${AZS:-any}; do
        subnet=()
        if [ "$az" != any ]; then
            subnet=(--subnet-id "$(ec2 describe-subnets --filters Name=vpc-id,Values="$vpc" \
                Name=availability-zone,Values="$az" Name=default-for-az,Values=true \
                --query 'Subnets[0].SubnetId' --output text)")
        fi
        if id=$(ec2 run-instances --image-id "$ami" --instance-type "$type" --key-name "$NAME" \
                "${subnet[@]}" --security-group-ids "$sg" --instance-initiated-shutdown-behavior terminate \
                --instance-market-options 'MarketType=spot,SpotOptions={SpotInstanceType=one-time,InstanceInterruptionBehavior=terminate}' \
                --block-device-mappings 'DeviceName=/dev/sda1,Ebs={VolumeSize=30,VolumeType=gp3,DeleteOnTermination=true}' \
                --user-data "$(printf '#!/bin/bash\nshutdown -h +%d\n' $((HOURS * 60)))" \
                --tag-specifications "ResourceType=instance,Tags=[{Key=Name,Value=$NAME},{Key=Project,Value=$NAME}]" \
                    "ResourceType=volume,Tags=[{Key=Project,Value=$NAME}]" \
                --query 'Instances[0].InstanceId' --output text); then
            echo "anchor_box: launched $id ($type, $az)"; break 2
        fi
        id=""
      done
    done
    [ -n "$id" ] || { echo "anchor_box: no instance type launched" >&2; return 1; }
    echo "$id" > "$STATE/instance"
    ec2 wait instance-running --instance-ids "$id"
    ec2 describe-instances --instance-ids "$id" --query 'Reservations[0].Instances[0].PublicIpAddress' \
        --output text > "$STATE/address"
    rm -f "$STATE/known_hosts"
    for _ in $(seq 60); do box true 2>/dev/null && { echo "anchor_box: $(address) is up"; return; }; sleep 5; done
    echo "anchor_box: no SSH after 5 minutes" >&2; return 1
}

push() {
    # lc0 links the unversioned libz.so, which only zlib's development package installs.
    box 'mkdir -p anchors/lc0/build anchors/nets anchors/morlock/bin anchors/bin anchors/run/games &&
         L=/usr/lib/x86_64-linux-gnu; [ -e $L/libz.so ] || sudo ln -s libz.so.1 $L/libz.so'
    sync "$ANCHORS/lc0/build/lc0" "ubuntu@$(address):anchors/lc0/build/"
    sync "$ANCHORS/nets/" "ubuntu@$(address):anchors/nets/"
    sync "$ANCHORS"/morlock/bin/{sargon,turochamp,bernstein} "ubuntu@$(address):anchors/morlock/bin/"
    sync "$ANCHORS/lc0-sample-uci.py" "ubuntu@$(address):anchors/"
    sync "$(command -v fastchess)" "ubuntu@$(address):anchors/bin/"
    sync "$VOYAGER" "ubuntu@$(address):anchors/run/voyager"
    sync "$HERE/anchor_games.py" "$RUN/engines.tsv" "$RUN/pairings.tsv" "$RUN/openings-4ply.pgn" \
        "ubuntu@$(address):anchors/run/"
    if [ -d "$RUN/games" ]; then sync "$RUN/games/" "ubuntu@$(address):anchors/run/games/"; fi
    echo "anchor_box: pushed"
}

run() {
    local nodes
    nodes=$(box 'anchors/run/voyager bench 2>&1' | sed -n 's/^Nodes searched: //p')
    if [ "$nodes" != "$BENCH" ]; then
        echo "anchor_box: Voyager's bench on the machine is '$nodes', expected '$BENCH'" >&2; return 1
    fi
    # The braces background only the runner, whose streams all go to run.log, so SSH returns.
    box "cd anchors/run && { ANCHORS=\$HOME/anchors VOYAGER=\$HOME/anchors/run/voyager PATH=\$HOME/anchors/bin:\$PATH \
        nohup python3 anchor_games.py run engines.tsv pairings.tsv games --openings openings-4ply.pgn \
        --parallel $PARALLEL --concurrency $CONCURRENCY > run.log 2>&1 < /dev/null & } && echo started"
}

status() {
    box "cd anchors/run && echo \"\$(ls games/*.pgn 2>/dev/null | wc -l) matches started, \$(ls games/*.part 2>/dev/null | wc -l) in progress, of \$(wc -l < pairings.tsv)\"; uptime; tail -3 run.log"
}

pull() {
    mkdir -p "$RUN/games" "$STATE/mirror"
    sync --delete "ubuntu@$(address):anchors/run/games/" "$STATE/mirror/" || return 1
    sync "ubuntu@$(address):anchors/run/run.log" "$RUN/" || return 1
    local f copied=0
    for f in "$STATE"/mirror/*.pgn; do
        [ -e "$f" ] && [ ! -e "$f.part" ] || continue
        if ! cmp -s "$f" "$RUN/games/${f##*/}"; then
            cp -p "$f" "$f.log" "$RUN/games/" && copied=$((copied + 1))
        fi
    done
    echo "anchor_box: $copied finished matches copied; $(ls "$RUN"/games/*.pgn 2>/dev/null | wc -l) in $RUN/games"
}

watch() {
    local relaunches=0 replays=0 state
    if ! alive; then
        echo "anchor_box: $(date -u +%H:%M) launching"
        { up && push && run; } || return 1
    fi
    while :; do
        if ! alive; then
            relaunches=$((relaunches + 1))
            if [ "$relaunches" -gt "$RELAUNCHES" ]; then
                echo "anchor_box: the machine is gone and $RELAUNCHES relaunches are used up" >&2; return 1
            fi
            echo "anchor_box: $(date -u +%H:%M) the machine is gone; relaunch $relaunches of $RELAUNCHES"
            if ! { up && push && run; }; then sleep 120; fi
            continue
        fi
        pull || true
        state=$(box 'pgrep -f "[a]nchor_games.py run" >/dev/null && echo running || echo idle' 2>/dev/null) \
            || state=unreachable
        if [ "$state" = idle ]; then
            pull || true
            if box 'ls anchors/run/games/*.part' >/dev/null 2>&1; then
                replays=$((replays + 1))
                if [ "$replays" -gt 2 ]; then echo "anchor_box: matches keep failing" >&2; return 1; fi
                echo "anchor_box: replaying the matches that failed"; run || return 1; sleep 30
                continue
            fi
            echo "anchor_box: every match has finished"; down; return 0
        fi
        sleep 180
    done
}

down() {
    [ -f "$STATE/instance" ] || { echo "anchor_box: no instance recorded"; return; }
    ec2 terminate-instances --instance-ids "$(cat "$STATE/instance")" >/dev/null
    ec2 wait instance-terminated --instance-ids "$(cat "$STATE/instance")"
    echo "anchor_box: terminated $(cat "$STATE/instance")"
    rm -f "$STATE/instance" "$STATE/address"
}

clean() {
    down
    local sg
    sg=$(ec2 describe-security-groups --filters Name=group-name,Values="$NAME" --query 'SecurityGroups[0].GroupId' --output text)
    [ "$sg" = None ] || ec2 delete-security-group --group-id "$sg"
    ec2 delete-key-pair --key-name "$NAME" >/dev/null
    rm -f "$KEY"
    echo "anchor_box: key pair and security group deleted"
}

case "${1:-}" in
    up|push|run|status|pull|watch|down|clean) "$1" ;;
    *) sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
