# openbench-aws: Voyager's OpenBench on AWS Spot

D-41's harness: an unmodified, pinned [OpenBench](https://github.com/AndyGrant/OpenBench) server,
plus Spot workers that exist only while a test is active. One test spreads over up to 288 cores
(inside the 300-vCPU Spot quota), so a typical SPRT takes about 40 minutes instead of
hours. The cost per game is unchanged
(about $0.012 per core-hour), and the idle cost is about $2 a month.

```
you ──ssm port-forward──> server (t4g.small, private, gunicorn + SQLite)
                              │ ob-scaler every 2 min: active test, under the spend caps? → 288 vCPUs, else 0
                              │                        idle 2 h?    → the server stops itself
        Spot workers (c8a, m8a, 0..288 vCPUs) ──HTTP inside the VPC──> server
```

## Daily use

```sh
tools/openbench-aws/ob up        # start the server (about a minute)
tools/openbench-aws/ob ui        # http://localhost:8000, user admin, password: ob password
```

**Creating a test.** In the UI, choose Engine Voyager, then the `default` preset (gain, nElo
[0, 20]) or `nonreg` ([−20, 0]). Both encode D-41's settings:
- 8+0.08 at the reference speed;
- Threads=1, Hash=16;
- `8moves_v3.pgn`;
- adjudication as D-41 has it.

A third preset, `smp`, is the Lazy SMP scaling test (S7.1): the dev branch at Threads=4 against
the base at Threads=1, with everything else as in `default`. OpenBench lowers a worker's game
concurrency to fit the 4-thread engine.

Set the dev branch (it must be pushed to GitHub) and the base branch (`main`). The bench autofills
from each commit's `Bench:` line. Approve the test, and within about 2 minutes the scaler starts
the workers. When the test ends, they go, and the server stops after 2 idle hours.

**SPSA tunes (D-29).** `ob tune --dev BRANCH` creates and approves an SPSA run over every search
parameter in D-36's registry, on the same workers, with `tune_presets.default`'s D-41 settings:
- **The branch.** OpenBench's workers run a plain `make`, so a tune needs a pushed branch whose
  Makefile sets `FEATURES ?= tune` (one commit on top of the work, never merged). Its bench is
  the release bench, because the tune build's defaults are the release constants.
- **The parameter list.** `ob tune` builds that branch's tune engine locally (`target/ob-tune`,
  reused between runs) and reads its `uci` output, so the registry in `search/params.rs` is the
  only list. `ob spsa-inputs BRANCH` prints the lines without touching AWS. Each line is the
  parameter's default and range, `c_end` a tenth of the default (at least 0.5), and `r_end`
  0.002.
- **A subset.** `--params A,B,…` tunes only those and leaves the rest at their defaults. Depth
  thresholds stay frozen this way (D-29).
- **The run.** 2,500 iterations of 8 pairs: 40,000 games, about 3–4 hours on 240 cores.
- **The result.** Copy the final values, rounded, into the registry's defaults. That's a
  functional commit with a new `Bench:`, and it gets a `default` SPRT against `main`.

**Self-play data (DATAGEN, D-29).** `ob datagen --dev BRANCH --games N` creates and approves a
DATAGEN workload: the branch plays itself at 5,000 nodes a move, from openings its own `genfens`
mode makes (D-39), with D-41's adjudication and `datagen_presets.default`'s other settings. Each
worker uploads its games' PGNs, with every move's score and depth as a `{score/depth}` comment.
It holds every worker until it ends, and it costs money, so it needs the user's go-ahead. With
`--priority -1` it yields instead: OpenBench hands a worker only the active workloads of the
highest priority (`workloads/get_workload.py` at 8b53673), and SPRTs are created at 0, so a test
queued later takes each worker as soon as it finishes its current assignment. The DATAGEN then
fills only the time no test wants. The SPRT game cap doesn't apply to it; the spend caps do. When it has finished, `ob pgns ID` fetches
the server's `PGNs/ID.pgn.tar` (a tar of `.pgn.bz2` members) through `s3://BUCKET/pgns/`
(expired after 14 days) into `~/chess/nnue/data/pgns/`, and checks it. OpenBench serves the
archive only once the workload is finished, so split a large run into several workloads and
fetch each as it ends. `ob pgns ID --remove` then frees the server's 16 GB disk.
`nnue-tools pgn` turns the archive into training records (`~/chess/nnue/docs/TRAINING.md`).

