# The list-proxy gauntlet

How Voyager's rating on CCRL Blitz, CCRL 40/15 and CEGT 40/20 is estimated before any list tests
it. A gauntlet plays fixed-games OpenBench tests of a pinned Voyager branch against
foreign engines whose single-CPU list ratings are known. It plays them under the lists' conditions
as closely as OpenBench allows, then reads Voyager's rating off each opponent's
(`tools/gauntlet/fit.py`).

## Tools

- `tools/gauntlet/gauntlet create|counts|machines|stop|events`: creates the tests (`ob test`
  can't: it is Voyager-only and SPRT-only), dumps their counts, shows each machine's bench speeds,
  and lists the errors workers logged.
  - `--dev-options` and `--base-options` replace one side's option string, so a test can pit
    strength levels against each other or against Stockfish's `UCI_Elo` (D-46's ladder,
    `docs/strength.md`). Each must keep `Threads=1`.
  - **A bench error finishes a test silently.** OpenBench stops a test at a worker's first wrong,
    unstable or slow bench, with no error flag and 0 games. `events ID` shows why.
- `tools/gauntlet/fit.py COUNTS.jsonl tools/gauntlet/anchors.tsv LIST`: the rating on one list.
  - Per opponent: score, logistic Elo difference, pentanomial 95% CI.
  - Combined: inverse-variance weighted.
  - Two intervals: game noise only, and with the anchors' own list errors added.
  - χ² consistency between the opponents.
  - Run on `perf-profile/elo/counts.jsonl`, it re-derives v1.0.0's 3304 (Stash 31–37).
- `tools/gauntlet/anchors.tsv`: the opponents' single-CPU ratings on each list, from the saved
  list pages in `perf-profile/elo/`.
- **Foreign engines:**
  - **Configs:** `tools/openbench-aws/openbench/engines/`, registered on the server with
    `manage.py import_engines`.
  - **Stockfish:** built from `folksgl/Stockfish`, a public fork. Its `sf19-ob` and `sf10-ob`
    branches add only six Makefile lines, so that OpenBench's target-less `make -j EXE=…` builds
    the profile-guided binary at `x86-64-bmi2`. Playing against GPL engines uses none of their
    code (D-04).
  - **akimbo:** built from `folksgl/akimbo`, a public fork. Its `v1.0.0-ob` branch changes only
    the Makefile:
    - it defaults `EVALFILE` to the bundled net;
    - it builds akimbo's own AVX2 release binary (`x86-64-v2` plus AVX2) in place of a native one.
  - **Bench signatures:**

    | Engine | Branch | Bench |
    | --- | --- | --- |
    | Stockfish 19 | `sf19-ob` | 2,497,913 |
    | Stockfish 10 | `sf10-ob` | 3,939,338 |
    | akimbo 1.0.0 | `v1.0.0-ob` | 2,380,732 |
    | Stash 37 | `v37.0` | 4,646,465 |

## Opponents

Two opponents, by the user's choice: Stockfish 19, first on every list, and one engine near
Voyager's own level.

- **The near-equal opponent is akimbo 1.0.0.** It is rated 3567 ± 9 (CCRL Blitz), 3473 ± 9
  (CCRL 40/15) and 3403 ± 12 (CEGT 40/20).
  - It is the same version on all three lists, with 2,100–3,400 games each.
  - The opponent nearest in strength carries most of the weight, and its rating error enters the
    result directly.
- **Stash 37 was the first choice and was dropped.**
  - It was chosen because it is the v1.0.0 run's anchor, rated 3418 (CCRL Blitz).
  - In the 200-game smoke test at 8+0.08 (test 82), Voyager scored 73% (+119 −19 =78), about
    170 Elo above it.
  - So far from 50%, the same number of games gives a wider interval, and the implied rating
    is less trustworthy.

