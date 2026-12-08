#!/usr/bin/env bash
# Runs one strength-calibration job on an AWS Spot machine (strength calibration v2, D-46).
#
#   strength_box.sh up        launch the machine (key pair and SSH-only security group made once)
#   strength_box.sh push      copy the job's programs and input to it, with any output already
#                             pulled, so the job resumes where it stopped
#   strength_box.sh run       check the engine's bench on the machine, then start the job
#   strength_box.sh status    the job's progress, the load, the end of its log
#   strength_box.sh pull      copy the job's finished output back
#   strength_box.sh watch     pull every 3 minutes until the job has finished, then `down`; after a
#                             Spot interruption, `up`, `push` and `run` again, until DEADLINE
#   strength_box.sh down      terminate the machine
#   strength_box.sh clean     delete the key pair and the security group too
#
# JOB is one of:
#   anchors  anchor_games.py's matches (Phase 3): ANCHORS/run/{engines,pairings}.tsv and
#            openings-4ply.pgn in, ANCHORS/run/games out (a match is finished once its .part
#            marker is gone)
#   labels   label.py, Stockfish's verdict on every legal move (Phase 2): DATA/positions.tsv in,
#            DATA/labels-SLOT.jsonl out
#   log      examples/strength_log, Voyager's strength search (Phase 2): DATA/log-positions.tsv
#            in, DATA/log-SLOT.jsonl out
# For labels and log, PARTS machines can share the input: machine SLOT (1..PARTS) takes every
# PARTS-th row, starting at its slot, and its own state directory, so each runs its own `watch`.
# label.py and strength_log resume from their output, so after an interruption only the positions
# in flight are redone.
#
# Launching costs money: run `up` and `watch` only with the user's go-ahead. The machine powers
# itself off HOURS after launch whatever happens (instance-initiated shutdown terminates it), and
# `watch` relaunches only until DEADLINE hours after it started, so one slot's machine time is
# bounded by about DEADLINE hours. On 2026-12-07 a c7a.16xlarge was reclaimed after 73 minutes,
# before anything had been pulled: hence the pulls every 3 minutes.
#
# Environment: REGION (us-east-1, whose Spot quota the OpenBench fleet in us-east-2 doesn't use),
# TYPES (instance types to try in order), AZS (zones to try for each, in order; empty lets AWS
# choose; `aws ec2 get-spot-placement-scores` ranks them), HOURS and DEADLINE (6 and 6 for
# anchors, 16 and 16 otherwise), RELAUNCHES (5), SLOT and PARTS (1 and 1), PARALLEL and
# CONCURRENCY (anchors: 8 matches at a time, 8 games each), BENCH (the Bench: line Voyager must
# reproduce), ANCHORS (../anchors beside voyager-rs: the bots' engines, outside this repository
# because several are GPL), RUN (ANCHORS/run), DATA (../training/data/strength/v2), VOYAGER and
# STRENGTH_LOG (plain release builds), STOCKFISH (the labelling oracle, ../stockfish). The machine
# runs Ubuntu 26.04 so that binaries built on this workspace's Ubuntu 26.04 run unchanged.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
CHESS=$(cd "$REPO/.." && pwd)
JOB=${JOB:-anchors}
case $JOB in anchors) LONG=6 ;; labels|log) LONG=16 ;; *) echo "strength_box: JOB is anchors, labels or log" >&2; exit 2 ;; esac
REGION=${REGION:-us-east-1}
TYPES=${TYPES:-"c8a.16xlarge c7a.16xlarge m7a.16xlarge c8a.8xlarge"}
AZS=${AZS:-}
HOURS=${HOURS:-$LONG}
DEADLINE=${DEADLINE:-$LONG}
RELAUNCHES=${RELAUNCHES:-5}
SLOT=${SLOT:-1}
PARTS=${PARTS:-1}
PARALLEL=${PARALLEL:-8}
CONCURRENCY=${CONCURRENCY:-8}
ANCHORS=${ANCHORS:-$CHESS/anchors}
RUN=${RUN:-$ANCHORS/run}
DATA=${DATA:-$CHESS/training/data/strength/v2}
VOYAGER=${VOYAGER:-$REPO/target/claude/release/voyager}
STRENGTH_LOG=${STRENGTH_LOG:-$REPO/target/claude/release/examples/strength_log}
STOCKFISH=${STOCKFISH:-$CHESS/stockfish/stockfish-linux-x86-64-universal}
BENCH=${BENCH:-$(git -C "$REPO" log -1 --format=%B | sed -n 's/^Bench: //p')}
NAME=voyager-strength
KEY=$HOME/.ssh/$NAME.pem
if [ "$JOB" = anchors ]; then STATE=$RUN/box; else STATE=$DATA/box-$JOB-$SLOT; fi
AMI_PARAM=/aws/service/canonical/ubuntu/server/26.04/stable/current/amd64/hvm/ebs-gp3/ami-id

