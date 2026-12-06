# Strength calibration data (D-46)

D-46's levels are fitted to how Lichess Rapid players of each rating actually play. These tools
build that data. Nothing here is linked into the engine or shipped with it.

| Step | Tool | Output |
| --- | --- | --- |
| Sample | `sample.py` | positions from months of Lichess Rapid games, per 100-point rating bucket |
| Label | `label.py` | Stockfish's win, draw and loss chances for every legal move of each position |
| Both | `build_data.sh MONTH.pgn.zst OUTDIR` | runs the two, resuming after a stop |
| Assemble | `assemble.py` | the dataset: buckets taken from several samples, labels reused |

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
