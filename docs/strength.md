# Strength limiting: how the levels are calibrated

`UCI_LimitStrength` and `UCI_Elo` make Voyager play like a Lichess Rapid player of a given
rating, from 853 to 2629 (D-46). This page says how the levels were fitted and how well they
match the people they imitate. The tools and the data's provenance are in `tools/strength/`.

## What a level is

A level is a node budget and a temperature τ. It searches the root to the budget, giving every
root move an exact score, and draws its move with weight `exp((U(m) − U_max) / τ)`, where `U` is
the score's winning chances (D-46). The budget is how far it sees, and τ how far from its best
move it strays. Before searching, a level plays from a book of what Lichess Rapid players of its
rating group chose, in their proportions, while the position is in it (about the first 6 to 10
plies).

## How it was fitted

- **Human moves.** Lichess Rapid games (CC0) from November 2026, and July to November 2026 for
  the thin top of the range: rated rapid-pool games between established human players at most
  150 points apart. 446,923 positions from ply 10 on, about 25,000 per 100-point bucket from 800
  to 2600. 20% of games, chosen by a hash of their id, were held out.
- **What each move cost.** Stockfish 19 scored every legal move of every position (250,000
  nodes, win/draw/loss output). A move's loss is the best move's expected score minus its own.
  Stockfish is only the measuring stick: none of its code, nets or parameters is in Voyager.
- **What Voyager would play.** One strength search per position at 2^19 nodes, logging every
  completed iteration. By D-46's replay rule this gives the move at every smaller budget too.
- **The fit**, per bucket, on the training games and off the book: τ is set so the level's mean
  loss equals its humans'. Of the budgets that can match it, the cheapest one under which the
  humans' own moves are about as likely as under any is kept, never below the bucket under it.
  Where noise made a bucket's humans lose more than the bucket below, the two targets are pooled.

## Held-out results

Each bucket's level against that bucket's held-out human moves (about 4,700 positions each). The
level's figures are exact expectations over its draw, its book included.

| Bucket | Level | Nodes | τ (millionths) | Human loss | Level's loss | Moves losing ≥ 0.30, human / level | Level plays the human's move | In book |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 800 | 853 | 724 | 74,578 | 0.0909 | 0.0904 | 13.1% / 13.4% | 16.5% | 0.6% |
| 900 | 953 | 1,024 | 65,355 | 0.0858 | 0.0887 | 12.1% / 13.4% | 19.0% | 0.7% |
| 1000 | 1051 | 1,024 | 52,487 | 0.0855 | 0.0804 | 12.2% / 12.2% | 20.9% | 1.0% |
| 1100 | 1151 | 2,896 | 57,257 | 0.0747 | 0.0770 | 10.5% / 11.8% | 20.5% | 1.5% |
| 1200 | 1251 | 2,896 | 51,451 | 0.0767 | 0.0750 | 10.8% / 11.3% | 21.9% | 1.5% |
| 1300 | 1350 | 5,793 | 50,488 | 0.0777 | 0.0737 | 11.1% / 11.1% | 22.3% | 1.4% |
| 1400 | 1450 | 8,192 | 47,498 | 0.0741 | 0.0716 | 10.5% / 10.6% | 23.8% | 2.2% |
| 1500 | 1550 | 8,192 | 42,992 | 0.0686 | 0.0699 | 9.4% / 10.1% | 25.0% | 1.9% |
| 1600 | 1649 | 11,585 | 42,294 | 0.0670 | 0.0673 | 9.4% / 9.7% | 24.7% | 1.9% |
| 1700 | 1749 | 11,585 | 37,469 | 0.0649 | 0.0646 | 9.1% / 9.1% | 25.3% | 1.6% |
| 1800 | 1848 | 11,585 | 33,288 | 0.0601 | 0.0608 | 8.7% / 8.3% | 27.5% | 1.4% |
| 1900 | 1946 | 16,384 | 30,874 | 0.0601 | 0.0587 | 8.3% / 7.8% | 29.3% | 1.7% |
| 2000 | 2044 | 32,768 | 30,267 | 0.0554 | 0.0538 | 7.6% / 6.7% | 29.4% | 1.0% |
| 2100 | 2142 | 46,341 | 29,216 | 0.0513 | 0.0546 | 6.9% / 6.9% | 30.9% | 1.4% |
| 2200 | 2241 | 92,682 | 26,329 | 0.0475 | 0.0468 | 6.2% / 5.6% | 32.8% | 1.6% |
| 2300 | 2341 | 262,144 | 24,786 | 0.0423 | 0.0454 | 5.1% / 5.1% | 33.0% | 0.1% |
| 2400 | 2438 | 370,728 | 21,217 | 0.0376 | 0.0378 | 4.7% / 3.9% | 36.5% | 0.2% |
| 2500 | 2537 | 524,288 | 20,643 | 0.0352 | 0.0349 | 4.5% / 3.4% | 36.6% | 0.1% |
| 2600 | 2629 | 524,288 | 17,892 | 0.0322 | 0.0309 | 3.6% / 2.8% | 39.7% | 0.1% |