say() { echo "strength_box[$JOB $SLOT]: $*"; }
ec2() { aws ec2 --region "$REGION" "$@"; }
address() { cat "$STATE/address"; }
remote() { echo "ubuntu@$(address):$1"; }
box() { ssh -i "$KEY" -o UserKnownHostsFile="$STATE/known_hosts" -o StrictHostKeyChecking=accept-new \
            -o ConnectTimeout=10 "ubuntu@$(address)" "$@"; }
# rsync's 24 is "some files vanished": output finishing during a pull, which the next one gets.
sync() { rsync -az -e "ssh -i $KEY -o UserKnownHostsFile=$STATE/known_hosts -o ConnectTimeout=10" "$@" || [ $? -eq 24 ]; }
alive() {
    [ -f "$STATE/instance" ] || return 1
    case $(ec2 describe-instances --instance-ids "$(cat "$STATE/instance")" \
            --query 'Reservations[0].Instances[0].State.Name' --output text 2>/dev/null) in
        pending|running) return 0 ;;
        *) return 1 ;;
    esac
}
# Starts a command on the machine, detached: the braces background only it, and its streams go
# to run.log, so SSH returns. Its exit status lands in `exit`.
start() { box "cd work && rm -f exit && { nohup sh -c '$1; echo \$? > exit' > run.log 2>&1 < /dev/null & } && echo started"; }

# ---- the jobs ----------------------------------------------------------------------------

part() {  # this slot's share of an input TSV: every PARTS-th row, header kept
    local input=$1 out=$STATE/input.tsv
    if [ "$PARTS" = 1 ]; then ln -sf "$input" "$out"; return; fi
    [ "$out" -nt "$input" ] || awk -v n="$PARTS" -v s="$SLOT" 'NR == 1 || (NR - 2) % n == s - 1' "$input" > "$out"
}

job_push() {
    case $JOB in
    anchors)
        # lc0 links the unversioned libz.so, which only zlib's development package installs.
        box 'mkdir -p work/anchors/lc0/build work/anchors/nets work/anchors/morlock/bin work/bin work/games &&
             L=/usr/lib/x86_64-linux-gnu; [ -e $L/libz.so ] || sudo ln -s libz.so.1 $L/libz.so'
        sync "$ANCHORS/lc0/build/lc0" "$(remote work/anchors/lc0/build/)"
        sync "$ANCHORS/nets/" "$(remote work/anchors/nets/)"
        sync "$ANCHORS"/morlock/bin/{sargon,turochamp,bernstein} "$(remote work/anchors/morlock/bin/)"
        sync "$ANCHORS/lc0-sample-uci.py" "$(remote work/anchors/)"
        sync "$(command -v fastchess)" "$(remote work/bin/)"
        sync "$VOYAGER" "$(remote work/voyager)"
        sync "$HERE/anchor_games.py" "$RUN/engines.tsv" "$RUN/pairings.tsv" "$RUN/openings-4ply.pgn" "$(remote work/)"
        if [ -d "$RUN/games" ]; then sync "$RUN/games/" "$(remote work/games/)"; fi ;;
    labels)
        part "$DATA/positions.tsv"
        box 'mkdir -p work'
        sync "$STOCKFISH" "$(remote work/stockfish)"
        sync "$HERE/label.py" "$(remote work/)"
        sync -L "$STATE/input.tsv" "$(remote work/positions.tsv)"
        if [ -f "$DATA/labels-$SLOT.jsonl" ]; then
            sync "$DATA/labels-$SLOT.jsonl" "$(remote work/labels.jsonl)"
            sync "$DATA/labels-$SLOT.jsonl.meta.json" "$(remote work/labels.jsonl.meta.json)"
        fi ;;
    log)
        part "$DATA/log-positions.tsv"
        box 'mkdir -p work'
        sync "$VOYAGER" "$(remote work/voyager)"
        sync "$STRENGTH_LOG" "$(remote work/strength_log)"
        sync -L "$STATE/input.tsv" "$(remote work/positions.tsv)"
        if [ -f "$DATA/log-$SLOT.jsonl" ]; then sync "$DATA/log-$SLOT.jsonl" "$(remote work/log.jsonl)"; fi ;;
    esac
}

