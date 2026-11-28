# openbench-aws: Voyager's OpenBench on AWS Spot

D-41's harness: an unmodified, pinned [OpenBench](https://github.com/AndyGrant/OpenBench) server,
plus Spot workers that exist only while a test is active. One test spreads over up to 240 cores
(5 × 48), so a typical SPRT takes about 40 minutes instead of hours. The cost per game is unchanged
(about $0.012 per core-hour), and the idle cost is about $2 a month.

```
you ──ssm port-forward──> server (t4g.small, private, gunicorn + SQLite)
                              │ ob-scaler every 2 min: active test? → workers 5, else 0
                              │                        idle 2 h?    → the server stops itself
        Spot workers (c8a/c7a.12xlarge, 0..5) ──HTTP inside the VPC──> server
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

Set the dev branch (it must be pushed to GitHub) and the base branch (`main`). The bench autofills
from each commit's `Bench:` line. Approve the test, and within about 2 minutes the scaler starts
the workers. When the test ends, they go, and the server stops after 2 idle hours.

`ob status` shows the server, the workers and this month's cost. `ob down` stops everything at
once.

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
    - `config.json`: the pinned client and fastchess refs, login required.
- **Scaler** (`openbench/scaler.py`, a systemd timer):
  - Sets the worker group to 5 while any test is approved and unfinished, and to 0 otherwise.
  - Finishes an SPRT at 40,000 games, D-41's cap, which OpenBench doesn't enforce.
  - Forgets dead machines.
  - Stops the server after 2 h with no test and no UI request.
- **Workers** (`worker-bootstrap.sh.tftpl`):
  - AL2023 with make, g++ (OpenBench's client requires them) and rustup stable.
  - The OpenBench client at the pinned commit, running with `--threads $(nproc)`.
  - The GitHub token from Parameter Store, used for voyager-rs zipballs and Cargo's fetch of nnue.
  - Each worker builds every commit it tests with `make EXE=...` (voyager-rs's Makefile).
  - A Spot notice makes the client stop. A lost worker costs only its last 30 s of unreported
    games, and the test carries on with the others.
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
- a $X/month budget on `project=voyager-ob`.

Voyager can be built by OpenBench only from commits after 2026-11-28, which is when
voyager-nnue became a pinned git dependency and the Makefile appeared.

## Changing things

- **Engine presets, the book, the scaler:** edit `openbench/`, then `terraform apply`, then
  `ob reconfigure`.
- **Bootstraps:**
  - Workers pick up a new launch template version at their next launch.
  - The server never gets replaced: `ignore_changes` covers its AMI and user data, because its
    database lives on its volume. Apply a server bootstrap change by hand over
    `aws ssm start-session`.
- **OpenBench version:** change `openbench_ref` and `openbench/config.json`'s
  `client_repo_ref` together. Upgrading the server needs a manual `git` checkout plus `migrate`
  over SSM.

## Teardown

`terraform -chdir=tools/openbench-aws destroy` after emptying the bucket. Keep a copy of
`backups/` if the history matters.

The budget depends on the `project` cost allocation tag being active. The retired
`tools/sprt-aws` stack activated it, and it was detached from that stack before it was destroyed
(2026-11-28), so no Terraform owns it now. It stays active unless it's turned off in Billing.