Every level is within two standard errors of its humans' mean loss; the human figures are only
accurate to about ±3–5% per bucket. The level spreads its mistakes a little differently: slightly
more small ones, and at the top fewer large ones.

By phase, on the same games:

| Bucket | Opening (ply 10–19), human / level | Middlegame | Endgame |
| --- | --- | --- | --- |
| 800 | 0.1253 / 0.1348 | 0.0817 / 0.0772 | 0.0421 / 0.0314 |
| 900 | 0.1085 / 0.1294 | 0.0857 / 0.0808 | 0.0367 / 0.0247 |
| 1000 | 0.1112 / 0.1173 | 0.0838 / 0.0725 | 0.0394 / 0.0305 |
| 1100 | 0.1048 / 0.1155 | 0.0692 / 0.0683 | 0.0386 / 0.0352 |
| 1200 | 0.0985 / 0.1126 | 0.0761 / 0.0695 | 0.0438 / 0.0305 |
| 1300 | 0.1065 / 0.1083 | 0.0782 / 0.0708 | 0.0307 / 0.0280 |
| 1400 | 0.0928 / 0.1027 | 0.0751 / 0.0671 | 0.0418 / 0.0356 |
| 1500 | 0.0767 / 0.0982 | 0.0775 / 0.0716 | 0.0342 / 0.0286 |
| 1600 | 0.0840 / 0.1017 | 0.0731 / 0.0662 | 0.0284 / 0.0278 |
| 1700 | 0.0824 / 0.0965 | 0.0705 / 0.0636 | 0.0259 / 0.0262 |
| 1800 | 0.0746 / 0.0883 | 0.0656 / 0.0611 | 0.0269 / 0.0277 |
| 1900 | 0.0606 / 0.0821 | 0.0676 / 0.0609 | 0.0359 / 0.0243 |
| 2000 | 0.0554 / 0.0745 | 0.0627 / 0.0563 | 0.0350 / 0.0247 |
| 2100 | 0.0537 / 0.0762 | 0.0592 / 0.0580 | 0.0274 / 0.0231 |
| 2200 | 0.0467 / 0.0650 | 0.0585 / 0.0511 | 0.0210 / 0.0202 |
| 2300 | 0.0325 / 0.0615 | 0.0540 / 0.0493 | 0.0206 / 0.0200 |
| 2400 | 0.0286 / 0.0503 | 0.0464 / 0.0420 | 0.0243 / 0.0174 |
| 2500 | 0.0243 / 0.0463 | 0.0425 / 0.0396 | 0.0263 / 0.0156 |
| 2600 | 0.0256 / 0.0446 | 0.0376 / 0.0330 | 0.0250 / 0.0160 |

The levels still lose more than their humans in the opening past the book, and less in the
endgame, at every rating. Positions from ply 10 on are too varied for a book of reasonable size
to cover (`tools/strength/README.md` has the measurements), so this is the main known gap.

Every level's search on the same 89,190 held-out positions, which shows the levels rise in
strength at every step:

| Level | Loss | Moves losing ≥ 0.30 |
| --- | --- | --- |
| 853 | 0.1304 | 19.98% |
| 953 | 0.1179 | 18.05% |
| 1051 | 0.1040 | 15.74% |
| 1151 | 0.0981 | 14.90% |
| 1251 | 0.0915 | 13.77% |
| 1350 | 0.0849 | 12.70% |
| 1450 | 0.0778 | 11.49% |
| 1550 | 0.0727 | 10.58% |
| 1649 | 0.0690 | 9.95% |
| 1749 | 0.0633 | 8.94% |
| 1848 | 0.0582 | 8.04% |
| 1946 | 0.0529 | 7.09% |
| 2044 | 0.0484 | 6.31% |
| 2142 | 0.0455 | 5.79% |
| 2241 | 0.0392 | 4.69% |
| 2341 | 0.0342 | 3.82% |
| 2438 | 0.0291 | 2.97% |
| 2537 | 0.0273 | 2.68% |
| 2629 | 0.0242 | 2.22% |