job_check() {  # the engine on the machine must be the one the job is meant to run
    local got want
    case $JOB in
    anchors|log)
        got=$(box 'work/voyager bench 2>&1' | sed -n 's/^Nodes searched: //p'); want=$BENCH ;;
    labels)
        [ -f "$DATA/stockfish.bench" ] || "$STOCKFISH" bench 2>&1 | sed -n 's/^Nodes searched *: //p' > "$DATA/stockfish.bench"
        got=$(box 'work/stockfish bench 2>&1' | sed -n 's/^Nodes searched *: //p'); want=$(cat "$DATA/stockfish.bench") ;;
    esac
    if [ -z "$got" ] || [ "$got" != "$want" ]; then say "bench on the machine is '$got', expected '$want'" >&2; return 1; fi
}

job_start() {
    case $JOB in
    anchors) start "ANCHORS=\$HOME/work/anchors VOYAGER=\$HOME/work/voyager PATH=\$HOME/work/bin:\$PATH \
        python3 anchor_games.py run engines.tsv pairings.tsv games --openings openings-4ply.pgn \
        --parallel $PARALLEL --concurrency $CONCURRENCY" ;;
    labels) start "python3 label.py positions.tsv labels.jsonl --stockfish ./stockfish" ;;
    log) start "./strength_log positions.tsv log.jsonl" ;;
    esac
}

job_pattern() {  # pgrep -f pattern for the job's process; the brackets keep pgrep from matching itself
    case $JOB in anchors) echo "[a]nchor_games.py run" ;; labels) echo "[l]abel.py positions" ;; log) echo "[s]trength_log positions" ;; esac
}

job_pull() {
    mkdir -p "$STATE/mirror"
    case $JOB in
    anchors)
        mkdir -p "$RUN/games"
        sync --delete "$(remote work/games/)" "$STATE/mirror/" || return 1
        local f copied=0
        for f in "$STATE"/mirror/*.pgn; do
            [ -e "$f" ] && [ ! -e "$f.part" ] || continue
            if ! cmp -s "$f" "$RUN/games/${f##*/}"; then cp -p "$f" "$f.log" "$RUN/games/" && copied=$((copied + 1)); fi
        done
        say "$copied finished matches copied; $(ls "$RUN"/games/*.pgn 2>/dev/null | wc -l) in $RUN/games" ;;
    labels) pull_lines labels.jsonl "$DATA/labels-$SLOT.jsonl" && sync "$(remote work/labels.jsonl.meta.json)" "$DATA/labels-$SLOT.jsonl.meta.json" ;;
    log) pull_lines log.jsonl "$DATA/log-$SLOT.jsonl" && sync "$(remote work/log.jsonl.utility.tsv)" "$DATA/log-$SLOT.jsonl.utility.tsv" ;;
    esac
    sync "$(remote work/run.log)" "$STATE/run.log" || true
}

