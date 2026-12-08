# Strength calibration data (D-46)

D-46's levels are fitted to how Lichess Rapid players of each rating actually play. These tools
build that data. Nothing here is linked into the engine or shipped with it.

| Step | Tool | Output |
| --- | --- | --- |
| Sample | `sample.py` | positions from months of Lichess Rapid games, per 100-point rating bucket |
| Label | `label.py` | Stockfish's win, draw and loss chances for every legal move of each position |
| Both | `build_data.sh MONTH.pgn.zst OUTDIR` | runs the two, resuming after a stop |
| Assemble | `assemble.py` | the dataset: buckets taken from several samples, labels reused |
| Book | `book_games.py`, `examples/strength_book.rs`, `book.py` | the strength book, `search/strength/book.bin` |
| Log | `examples/strength_log.rs` | Voyager's strength search over every position, each iteration kept |
| Fit | `fit.py` | the table's rows, and the held-out report (`docs/strength.md`) |
| Fixture | `fixture.py` | `tests/data/strength-fixture.tsv`, the drift check's positions and expected losses |
| Ladder | `ladder.py`, `tools/gauntlet/gauntlet` | the levels' engine games: the chain and CCRL Blitz ratings (`docs/strength.md`) |
| Anchors | `anchors.py` | every rated rapid bot game in the months; each bot's Rapid performance against established humans alone |
| Replay | `replay.py` | whether a reproduced bot plays the moves the real bot played in its own games |
| Units | `units.py` | win probability by rating from Lichess's analysed games, and whether losses measured in it add up to results |
| Spot | `strength_box.sh` | one AWS Spot machine for the labels, the log or the anchor games, watched and relaunched |
| Anchor games | `anchor_games.py` | the levels against the anchors and each other, and every level's Lichess Rapid rating from them |
| Fit v2 | `fit2.py` | settings every 50 points, matched to a smooth human target (calibration v2) |
| Relabel | `relabel.py` | the table: fit2's settings, each given the rating the anchor games measured |

The data lives outside the repository, in `../training/data/strength/`: the month in `raw/` and
the outputs beside it. Run the tools with the training virtualenv's Python, isolated (`-I`), as
`build_data.sh` does.

**The months.** `lichess_db_standard_rated_2026-MM.pgn.zst` from database.lichess.org (CC0, about
30 GB each): November 2026 for the whole range, July to October for its top. Check each against
Lichess's `sha256sums.txt` before use; each `positions.tsv.json` records the hashes it was sampled
from.

**The sample.** Rated rapid-pool games between established human players at most 150 points apart,
from ply 10 on, two positions per game side, 25,000 positions per bucket from 800 to 2600. Buckets
short of game sides take up to eight positions per side. 20% of games, by a hash of the game id,
are held out for validation. `sample.py`'s docstring lists every filter and column. The 2026-11 and
top samples predate a fix to the move tokenizer: a move followed by two comments (a draw offer, then
the clock) made the game unparseable, so those games, about 0.4%, were left out.

**The top of the range.** One month has too few established players above 2500: November gave the
2600 bucket 356 game sides, 2,048 positions. So buckets 2500 and 2600 are sampled from five months,
July to November 2026, in one `sample.py` run, and `assemble.py` builds the dataset from November's
sample for 800 to 2400 and that one for 2500 to 2600. It copies the labels already computed for its
positions, so `label.py` labels only the new ones:

```sh
assemble.py dataset --part 2026-11/positions.tsv:800-2400 --part top/positions.tsv:2500-2600 \
    --labels 2026-11/labels.jsonl
label.py dataset/positions.tsv dataset/labels.jsonl
```

**The labels.** Stockfish 19, one thread, MultiPV over every legal move, `UCI_ShowWDL`, 250,000
nodes, the hash cleared before each position. A move's expected score is `(w + d/2) / 1000` for the
side to move, and its loss is the best move's expected score minus its own. On this workspace's
12-thread machine that is about 22 positions a second: November's 431,628 took about 5.5 hours. Stockfish is an external oracle
here, run as a separate process: none of its code, nets or parameters enter Voyager (D-4).