## Engine ladder

A cross-check in engine games, played on OpenBench on 2026-12-07 (fixed-games tests 109–136,
9,700 games, about $4 of AWS), at the gauntlet's CCRL Blitz conditions (`docs/gauntlet.md`):
2'+1" scaled to the reference machine, one thread, `8moves_v3.pgn`, Syzygy adjudication. The
levels ran with `Hash` 16 and their opponents with 128. The counts are fitted by
`tools/strength/ladder.py`.

**Every level beats the one below it**, by far more than chance (400 to 1,000 games a pair):

| Lower | Higher | Higher's score | Elo gap (95% CI) | Higher is stronger |
| --- | --- | --- | --- | --- |
| level 853 | level 1051 | 84.0% | +288 (+249, +334) | yes |
| level 1051 | level 1251 | 72.0% | +164 (+133, +197) | yes |
| level 1251 | level 1450 | 77.3% | +213 (+181, +250) | yes |
| level 1450 | level 1649 | 70.6% | +152 (+130, +175) | yes |
| level 1649 | level 1848 | 76.0% | +200 (+168, +235) | yes |
| level 1848 | level 2044 | 83.8% | +285 (+259, +315) | yes |
| level 2044 | level 2241 | 83.7% | +284 (+250, +324) | yes |
| level 2241 | level 2438 | 92.3% | +432 (+391, +483) | yes |
| level 2438 | level 2629 | 75.5% | +195 (+161, +233) | yes |

Two hundred human rating points is a 76% expected score, so the levels are a little further apart
against each other than people are. Part of that is self-play: levels that share an evaluation and
a search exploit each other's blind spots, and against other engines the gaps shrink by about 15%
(below). The largest step, 2241 to 2438, is where the node budget quadruples; the human fit puts
the two rows 200 points apart, and the engine games see a bigger jump there.

**On CCRL Blitz**, the engine list, the levels sit 190 to 470 points below their Lichess numbers:

| Level (Lichess Rapid) | CCRL Blitz | 95% CI |
| --- | --- | --- |
| 853 | 503 | ± 119 |
| 1051 | 754 | ± 101 |
| 1251 | 896 | ± 89 |
| 1450 | 1080 | ± 78 |
| 1649 | 1209 | ± 75 |
| 1848 | 1375 | ± 72 |
| 2044 | 1619 | ± 71 |
| 2241 | 1862 | ± 70 |
| 2438 | 2249 | ± 66 |
| 2629 | 2432 | ± 61 |

- **The anchors.** Stockfish 19 at `UCI_Elo` 1320, 1500, 1800, 2200, 2400 and 2600, and Stash 25.0
  (CCRL Blitz 2933 ± 18). Stockfish's own strength levels were fitted by its developers to games
  against Stash versions and "cover CCRL Blitz Elo from 1320 to 3190, approximately"; the fit
  treats each as ± 100.
- **Why not old Stash versions directly.** Their benches can't pass OpenBench's check, which runs
  one per core at once and demands identical node counts. v13 to v19 race between starting a
  search and waiting for it (different counts on every parallel run, and v19 crashes), and v20.0.1
  and v21.0 hang on the workers. Stash 25 is the weakest version known to pass there.
- **The fit.** All pairings at once: level-against-level differences divided by a fitted
  self-play factor (1.15), anchors held at their ratings with their errors. The anchors disagree
  somewhat (χ² 26.6 on 9 degrees of freedom; Stockfish's 2200 and 2600 played only about 150
  points apart against level 2629), so the intervals are widened by 1.72. Without Stash 25 every
  rating moves by 54 points or less.
- **What it means.** Human and engine pools are different scales, so the offset says nothing about
  the human calibration. It gives each level a figure on the list engine authors use. Levels below
  about 1300 on CCRL Blitz are rated through the chain alone, since no anchor reaches that low.

## Limits of the evidence

- Matching how much a level loses per move isn't proof that it scores 50% against people of its
  rating. The engine ladder confirms the order and spacing, not the human scale. No games against
  people have been played; expect an error of perhaps 100 to 150 points,
  of unknown sign, until they are.
- The top two levels use the full 2^19 nodes, separated only by τ: about 2 s a move in a desktop
  browser's WebAssembly build. More nodes would make them more human, and slower.
- The levels were fitted at a 16 MiB table (`strength::HASH_MB`) and Voyager's release search. A
  new net or search change can move them. `tests/strength_calibration.rs` catches drift beyond
  10%, and is run at each release.