pull_lines() {
    # The output is append-only, and the machine's copy starts as the one here (`push`), so this
    # copy is always a prefix of the mirror: --append fetches only the new bytes, and only whole
    # lines past this copy's end are added to it. It never shrinks, and never holds a cut line.
    local name=$1 local_copy=$2 size chunk=$STATE/mirror/chunk
    sync --append "$(remote "work/$name")" "$STATE/mirror/$name" || return 1
    [ -f "$STATE/mirror/$name" ] || return 0
    touch "$local_copy"
    size=$(stat -c %s "$local_copy")
    tail -c +$((size + 1)) "$STATE/mirror/$name" > "$chunk"
    head -n "$(tr -cd '\n' < "$chunk" | wc -c)" "$chunk" >> "$local_copy"
    rm -f "$chunk"
    say "$(wc -l < "$local_copy") lines in $local_copy"
}

job_done() {  # on the machine, once the job's process has gone
    case $JOB in
    anchors) ! box 'ls work/games/*.part' >/dev/null 2>&1 ;;
    *) [ "$(box 'cat work/exit 2>/dev/null')" = 0 ] ;;
    esac
}

job_status() {
    case $JOB in
    anchors) box "cd work && echo \"\$(ls games/*.pgn 2>/dev/null | wc -l) matches started, \$(ls games/*.part 2>/dev/null | wc -l) in progress, of \$(wc -l < pairings.tsv)\"" ;;
    labels) box "cd work && echo \"\$(wc -l < labels.jsonl 2>/dev/null || echo 0) of \$((\$(wc -l < positions.tsv) - 1)) positions labelled\"" ;;
    log) box "cd work && echo \"\$((\$(wc -l < log.jsonl 2>/dev/null || echo 1) - 1)) of \$((\$(wc -l < positions.tsv) - 1)) positions logged\"" ;;
    esac
}

# ---- the machine -------------------------------------------------------------------------

