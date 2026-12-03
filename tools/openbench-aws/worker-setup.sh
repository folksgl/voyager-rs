#!/bin/bash
# Installs what an OpenBench worker needs that doesn't change from test to test. `ob image` runs it
# with BAKE=1 to build the workers' machine image. worker-bootstrap.sh.tftpl carries a copy and runs
# it at boot on a stock Amazon Linux machine, when no image is set (variables.tf, worker_image).
# Needs AWS_DEFAULT_REGION, BUCKET and OPENBENCH_REF; with BAKE=1 also PARAMS, FASTCHESS_URL and
# FASTCHESS_REF. Safe to run again after a failure.
set -euo pipefail
OB=/home/ob
as_ob() { runuser -u ob -- env HOME=$OB PATH="$OB/.cargo/bin:/usr/local/bin:/usr/bin:/bin" "$@"; }

# OpenBench's client needs make and a C++ compiler even for a Rust engine: it builds fastchess
# itself and checks for one at start-up.
dnf -y -q install gcc-c++ make git python3-pip tar gzip
pip3 install -q requests psutil py-cpuinfo zstandard
id ob >/dev/null 2>&1 || useradd -m ob

# The stable toolchain and the components voyager-rs's rust-toolchain.toml names, and llvm-tools for
# the Makefile's profile-guided build. Anything missing would be downloaded during an engine build.
as_ob bash -c 'set -o pipefail; curl -fsSL https://sh.rustup.rs | sh -s -- -y -q --profile minimal \
  --default-toolchain stable -c llvm-tools -c rustfmt -c clippy >/dev/null'

# The client at the pinned commit. It replaces itself if the server's client_repo_ref moves on.
as_ob mkdir -p $OB/client
curl -fsSL "https://github.com/AndyGrant/OpenBench/archive/$OPENBENCH_REF.tar.gz" |
  as_ob tar -xz --strip-components=2 -C $OB/client "OpenBench-$OPENBENCH_REF/Client"

# The 3-4-5-man Syzygy tables (290 files, 940 MB), for tests that set syzygy_wdl or syzygy_adj (the
# list-proxy gauntlet, docs/gauntlet.md). SPRT presets keep both DISABLED, so they never see them.
# The bootstrap checks the copy is complete, and runs without tables if it isn't.
mkdir -p /opt/syzygy
for _ in 1 2 3; do
  aws s3 sync "s3://$BUCKET/syzygy/" /opt/syzygy/ --only-show-errors && break
  sleep 10
done
chmod -R a+rX /opt/syzygy

[ "${BAKE:-0}" = 1 ] || exit 0
# ---------------------------------------------------------------- the image only
[ "$(find /opt/syzygy -name '*.rtb[wz]' | wc -l)" -eq 290 ] || { echo "incomplete Syzygy copy"; exit 1; }

# fastchess, where the client looks for it before building its own.
work=$(as_ob mktemp -d $OB/bake.XXXX)
curl -fsSL "$FASTCHESS_URL/archive/$FASTCHESS_REF.tar.gz" | as_ob tar -xz --strip-components=1 -C "$work"
as_ob make -s -j -C "$work" CXX=g++ >/dev/null 2>&1 || { echo "the fastchess build failed"; exit 1; }
as_ob mv "$work/fastchess" $OB/client/fastchess-ob
as_ob $OB/client/fastchess-ob --version
rm -rf "$work"

# One engine build: it proves the toolchain works, and leaves Cargo's downloads (the crates and the
# private nnue repo) in its cache. The token stays in this process's environment: git asks for it
# through a helper that never writes it down.
GITHUB_TOKEN=$(aws ssm get-parameter --name "$PARAMS/github-token" --with-decryption --query Parameter.Value --output text)
[ "${#GITHUB_TOKEN}" -gt 20 ] || { echo "no GitHub token in Parameter Store (ob set-token)"; exit 1; }
export GITHUB_TOKEN GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=credential.helper
# shellcheck disable=SC2016 # git's shell expands it
export GIT_CONFIG_VALUE_0='!f() { echo username=x-access-token; echo "password=$GITHUB_TOKEN"; }; f'
work=$(as_ob mktemp -d $OB/bake.XXXX)
as_ob git clone -q --depth 1 https://github.com/folksgl/voyager-rs "$work/src"
as_ob make -s -C "$work/src" EXE="$work/voyager" >/root/engine-build.log 2>&1 || { tail -20 /root/engine-build.log; exit 1; }
want=$(as_ob git -C "$work/src" log -1 --format=%B | sed -n 's/^Bench: *//p' | tail -1)
got=$(as_ob "$work/voyager" bench 2>&1 | sed -n 's/.*Nodes searched[^0-9]*\([0-9]*\).*/\1/p')
[ -n "$want" ] && [ "$got" = "$want" ] || { echo "bench is ${got:-missing}, main's is ${want:-missing}"; exit 1; }
rm -rf "$work" /root/engine-build.log

# Nothing secret may reach the image.
leaks=$(grep -rlF -D skip -f <(printf '%s' "$GITHUB_TOKEN") /etc /home /opt /root /tmp /usr/local /var 2>/dev/null || true)
[ -z "$leaks" ] || { echo "no image: the GitHub token is in $leaks"; exit 1; }

# Each worker gets its own identity on its first boot.
cloud-init clean --logs
truncate -s 0 /etc/machine-id
echo "built $(date -u +%FT%RZ), $(as_ob rustc --version), bench $got" | tee /etc/ob-image
sync