**The book** (D-46's 2026-12-06 amendment). The openings of every game `sample.py` would keep,
held-out games excluded, from all five months:

| Month | SHA-256 |
| --- | --- |
| `lichess_db_standard_rated_2026-07.pgn.zst` | `68738b1c448f051dc8d42db645d5b01749988a3bc1c24981adfe44ea92060dc7` |
| `lichess_db_standard_rated_2026-08.pgn.zst` | `6bf6fa8a5dee7bb81d1874ac312160060daf12f18a29dc2740a3bf6f5e5e6248` |
| `lichess_db_standard_rated_2026-09.pgn.zst` | `1de8eb64fed443f4be310c779e8d60a13bcfc6e3b104bcb39a018eb056edec89` |
| `lichess_db_standard_rated_2026-10.pgn.zst` | `043906ebfade1bfeb7c00087590fac505370936c028525e4722e2dbd4986ae86` |
| `lichess_db_standard_rated_2026-11.pgn.zst` | `6e38c29d29932374257debcf3cf8aab1c19d4aa4f5cccb798a370b9771530774` |

```sh
book_games.py raw/MONTH.pgn.zst book/games-MONTH.txt                 # each month, about 15 min
strength_book scan book/shards book/games-*.txt                         # under a minute
strength_book count book/shards book/candidates.bin --min 20
strength_book keys dataset/positions.tsv book/dataset-keys.tsv
book.py explore book/candidates.bin book/dataset-keys.tsv dataset       # size against coverage
book.py pack book/candidates.bin crates/voyager/src/search/strength/book.bin --min 800
```

44.8 million games gave 1.02 billion moves. `explore`'s table, with the rating groups 800, 1100,
1400, 1700, 2000 and 2300–2699 (the share of the groups' moves in the first 24 plies that the book
plays, then the share of the dataset's positions from ply 10 to 19 it covers):

| min | Positions | MiB | Opening moves from the book | Dataset ply 10–19 covered |
| --- | --- | --- | --- | --- |
| 100 | 179,499 | 12.82 | 38% / 43% / 45% / 47% / 45% / 36% | 7% / 14% / 18% / 20% / 20% / 10% |
| 400 | 41,710 | 3.51 | 34% / 38% / 40% / 40% / 38% / 28% | 3% / 7% / 10% / 11% / 10% / 3% |
| **800** | **20,275** | **1.74** | **31% / 35% / 37% / 37% / 34% / 24%** | **2% / 5% / 7% / 7% / 7% / 1%** |
| 1600 | 9,713 | 0.83 | 29% / 33% / 34% / 34% / 31% / 21% | 1% / 3% / 5% / 5% / 4% / 0% |

A book of 100-point buckets was measured first: 18 MiB at a threshold of 50 for less coverage,
because each position carried 19 weight rows. A rebuild is needed only if D-11's keys change
(`book.rs`'s fingerprint test fails) or for new months: the book doesn't depend on the engine.

**Refitting** (when `tests/strength_calibration.rs` fails, or for a new net). The labels and the
book don't depend on Voyager, so only the log, the fit and the fixture are redone:

```sh
cargo build --release -p voyager --example strength_log
target/release/examples/strength_log dataset/positions.tsv dataset/voyager-BENCH.jsonl  # ~3 h
fit.py dataset dataset/voyager-BENCH.jsonl --book crates/voyager/src/search/strength/book.bin \
    --keys book/dataset-keys.tsv > dataset/fit-BENCH.md          # rows for strength::TABLE
fixture.py dataset dataset/voyager-BENCH.jsonl dataset/fit-BENCH.json \
    --book crates/voyager/src/search/strength/book.bin --keys book/dataset-keys.tsv \
    > crates/voyager/tests/data/strength-fixture.tsv
```

**The engine ladder** (D-46's cross-check on OpenBench; needs the user's go-ahead for the fleet).
Fixed-games tests from `tools/gauntlet/gauntlet create`, with each side's options set:

```sh
LV="Threads=1 Hash=16 UCI_LimitStrength=true UCI_Elo="
tools/gauntlet/gauntlet create --dev main --tc 120+1 --scale-nps 2150000 --hash 16 --games 400 \
    --engine Voyager --repo https://github.com/folksgl/voyager-rs --branch main --bench BENCH \
    --dev-options "${LV}1051" --base-options "${LV}853"            # one link of the chain
tools/gauntlet/gauntlet create --dev main --tc 120+1 --scale-nps 2150000 --hash 128 --games 400 \
    --engine Stockfish --repo https://github.com/folksgl/Stockfish --branch sf19-ob --bench 2497913 \
    --dev-options "${LV}2044" --base-options "Threads=1 Hash=128 UCI_LimitStrength=true UCI_Elo=1800"
tools/gauntlet/gauntlet counts ID... > ladder/counts.jsonl
ladder.py ladder/counts.jsonl tools/gauntlet/anchors.tsv "CCRL Blitz" > ladder/ladder.md
```

The 2026-12-07 counts and fit are in `training/data/strength/ladder/`.


**Borrowed anchors** (calibration v2). Some open-source Lichess bots earned their Rapid ratings
in thousands of games against people. Played against the levels, they carry that human scale
across without Voyager playing anyone. Three steps, all local:

```sh
anchors.py extract raw/2026-*/…pgn.zst raw/…2026-11.pgn.zst anchors/   # ~17 min, one process a month
anchors.py rate anchors/ > anchors/rate.md      # each bot's performance against established humans
anchors.py games anchors/ maia1 anchors/games/maia1.tsv
replay.py anchors/games/maia1.tsv --set WeightsFile=maia-1100.pb.gz --set Backend=eigen -- lc0
```

The bots' engines and weights live outside this repository, in `chess/anchors/`: several are
GPL (lc0, Maia), and they are measuring instruments like Stockfish, never part of Voyager. A copy
counts as the bot only if `replay.py` shows it playing the bot's moves out of book (a sampled
bot, with `--policy`, as likely as its own draws). The filter for established humans doesn't
depend on the result (`sample.established`, which `sample.py` uses too): filtering on the rating change itself drops more
of the games a human won, which inflated a bot by up to 20 points.

**Win probability by rating.** About a fifth of Lichess's rated rapid games carry Lichess's own
engine evaluation after every move. `units.py extract` keeps those between established humans,
`units.py fit` estimates each rating's expected score from an evaluation (binned, monotone), and
`units.py check` and `units.py mixed` test whether per-move losses measured in it add up to
results, in games between equals and between players about 100 points apart.

**Anchor games** (calibration v2, Phase 3). The levels play the verified anchors and the anchors
play each other, on one Spot machine (`strength_box.sh`, which runs Phase 2's labels and log
too), since the anchors' engines don't fit OpenBench's build and bench. `chess/anchors/run/engines.tsv` names each anchor's command, settings and human rating;
`openings-4ply.pgn` holds the 4,610 distinct first four plies that 800–2000 players chose at
least 50 times in November 2026. Launching needs the user's go-ahead:

```sh
anchor_games.py plan ../anchors/run/engines.tsv --levels 853,900:2000:50 > ../anchors/run/pairings.tsv
JOB=anchors strength_box.sh watch   # launch, pull every 3 min, relaunch after interruptions, down
JOB=anchors strength_box.sh status  # progress; `clean` deletes the key pair and security group
anchor_games.py fit ../anchors/run/engines.tsv ../anchors/run/games --json fit.json > fit.md
```

The local harness check found two faults before any money was spent: lc0's policy output writes
castling as the king taking its rook, which the dala adapter now converts as the bots' client
does, and morlock's bernstein sends a null move when it sees no move it wants, which on Lichess
forfeits too, so it counts as a loss. On the machine, lc0 needs `libz.so` linked to zlib's
runtime library, which `push` does.

**Calibration v2, Phase 2: more positions and the table v2.** A new sample under the
result-independent filter, from all five months, 600 to 2600, labelled and logged on Spot:

```sh
sample.py raw/…07 raw/…08 raw/…09 raw/…10 raw/…11 v2/positions.tsv --low 600 --per-bucket 200000   # ~75 min
awk 'NR == 1 || (NR - 2) % 4 == 0' v2/positions.tsv > v2/log-positions.tsv     # Voyager's log: every 4th
strength_book keys v2/positions.tsv v2/keys.tsv
JOB=labels PARTS=2 SLOT=1 strength_box.sh watch   # and SLOT=2: ~2.4 h each at ~225 positions/s
JOB=log strength_box.sh watch                     # strength_log over log-positions.tsv
fit2.py v2 units/units.json --units human --book …/book.bin --keys v2/keys.tsv > v2/fit2.md
fit2.py v2 units/units.json --rows 600:2600:50 --out fit2-sf-600 \
    --book … --keys … > v2/fit2-sf-600.md                                            # the one kept
```

The 2026-12-07 sample: 3,959,263 positions from 74.0 million rapid games, about 200,000 in each
100-point bucket from 600 to 2300, and 226,885, 129,262 and 15,814 in the thin buckets 2400, 2500
and 2600 (up to eight positions per game side there). Labelling ran at about 225 positions a second
on a c7a.16xlarge, 3.5 per vCPU: the whole sample cost about $4.50 of Spot time. `fit2.py`'s
docstring gives its method. Each fit takes about 50 minutes here; the first caches the joined data
(`fit2-cache.npz`, 1.4 GB).

**Calibration v2, Phase 3: the table.** Each candidate table was built into its own Voyager, in a
worktree whose `TABLE` held the fit's rows (`fit2.md` prints them), and played the anchors on its
own Spot machine, two at once (`SLOT` names the machine, `RUN` its directory):

```sh
anchor_games.py plan $RUN/engines.tsv --levels 600:2300:50 --anchor-reach -1 --expect $RUN/expect.tsv > $RUN/pairings.tsv
RUN=../anchors/run-v2-sf VOYAGER=../anchors/run-v2-sf/voyager JOB=anchors SLOT=1 strength_box.sh watch
anchor_games.py fit $RUN/engines.tsv $RUN/games --json $RUN/fit.json > $RUN/fit.md   # all 13 anchors
relabel.py v2/fit2-sf-600.json ../anchors/run-v2-sf/fit.json --json v2/relabel.json > v2/relabel.md
fixture.py dataset dataset/voyager-6485777.jsonl v2/relabel.json --book … --keys book/dataset-keys.tsv \
    > crates/voyager/tests/data/strength-fixture.tsv
```

`expect.tsv` paired each setting with the anchors near where it would play, not near its nominal
rating: each setting's mean loss on the held-out positions, matched to 1.1.0's levels' and read
off where the first anchor run measured those. It was within about 40 points of what the games
then measured. Anchor-against-anchor matches weren't replayed (`--anchor-reach -1`): the fit
leaves them out, and they don't depend on the table. On 2026-12-08 the runs took 1.7 hours each
(about 165,000 games on a c7a.16xlarge). The table matched in human units played its setting
matched to 800 at about 1000, about 100 points above the other's, and was dropped;
`docs/strength.md` has the kept table's measurements.

A last run played the shipped table (`../anchors/run-v2-final`, plain `plan --levels 800:2300:50`,
since the labels are now the expected ratings). Levels above 2000 search 94,000 to 524,288 nodes a
move: their matches against each other take hours, and ten were still running when the machine
powered itself off at six hours, which cost about $5.50 instead of $2. Run such levels on their own
machine with a larger HOURS, or leave them out: no anchor reaches them.