up() {
    mkdir -p "$STATE"
    if alive; then say "$(cat "$STATE/instance") is still running; run down first" >&2; return 1; fi
    rm -f "$STATE/instance" "$STATE/address"
    rm -rf "$STATE/mirror"
    if ! ec2 describe-key-pairs --key-names "$NAME" >/dev/null 2>&1; then
        (umask 077; ec2 create-key-pair --key-name "$NAME" --key-type ed25519 --query KeyMaterial --output text > "$KEY")
    fi
    [ -f "$KEY" ] || { say "key pair $NAME exists but $KEY doesn't; run clean" >&2; return 1; }
    local vpc sg ip ami id="" type az subnet
    vpc=$(ec2 describe-vpcs --filters Name=isDefault,Values=true --query 'Vpcs[0].VpcId' --output text)
    sg=$(ec2 describe-security-groups --filters Name=group-name,Values="$NAME" Name=vpc-id,Values="$vpc" \
        --query 'SecurityGroups[0].GroupId' --output text)
    if [ "$sg" = None ]; then
        sg=$(ec2 create-security-group --group-name "$NAME" --vpc-id "$vpc" \
            --description "SSH to the strength calibration machines" --query GroupId --output text)
    fi
    ip=$(curl -fsS https://checkip.amazonaws.com)
    ec2 authorize-security-group-ingress --group-id "$sg" --protocol tcp --port 22 --cidr "$ip/32" >/dev/null 2>&1 || true
    ami=$(aws ssm get-parameter --region "$REGION" --name "$AMI_PARAM" --query Parameter.Value --output text)
    for type in $TYPES; do
      for az in ${AZS:-any}; do
        subnet=()
        if [ "$az" != any ]; then
            subnet=(--subnet-id "$(ec2 describe-subnets --filters Name=vpc-id,Values="$vpc" \
                Name=availability-zone,Values="$az" Name=default-for-az,Values=true --query 'Subnets[0].SubnetId' --output text)")
        fi
        if id=$(ec2 run-instances --image-id "$ami" --instance-type "$type" --key-name "$NAME" \
                "${subnet[@]}" --security-group-ids "$sg" --instance-initiated-shutdown-behavior terminate \
                --instance-market-options 'MarketType=spot,SpotOptions={SpotInstanceType=one-time,InstanceInterruptionBehavior=terminate}' \
                --block-device-mappings 'DeviceName=/dev/sda1,Ebs={VolumeSize=40,VolumeType=gp3,DeleteOnTermination=true}' \
                --user-data "$(printf '#!/bin/bash\nshutdown -h +%d\n' $((HOURS * 60)))" \
                --tag-specifications "ResourceType=instance,Tags=[{Key=Name,Value=$NAME-$JOB-$SLOT},{Key=Project,Value=$NAME}]" \
                    "ResourceType=volume,Tags=[{Key=Project,Value=$NAME}]" \
                --query 'Instances[0].InstanceId' --output text 2>/dev/null); then
            say "launched $id ($type, $az)"; break 2
        fi
        id=""
      done
    done
    [ -n "$id" ] || { say "no instance type launched" >&2; return 1; }
    echo "$id" > "$STATE/instance"
    ec2 wait instance-running --instance-ids "$id"
    ec2 describe-instances --instance-ids "$id" --query 'Reservations[0].Instances[0].PublicIpAddress' --output text > "$STATE/address"
    rm -f "$STATE/known_hosts"
    for _ in $(seq 60); do box true 2>/dev/null && { say "$(address) is up"; return; }; sleep 5; done
    say "no SSH after 5 minutes" >&2; return 1
}

push() { job_push && say "pushed"; }
run() { job_check && job_start; }
pull() { job_pull; }
status() { job_status; box 'uptime; tail -3 work/run.log'; }

watch() {
    local relaunches=0 replays=0 state end=$(( $(date +%s) + DEADLINE * 3600 ))
    if ! alive; then say "$(date -u +%H:%M) launching"; { up && push && run; } || return 1; fi
    while :; do
        if [ "$(date +%s)" -ge "$end" ]; then
            pull || true; say "DEADLINE ($DEADLINE h) reached; stopping" >&2; down; return 1
        fi
        if ! alive; then
            relaunches=$((relaunches + 1))
            if [ "$relaunches" -gt "$RELAUNCHES" ]; then say "the machine is gone and $RELAUNCHES relaunches are used up" >&2; return 1; fi
            say "$(date -u +%H:%M) the machine is gone; relaunch $relaunches of $RELAUNCHES"
            if ! { up && push && run; }; then sleep 120; fi
            continue
        fi
        pull || true
        state=$(box "pgrep -f '$(job_pattern)' >/dev/null && echo running || echo idle" 2>/dev/null) || state=unreachable
        if [ "$state" = idle ]; then
            pull || true
            if job_done; then say "$(date -u +%H:%M) the job has finished"; down; return 0; fi
            replays=$((replays + 1))
            if [ "$replays" -gt 2 ]; then say "the job keeps failing; see $STATE/run.log" >&2; down; return 1; fi
            say "the job stopped unfinished; starting it again"; run || { down; return 1; }; sleep 30
            continue
        fi
        sleep 180
    done
}

down() {
    [ -f "$STATE/instance" ] || { say "no instance recorded"; return 0; }
    ec2 terminate-instances --instance-ids "$(cat "$STATE/instance")" >/dev/null
    ec2 wait instance-terminated --instance-ids "$(cat "$STATE/instance")"
    say "terminated $(cat "$STATE/instance")"
    rm -f "$STATE/instance" "$STATE/address"
}

clean() {
    down
    local sg
    sg=$(ec2 describe-security-groups --filters Name=group-name,Values="$NAME" --query 'SecurityGroups[0].GroupId' --output text)
    [ "$sg" = None ] || ec2 delete-security-group --group-id "$sg"
    ec2 delete-key-pair --key-name "$NAME" >/dev/null
    rm -f "$KEY"
    say "key pair and security group deleted"
}

case "${1:-}" in
    up|push|run|status|pull|watch|down|clean) "$1" ;;
    *) sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
