# sprt-aws: D-41's SPRT on AWS Spot

An SPRT runs for hours. This runs the same test as `crates/voyager/examples/sprt.rs` (D-41's
settings, fixed in that file) on one rented 64-core Spot instance. It survives Spot
interruptions, costs nothing while idle, and pays only for the minutes a test runs.

```sh
tools/sprt-aws/sprt-aws stage --run s4.9-late-history --base eff4b75 --bounds nonreg
tools/sprt-aws/sprt-aws launch --run s4.9-late-history
tools/sprt-aws/sprt-aws status --run s4.9-late-history --watch 600
tools/sprt-aws/sprt-aws pull --run s4.9-late-history   # prints the docs/sprt.md row
```

## How it works

- **`stage`**
  - Builds base (a commit, from a worktree), new (default: this checkout's working tree) and
    `sprt`, all as static x86-64-v3 binaries.
  - Checks each engine's `bench`. A base commit whose message has a `Bench:` line must match it.
  - Packs them with the pinned fastchess and the book into a reproducible tarball, uploaded as
    `bundles/<sha256>.tar.gz`.
  - Writes `runs/<run>/run.json`. The seed is chosen and recorded here, so a run can be repeated
    exactly.
- **`launch`** creates an EC2 Fleet of type `maintain`: one Spot instance among c8a.16xlarge,
  24xlarge and 12xlarge (all Zen 5, no SMT, one vCPU per core), capped at $0.02 per vCPU-hour.
  - The fleet replaces a reclaimed instance.
  - Its `ValidUntil` is the run's deadline (`--hours`, default 12), after which AWS itself
    terminates everything.
- **The instance** (`bootstrap.sh.tftpl`):
  1. Checks the bundle's hash and both engines' `bench`.
  2. Runs `sprt` with `--concurrency` set to the core count minus 2.
  3. Every 60 s, uploads fastchess's resume state (`config.json`, only when it parses), the games
     and its log to `state/<run>/`, plus a `heartbeat.json`.
  4. On a Spot interruption notice, it SIGINTs fastchess, which saves and exits, uploads, and
     halts. The replacement resumes with `sprt --resume`, which runs `fastchess -config`: stats
     carry over, the PGN is appended, and the concurrency is set for the new size.
  5. When the test ends, it writes `runs/<run>/result.json` and `DONE`, then deletes its own
     fleet.
  6. A failure that would repeat on every instance writes `STOP` instead and ends the fleet: a
     bench mismatch, a bad bundle, fastchess exiting without a verdict, or more than 12 boots.

An abrupt loss with no notice costs at most the last minute: fastchess also saves every 10
games. `games.pgn` can then hold a few games more than the resumed stats count. The stats in
`config.json` are what the SPRT uses.

## S3 layout

| Key | What |
| --- | --- |
| `bundles/<sha256>.tar.gz` | `bin/{base,new,sprt,fastchess}`, `book/8moves_v3.pgn`. Kept. |
| `tools/fastchess-07fc150` | the static harness binary from `build-fastchess`. Kept. |
| `runs/<run>/run.json` | what was staged: refs, commits, benches, bounds, seed, bundle. Kept. |
| `runs/<run>/launch.json` | fleet id, deadline. Kept. |
| `runs/<run>/result.json`, `DONE`, `STOP` | the outcome. Kept. |
| `runs/<run>/boots/<instance>.json` | one per instance that started. |
| `state/<run>/` | `config.json`, `games.pgn`, `sprt-<instance>.log`, `heartbeat.json`. Expires after 60 days; `pull` keeps a local copy. |

## Setup (once)

```sh
cp tools/sprt-aws/terraform.tfvars.example tools/sprt-aws/terraform.tfvars   # set budget_email
terraform -chdir=tools/sprt-aws init
terraform -chdir=tools/sprt-aws apply
tools/sprt-aws/sprt-aws build-fastchess    # Docker: builds fastchess 07fc150 statically in AL2023
```

The stack uses the AWS CLI's default credentials and is region-independent. It holds:
- an S3 bucket;
- a VPC with three public subnets (no NAT), an internet gateway and a free S3 gateway endpoint;
- a security group with no ingress;
- an IAM role that may delete only fleets and instances tagged `project=voyager-sprt`;
- a launch template;
- a $X/month AWS Budget over that tag (alerts at 50/80/100%).

None of it costs anything while idle except S3 storage.

## Cost

Measured on the smoke run (2026-11-28): a c8a core plays about 100–120 games an hour at
8+0.08, since games average 30–40 s. Spot prices in us-east-2 that day:

| Instance | Games at a time | Games/hour | Price |
| --- | --- | --- | --- |
| c8a.12xlarge | 46 | ~5k | $0.56–0.91/h |
| c8a.16xlarge | 62 | ~7k | $0.99–1.24/h |

`price-capacity-optimized` usually picks the cheapest. A test that stops at 10–20k games costs
about $1–3. One that runs to the 40,000-game cap takes 6–8 h and about $5, which is why the
default deadline is 12 h. The public IPv4 adds $0.005/h while the instance runs. `status` prints
a running estimate.

The smoke run (`smoke-1`: 200 games, with the instance terminated halfway and the test
resumed on its replacement) cost about $0.05.

## When something goes wrong

- `status` shows the heartbeat, the boot count and the fleet's state. A `STOP` marker carries the
  reason.
- Per-instance logs are in `state/<run>/sprt-<instance>.log`. cloud-init's log is on the instance
  only, so a bootstrap that fails before its first upload shows up as boots with no heartbeat.
- `stop --run R` ends a run at once. Its state stays, but a stopped run can't be relaunched:
  stage a new run id.
- Nothing is left running when a fleet is deleted. To check:
  `aws ec2 describe-instances --filters Name=tag:project,Values=voyager-sprt Name=instance-state-name,Values=pending,running`.

## Teardown

`terraform -chdir=tools/sprt-aws destroy`. The bucket must be emptied first:
`aws s3 rm s3://<bucket> --recursive`. Pull any results you want to keep before you do.