**Old Stash versions don't pass OpenBench's bench check** (found 2026-12-07, D-46's ladder). The
worker runs one bench per core at once and requires identical node counts within 60 s:

| Tags | CCRL Blitz | On the workers |
| --- | --- | --- |
| v12 and older | up to 1882 | can't build: the Makefile isn't in `src/`, where the Stash config builds |
| v13 to v19.0 | 1966–2472 | different counts on every parallel run: the bench sleeps 1 ms, then waits for a search that may not have started (v19 also crashes) |
| v20.0.1, v21.0 | 2510–2713 | stable here, but the bench exceeds 60 s on the workers (hangs), every time: November's test 24 too |
| v25.0 and later | 2933 and up | pass |

Below about 2900, Stockfish 19 at `UCI_Elo` stands in: its developers fitted that option to games
against Stash versions on CCRL Blitz.

## Conditions

| | The lists' rules | The gauntlet |
| --- | --- | --- |
| Time | CCRL: Blitz 2'+1", 40/15 **repeating**, both "on an Intel i7-4770K", scaled per machine by Stockfish 10's bench | `120+1` and `40/900`, scaled the same way (below) |
| Threads | single-CPU entries (CEGT's top entries all are) | Threads=1 for every engine, rated against the lists' single-CPU entries |
| Hash | CCRL Blitz 128 or 256 MB; 40/15 256 or 512 MB | 128 MB (Blitz), 256 MB (40/15) |
| Ponder | off | off: OpenBench never ponders |
| Book | generic, at most 12 moves a side, the same for every engine | `8moves_v3.pgn` (8 moves) |
| Tablebases | CCRL 40/15's header "3-4-5", its About page and Blitz "up to 6" | 3-4-5-man Syzygy on every worker, for both adjudication and the engines (`SyzygyPath`). akimbo has no Syzygy support, which is true of its list games too |
| Builds | testers run the engines' release binaries | Voyager: `make` (D-2's profile-guided build, x86-64-v3). Stockfish: `profile-build` at `x86-64-bmi2`. akimbo: its AVX2 release build. All AVX2-level, as on the i7-4770K |
| Adjudication | not stated | D-41's: resign after 3 moves at ≥ 600 cp (both sides agreeing), draw after move 40 at ≤ 10 cp for 8 moves, and Syzygy adjudication |
| Concurrency | not stated | one game per core, 48 per c8a.12xlarge (32 on 8xlarge), Spot |
| Rating | Bayeselo (CCRL), Ordo (CEGT) | logistic Elo per opponent, combined (`fit.py`) |

**The time control.** CCRL scales each tester's time control by how long Stockfish 10's
`bench` takes on that machine against the i7-4770K's **2054 ms**.
- **The formula,** from a CCRL tester on CCRL's discussion board: "T minutes for 40 moves where
  T = Your time / 2054 x 15 (for 40/15)".
- **The reference,** from the same thread: "an actual result on an actual machine", Graham
  Banks's i7-4770K, with the bmi2 binary and plain `bench` on one core.
  - Source: "CCRL 40/15 Testing Conditions (previously 40/40)",
    kirill-kryukov.com/chess/discussion-board, topic 1486, posts of 2020-11-19 and 2022-10-28.
- **Our check:** the `sf10-ob` build's default `bench` searches 3,939,338 nodes, the reference's
  count.
- **Translated to OpenBench:** it scales both engines' clocks by `scale_nps / (Voyager's bench
  nps on that machine)`. So the gauntlet sets
  `scale_nps = 3,939,338 / 2.054 s × median over machines of (Voyager nps / Stockfish 10 nps)`.
  - Both nps are OpenBench's own benches, run on the same worker under its full 48-game load.
  - They are read from a short calibration test of Voyager against Stockfish 10
    (`gauntlet machines`).
  - Each machine then plays 2'+1" (or 40/15) × its speed relative to the i7-4770K, measured with
    Stockfish 10, as CCRL measures it.
- **Measured 2026-12-02 (test 83, 22 readings on 14 c8a workers under full load):**
  - Voyager's bench ran at 1.122× Stockfish 10's (median; range 1.04–1.13).
  - So `scale_nps = 1,917,886 × 1.122 ≈ 2,150,000`.
  - Under load, a c8a runs Stockfish 10 at 2.99M nps, 1.56× the i7-4770K. So the workers play
    77 s + 0.64 s (Blitz) and 40 moves in 9:38, repeating (40/15).

**Deviations, all deliberate:**
- No 6-man tables: 150 GB doesn't fit the workers' 30 GB disks.
- The CEGT 40/20 estimate comes from the 40/15 games, rated against the opponents' CEGT ratings.
  CEGT's reference machine (an AMD 4200+) and its scaling aren't published.
- The adjudication rules and fastchess's 250 ms time margin are OpenBench's, not any
  particular tester's GUI.
- Stockfish 19 is about 400 Elo above Voyager on Blitz. Lopsided pairings compress Elo
  differences (Stash 25 at 86% in the v1.0.0 run), so its implied rating is reported separately
  as well as combined.

## Results

Main `d16788b` (bench 6,722,040), played 2026-12-02 and 03, 8,004 games:

| List | Voyager | From akimbo 1.0.0 | From Stockfish 19 | v1.0.0 was |
| --- | --- | --- | --- | --- |
| CCRL Blitz | **3560 ± 11** | 3550 ± 12 | 3576 ± 14 | 3304 |
| CCRL 40/15 | **3483 ± 11** | 3483 ± 11 | 3482 ± 14 | 3266 |
| CEGT 40/20 (approximation) | **about 3410** | 3413 ± 13 | 3504 ± 12 | 3149 |

- **The intervals** are 95% and include the opponents' own list errors. Game noise alone is ± 6
  (Blitz) and ± 5 (40/15).
- **Position.** 3560 would be about 58th of the 635 engines on CCRL Blitz's best-versions list,
  and 3483 about 63rd of 550 on 40/15's. Those lists include multi-CPU entries.
- **Blitz: the opponents disagree by 26 Elo**, more than the noise explains (χ² = 16.7 on 1 dof).
  Stockfish 19's figure is the higher one, as a lopsided pairing's compression predicts. The
  near-equal opponent's 3550 is the more cautious reading.
- **40/15: they agree to within 1 Elo.**
- **CEGT: they disagree by 91 Elo, so no average is given** (`fit.py`'s combined 3447 is
  meaningless here). CEGT puts Stockfish 19 and akimbo 247 Elo apart. CCRL 40/15 puts them 155
  apart, and these games measured 156. The akimbo figure is used because it needs the least
  extrapolation. A Blitz-to-CEGT fit over the lists gives 3411 for 3560.

## Runs

### 2026-12-02: main `d16788b` (bench 6,722,040), branch `gauntlet-d16788b`

| Test | Purpose | Opponent | TC | Hash | Games | Result |
| --- | --- | --- | --- | --- | --- | --- |
| 80 | first calibration (too short) | Stockfish 10 | 8+0.08 | 128 | 212 | +80 −41 =91 |
| 81 | smoke | Stockfish 19 | 8+0.08 | 128 | 258 | +0 −184 =74 |
| 82 | smoke | Stash 37 | 8+0.08 | 128 | 216 | +119 −19 =78 |
| 83 | calibration (above) | Stockfish 10 | 8+0.08 | 128 | 3,000 | |
| 84 | smoke | akimbo 1.0.0 | 8+0.08 | 128 | 286 | +44 −96 =146 |
| 85 | B1 | Stockfish 19 | 120+1 | 128 | 2,000 | +4 −1106 =890 (22.4%) |
| 86 | L1 | Stockfish 19 | 40/900 | 256 | 2,000 | +2 −795 =1203 (30.2%) |
| 87 | B2 | akimbo 1.0.0 | 120+1 | 128 | 2,004 | +236 −333 =1435 (47.6%) |
| 88 | L2 | akimbo 1.0.0 | 40/900 | 256 | 2,000 | +216 −158 =1626 (51.4%) |

- Every smoke and calibration test ran with no build failure, crash or time loss, and with
  `syzygy_max = 5` on every worker.
- The 8+0.08 tests used a provisional `scale_nps` (4,000,000, then 2,150,000 for test 84), so
  they are smoke tests, not ratings.
- At 8+0.08 the three smoke tests imply rough Blitz ratings of about:
  - 3480 from Stockfish 19;
  - 3500 from akimbo;
  - 3590 from Stash 37.

  Stash is the outlier, the other reason it was dropped.
- **Spot capacity.** Test 83 ended before 84–86 were queued, and in that gap the scaler released
  all six workers. On relaunch, us-east-2b had no c8a Spot capacity left, and the run started on
  three or four workers in us-east-2a's dearer pool.
  - The `lowest-price` allocation that followed made evictions worse (below).
  - The lesson: queue the next test before the last one ends.
- **Tests 85–88 had no time losses.** Median game length was 53 to 60 moves.
- **Three games in test 88 ended in an engine failure,** too few to move the rating:
  - akimbo played an illegal move in one game and disconnected in the next (worker 757). Both
    count as Voyager wins.
  - Worker 605 recorded one crash and uploaded no PGN, so the engine isn't known. It was a real
    engine crash: the worker was terminated a minute later, not at the time. Workers now save such
    games to S3 as they happen.
- **Compute cost.**
  - EC2 doesn't charge for Spot workers it reclaims in their first hour. That made 38 of the 99
    worker-hours free. Cost Explorer lags by a day, so the figure isn't final.
  - The fleet used about 3,760 vCPU-hours (A.1's tests 89 and 90 included) against about 2,300
    planned. The spend guard also counts the free hours.
- **The spending stop wasn't enforced overnight.** The monitor ran on the local machine, which slept
  from 23:42 to 09:30, and the vCPU-hour line it watched was crossed in that time. A hard stop
  belongs on the server, in the scaler's caps.
- **Worker churn wasted about 30% of the 40/15 compute,** and idle cores at the ends of work
  assignments about 15% more (simulated). 185 workers were launched. EC2 reclaimed 128, and the worker
  group's own zone rebalancing terminated about 49 more.
  - A 40/15 game cost 43 core-minutes overnight. The best long-running workers needed 27–30. The 70
    workers that lasted under 20 minutes finished 16 games between them.
  - **Use `--workload 4` (the default) for long time controls.** These tests used 1, which leaves cores
    idle while the last games of each assignment finish.
  - **The fix (2026-12-03):** more instance types and zones, `price-capacity-optimized` allocation, no
    zone rebalancing, and a spending stop on the server (`ob budget`; `tools/openbench-aws/README.md`).
- **Repeated openings.** OpenBench's successive assignments overlap by half their openings. Pairs that
  repeat an opening correlate at 0.26–0.56, which widens this run's intervals by at most 5%.