**A spending stop for one run.** `ob budget 55` holds the workers at 0 once the fleet has spent $X
from that moment. Set it before a long run. The server enforces it, so it works while your PC
sleeps (a local monitor didn't, on 2026-12-03). It clears itself when the queue empties, and `ob budget
off` removes it. `ob status` shows it.

**`ob fleet [HOURS]`** reports what the Spot fleet did: launches, evictions, average vCPUs and start-up
time. Run it after a long test, and before and after any change to the fleet's settings.

`ob results [N]` prints the last N tests (default 5) from the server's database: verdict, LLR,
games, pentanomial and Elo, or for a tune its progress and each parameter's current value. `ob
status` shows the server, the workers and this month's cost. `ob down` stops everything at once.

## How it fits together

- **Server** (`server-bootstrap.sh.tftpl`):
  - Upstream OpenBench at `openbench_ref`, under gunicorn on port 8000, with SQLite on its EBS
    volume. A backup goes to S3 every day.
  - The only change to upstream is a random `SECRET_KEY`. It runs with OpenBench's own
    `DEBUG = True`, which it needs to serve its static files without nginx. That's acceptable
    only because nothing outside the VPC can reach it.
  - Voyager's configuration lives in `openbench/` in this repo. `terraform apply` uploads it to
    S3 and `ob reconfigure` imports it:
    - `Voyager.json`: the engine and its presets, imported with `manage.py import_engines`;
    - `8moves_v3.pgn.json`: the book, pinned by its sha;
    - `config.json`: the pinned client and fastchess refs, login required;
    - `scaler.py` and `scaler.json`: the scaler and its settings.
- **Scaler** (`openbench/scaler.py`, a systemd timer, settings in `openbench/scaler.json`):
  - Sets the worker group to `target_vcpus` (288) while any test is approved and unfinished, and to
    0 otherwise. `max_vcpus` in `variables.tf` bounds the group itself. Its capacity is in vCPUs,
    each instance type weighing its own.
  - Finishes an SPRT at `max_games` (200,000 games, D-41's cap of 100,000 pairs), which
    OpenBench doesn't enforce.
  - **Spend guard.**
    - It keeps a ledger of the workers' vCPU-hours (`/var/lib/openbench/spend.json`), priced at
      `price_vcpu_h`: $0.020 since 2026-12-03, for the wider mix of pools. Spot hours that AWS
      reclaims in their first hour are free, so this overstates the bill when evictions are common.
      Raise it if Cost Explorer shows prices above it.
    - It holds the workers at 0 once the month reaches `monthly_cap_usd` ($X), or the total
      since `window_start` reaches `window_cap_usd` ($X: the $X budget less about $X of
      fixed costs, which the ledger can't see; `docs/roadmap.md` section 6).
    - A held test stays queued and doesn't keep the server awake.
    - `ob status` prints the ledger next to Cost Explorer's figure.
    - To spend past a cap, raise it in `scaler.json` deliberately, then `terraform apply` and
      `ob reconfigure`.
  - **Email alerts** (the `voyager-ob-alerts` SNS topic, to `budget_email`): engine errors that the
    workers report, a spending stop holding the fleet, and the last queued test finishing. AWS emails
    a confirmation link once, and nothing is sent until it's clicked.
  - Forgets dead machines.
  - Stops the server after 2 h with no test and no UI request.
- **Workers** (`worker-bootstrap.sh.tftpl`):
  - They start from their own machine image: AL2023 with everything `worker-setup.sh` installs. That is
    make and g++ (OpenBench's client requires them), Rust stable, the OpenBench client at the pinned
    commit, fastchess and the Syzygy tables. See The workers' image, below.
  - The client runs with `--threads $(nproc)`.
  - The GitHub token from Parameter Store, used for voyager-rs zipballs and Cargo's fetch of nnue.
  - Each worker builds every commit it tests with `make EXE=...` (voyager-rs's Makefile). Since
    2026-12-02 that build is profile-guided (`tools/release/pgo.py`), which needs `llvm-tools`.
  - The 3-4-5-man Syzygy tables from the bucket's `syzygy/` prefix, in `/opt/syzygy`, passed to
    the client with `--syzygy` only when all 290 files arrived. Only tests that set `syzygy_wdl`
    or `syzygy_adj` (the gauntlet, `docs/gauntlet.md`) use them; the SPRT presets keep both
    `DISABLED`. Upload them once with `aws s3 sync ~/chess/syzygy s3://BUCKET/syzygy/` (the
    `.rtbw` and `.rtbz` files).
  - Foreign engines for the gauntlet are configured in `openbench/engines/` (Stockfish from the
    `folksgl/Stockfish` fork, akimbo from `folksgl/akimbo`, Stash). `ob-reconfigure` copies them to
    the server, and each is registered once with
    `manage.py import_engines voyager/engines/NAME.json`.
  - **Interruptions.** A Spot notice gives two minutes. The worker plays on for one, then its client
    stops and uploads its PGNs. The games in progress are lost, and the test carries on with the
    other workers. At 8+0.08 that costs seconds, at 40/15 up to 20 minutes a core.
  - **Capacity.** The group takes the deepest of the cheap pools (`price-capacity-optimized`) among four
    Zen 5 types in three zones. `AZRebalance` is suspended: it terminates healthy workers in
    mid-game to even out the zones.
    - The sizes are 32 and 64 vCPUs, to add up to 288 without overshooting the 300-vCPU quota. The group
      reports every refused launch as `UnfulfillableCapacity`. `ob fleet` shows the real cause:
      `MaxSpotInstanceCountExceeded` is the quota, `InsufficientInstanceCapacity` is AWS running short.
  - **Engine failures.** Games that end in a crash, illegal move or time loss, and the client's log, go to
    the bucket's `worker-logs/INSTANCE/` within a minute, kept for 14 days.
