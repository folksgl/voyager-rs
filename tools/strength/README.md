# Strength calibration data (D-46)

D-46's levels are fitted to how Lichess Rapid players of each rating actually play. These tools
build that data. Nothing here is linked into the engine or shipped with it.

| Step | Tool | Output |
| --- | --- | --- |
| Sample | `sample.py` | positions from one month of Lichess Rapid games, per 100-point rating bucket |
| Label | `label.py` | Stockfish's win, draw and loss chances for every legal move of each position |
| Both | `build_data.sh MONTH.pgn.zst OUTDIR` | runs the two, resuming after a stop |

The data lives outside the repository, in `../training/data/strength/`: the month in `raw/` and
the outputs beside it. Run the tools with the training virtualenv's Python, isolated (`-I`), as
`build_data.sh` does.

**The month.** `lichess_db_standard_rated_2026-11.pgn.zst` from database.lichess.org (CC0, 30.9
GB). Check it against Lichess's `sha256sums.txt` before use; `positions.tsv.json` records the hash
it was sampled from.

**The sample.** Rated rapid-pool games between established human players at most 150 points apart,
from ply 10 on, two positions per game side, 25,000 positions per bucket from 800 to 2600. Buckets
short of game sides take up to eight positions per side. 20% of games, by a hash of the game id,
are held out for validation. `sample.py`'s docstring lists every filter and column.

**The labels.** Stockfish 19, one thread, MultiPV over every legal move, `UCI_ShowWDL`, 250,000
nodes, the hash cleared before each position. A move's expected score is `(w + d/2) / 1000` for the
side to move, and its loss is the best move's expected score minus its own. On this workspace's
12-thread machine the 475,000 positions take about 9.5 hours. Stockfish is an external oracle
here, run as a separate process: none of its code, nets or parameters enter Voyager (D-4).