- **Time control.** OpenBench scales it on each machine by `Voyager.json`'s `nps` divided by that
  machine's measured bench nps, so a test plays the same search effort on c7a and c8a. `nps`
  is calibrated to a c8a.

## Setup (once)

1. Create a fine-grained GitHub token at github.com → Settings → Developer settings →
   Fine-grained tokens:
   - repository access to `folksgl/voyager-rs` and `folksgl/nnue` only;
   - permissions: Contents read-only (Metadata read-only comes with it).
2. Apply the stack and store the token:
   ```sh
   cp tools/openbench-aws/terraform.tfvars.example tools/openbench-aws/terraform.tfvars   # budget_email
   terraform -chdir=tools/openbench-aws init
   terraform -chdir=tools/openbench-aws apply
   tools/openbench-aws/ob setup        # the Session Manager plugin, into ~/.local/bin
   tools/openbench-aws/ob set-token    # paste the token
   ```

The stack holds:
- a VPC with public subnets (nothing can connect in);
- the server instance;
- the worker launch template and Auto Scaling group;
- S3 for the configuration and backups;
- Parameter Store entries for the admin, worker and GitHub secrets;
- a $X/month budget alarm on `project=voyager-ob` (email only, at 50/80/100% actual and 100%
  forecast; the scaler's guard is what stops the fleet).

Voyager can be built by OpenBench only from commits after 2026-11-28, which is when
voyager-nnue became a pinned git dependency and the Makefile appeared.

## Changing things

- **Engine presets, the book, the scaler and its settings:** edit `openbench/`, then
  `terraform apply`, then `ob reconfigure`.
  - `scaler.json` overrides the `OB_MAX_GAMES` value that the server's systemd unit was bootstrapped
    with. Changing it needs no hand edit.
  - A change to the fleet's size units, like 2026-12-03's move from workers to vCPUs, needs `terraform
    apply` and `ob reconfigure` together, with no test running.
- **Bootstraps:**
  - Workers pick up a new launch template version at their next launch.
  - The server never gets replaced: `ignore_changes` covers its AMI and user data, because its
    database lives on its volume. Apply a server bootstrap change by hand over
    `aws ssm start-session`.
- **Worker zones or region:** see Choosing the region and zones.
- **OpenBench version:** change `openbench_ref` and `openbench/config.json`'s
  `client_repo_ref` together. Upgrading the server needs a manual `git` checkout plus `migrate`
  over SSM. Then rebuild the workers' image.

## The workers' image

`worker_image` in `terraform.tfvars` names it, and `ob status` shows its age. On 2026-12-03 it cut the
time from launch to first game from 124 s to 95 s. AWS reads an image's disk slowly the first time a
zone uses it, and such a worker starts no faster than a stock one. How long a zone stays fast isn't
known.

Rebuild it every month or two for security updates, when Voyager needs a newer Rust, and after a change
to `worker-setup.sh` or the OpenBench version. An old image still works: the client updates itself and
fastchess when the server asks, only more slowly.

1. `ob image` builds it on a temporary machine (about 10 minutes and $0.10), and checks that Voyager
   builds there with `main`'s bench. It keeps the new image and the one in use, at about $0.25 a month
   each.
2. With no test running, set `worker_image` to the new ID and run `terraform apply`. New workers use it.

**If an image is bad,** set `worker_image = ""` and apply. Workers then start from stock Amazon Linux and
install everything at boot, as the image's builder does. No image holds a secret: workers read theirs
from Parameter Store at boot, and `ob image` refuses to save one that contains the GitHub token.

## Choosing the region and zones

Spot prices differ more between zones than between regions. `ob prices` checks them and is
read-only:
- It reads `describe-spot-price-history` for `worker_types` in every enabled region (`--types`
  overrides).
- It averages each pool over the last 7 days (`--days N`), weighting each price by how long it
  held, and divides by the type's vCPUs.
- It prints the 15 cheapest pools and the cheapest zone of the first worker type in each region.
- It suggests `region` and `worker_azs`.

A pool marked "no subnet" is in a zone outside the region's first three, which is where the
stack makes its subnets.

Rerun it every month or so, or when tests start costing more than about $0.012 per core-hour.
To act on its suggestion:
- **A new zone in the same region:** set `worker_azs` in `terraform.tfvars`, then run
  `terraform apply`. Apply between tests: the worker group drops any workers outside the new
  zones. The server and its database are untouched.
- **A new region:** that rebuilds everything: VPC, bucket, server and its database. Download
  `backups/` from the old bucket first if the test history matters. Then:
  1. `terraform destroy` (after emptying the bucket);
  2. set `region` and `worker_azs`;
  3. `terraform apply`, `ob set-token`, `ob up`.
  It's worth doing only for a lasting gap: a few tenths of a cent per core-hour is a few
  dollars a month at Voyager's use.

## Teardown

`terraform -chdir=tools/openbench-aws destroy` after emptying the bucket. Keep a copy of
`backups/` if the history matters.

The budget depends on the `project` cost allocation tag being active. The retired
`tools/sprt-aws` stack activated it, and it was detached from that stack before it was destroyed
(2026-11-28), so no Terraform owns it now. It stays active unless it's turned off in Billing.
