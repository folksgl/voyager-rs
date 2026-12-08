# Strength limiting: how the levels are calibrated

`UCI_LimitStrength` and `UCI_Elo` make Voyager play like a Lichess Rapid player of a given
rating, from 800 to 2347 (D-46). Calibration v2 (2026-12-08) made each level in two steps: its
settings were fitted to how people of some rating move, and its rating was then measured in games
against bots that people have rated. This page says how, and how far to trust the result. The
tools and the data's provenance are in `tools/strength/` (its README).

## What a level is

A level is a node budget and a temperature τ. It searches the root to the budget, giving every
root move an exact score, and draws its move with weight `exp((U(m) − U_max) / τ)`, where `U` is
the score's winning chances (D-46). The budget is how far it sees, and τ how far from its best
move it strays. Before searching, a level plays from a book of what Lichess Rapid players of its
rating group chose, in their proportions, while the position is in it (about the first 6 to 10
plies).

## How the settings were fitted

- **Human moves.** Lichess Rapid games (CC0) from July to November 2026: rated rapid-pool games
  between human players at most 150 points apart, both established (a rating that moved by at
  most 15 points in the game, whatever its result). 3,959,263 positions from 74.0 million games,
  from ply 10 on, about 200,000 per 100-point bucket from 600 to 2300 and all there were above
  (129,262 at 2500, 15,814 at 2600). 20% of games, chosen by a hash of their id, were held out.
- **What each move cost.** Stockfish 19 scored every legal move of every position (250,000
  nodes, win/draw/loss output). A move's loss is the best move's expected score minus its own.
  Stockfish is only the measuring stick: none of its code, nets or parameters is in Voyager.
- **What Voyager would play.** One strength search at 2^19 nodes for every fourth position
  (989,816), logging every completed iteration. By D-46's replay rule this gives the move at every
  smaller budget too.
- **The fit** (`tools/strength/fit2.py`), every 50 points from 600 to 2600, on the training
  games and off the book. The humans' target is a local linear estimate over exact ratings
  (Gaussian, bandwidth 50), so neighbouring targets share data and fall smoothly. τ is set so the
  level's mean loss on the positions those players faced equals theirs. Of the budgets that can
  match it, the cheapest under which the players' own moves are about as likely as under any is
  kept, and budgets rise by at most half a power of two from one setting to the next.
- **The units.** Losses are Stockfish's expected score. A model of win probability by rating,
  fitted to Lichess's analysed games (`tools/strength/units.py`), predicted that losses in its
  units would match results better. A table matched in those units was played against the
  anchors below: its setting matched to players rated 800 played at 990 to 1027, about 100
  points above the setting matched to the same players in Stockfish's units, and it was no closer
  at the top. So Stockfish's units were kept.

## How the ratings were measured

A setting matched to players of some rating doesn't play at that rating: in the anchor games
below, settings 100 points apart played about 65 apart. So the settings were kept, and each row
was given the rating it measured.

- **The anchors.** Thirteen Lichess bots whose engines and settings are public, rated by their
  rapid games against established human players only (`tools/strength/anchors.py`, 863 to 1845),
  each reproduced outside this repository and checked by replaying the bot's own games
  (`replay.py`): dala-700 and dala-900 (lc0 policy sampling), bernstein-2ply and -4ply,
  sargon-1ply, -2ply and -3ply, turochamp-1ply and -2ply (the morlock engines), and maia1, maia5,
  maia9 and maia9_10n (lc0 with the Maia nets). No bot rated above about 1850 has enough games
  against people to anchor anything: the next, maia9_30n, had 145.
- **The games** (`tools/strength/anchor_games.py`), 2026-12-08 on one AWS Spot machine:
  168,000 games in 210 matches, every setting from 600 to 2300 against the anchors near where it
  was expected to play and against the next two settings, 800 games a match. Every game began
  from 4 plies that 800 to 2000 players chose, both colours, and both sides searched to a fixed
  node count or depth, so the time control and the machine don't matter.
- **The fit.** Every player's rating at once by weighted least squares, the anchors' human
  ratings counting as measurements with their errors, setting-against-setting differences divided
  by a fitted self-play factor (1.29), and the intervals widened by 2.09 because the anchors
  disagree more than their errors allow (χ² 759 on 174 degrees of freedom).
- **The transfer test.** Each anchor's rating from the games alone, with its own human rating
  left out. Seven agree with their human ratings within two standard errors. The four lowest all
  play stronger in the games than people rate them, and the three Maia bots weaker:

| Anchor | Human rating (95%) | From the games alone | Difference |
| --- | --- | --- | --- |
| dala-700 | 863 ± 30 | 995 ± 30 | +132 |
| dala-900 | 1023 ± 30 | 1077 ± 26 | +54 |
| bernstein-2ply | 1148 ± 21 | 1284 ± 24 | +136 |
| sargon-1ply | 1228 ± 32 | 1271 ± 22 | +43 |
| sargon-2ply | 1349 ± 32 | 1383 ± 20 | +34 |
| turochamp-1ply | 1361 ± 26 | 1357 ± 21 | −4 |
| bernstein-4ply | 1403 ± 28 | 1402 ± 22 | −1 |
| maia1 | 1503 ± 20 | 1466 ± 21 | −37 |
| turochamp-2ply | 1553 ± 25 | 1525 ± 22 | −28 |
| sargon-3ply | 1633 ± 40 | 1595 ± 22 | −38 |
| maia5 | 1652 ± 20 | 1565 ± 23 | −87 |
| maia9 | 1743 ± 20 | 1657 ± 25 | −86 |
| maia9_10n | 1845 ± 60 | 1800 ± 27 | −45 |

  All thirteen set the scale. Keeping only the seven that agree would leave everything below
  about 1350 to setting-against-setting games alone, and the four that disagree there disagree
  in the same direction, which looks like a property of the scale rather than four bad anchors.
  With only the seven, every setting below 1100 measures 30 to 46 points higher, and the weakest
  plays at 842 instead of 796.

Where each setting played (`tools/strength/relabel.py` smooths the curve over settings, bandwidth
75):

| Setting (matched to players rated) | Measured (95%) | Smoothed | Offset |
| --- | --- | --- | --- |
| 600 | 796 ± 32 | 796 | +196 |
| 700 | 835 ± 30 | 839 | +139 |
| 800 | 893 ± 27 | 896 | +96 |
| 900 | 957 ± 25 | 969 | +69 |
| 1000 | 1058 ± 24 | 1050 | +50 |
| 1100 | 1123 ± 23 | 1122 | +22 |
| 1200 | 1193 ± 21 | 1194 | −6 |
| 1300 | 1274 ± 21 | 1267 | −33 |
| 1400 | 1332 ± 20 | 1335 | −65 |
| 1500 | 1402 ± 20 | 1400 | −100 |
| 1600 | 1474 ± 20 | 1465 | −135 |
| 1700 | 1524 ± 20 | 1525 | −175 |
| 1800 | 1582 ± 21 | 1586 | −214 |
| 1900 | 1652 ± 21 | 1654 | −246 |
| 2000 | 1733 ± 23 | 1734 | −266 |
| 2100 | 1819 ± 24 | 1828 | −272 |
| 2200 | 1924 ± 29 | 1933 | −267 |
| 2300 | 2046 ± 39 | 2047 | −253 |

Above 2300 nothing was measured. The offset held at about −270 from 2000 to 2300, and it is
carried up to the strongest setting, which is why `UCI_Elo` now stops at 2347.

## The table

Each row is where the smoothed curve reaches its rating, its nodes and τ interpolated between the
fitted settings as `UCI_Elo` interpolates between rows.

| `UCI_Elo` | Nodes | τ (millionths) | Setting (matched to players rated) | 95% |
| --- | --- | --- | --- | --- |
| 800 | 556 | 96,782 | 610 | ± 32 |
| 850 | 724 | 88,458 | 720 | ± 29 |
| 900 | 757 | 76,830 | 805 | ± 27 |
| 950 | 1,024 | 71,379 | 876 | ± 26 |
| 1000 | 1,351 | 66,690 | 939 | ± 25 |
| 1050 | 2,048 | 65,590 | 1000 | ± 24 |
| 1100 | 2,048 | 59,396 | 1068 | ± 23 |
| 1150 | 2,048 | 54,239 | 1140 | ± 22 |
| 1200 | 3,099 | 53,813 | 1208 | ± 21 |
| 1250 | 4,981 | 53,052 | 1276 | ± 21 |
| 1300 | 5,793 | 50,363 | 1348 | ± 20 |
| 1350 | 6,912 | 47,666 | 1423 | ± 20 |
| 1400 | 8,192 | 45,633 | 1500 | ± 20 |
| 1450 | 10,021 | 43,354 | 1577 | ± 20 |
| 1500 | 11,585 | 41,007 | 1658 | ± 20 |
| 1550 | 11,585 | 37,893 | 1742 | ± 20 |
| 1600 | 13,601 | 36,095 | 1821 | ± 21 |
| 1650 | 16,384 | 34,401 | 1894 | ± 21 |
| 1700 | 17,628 | 31,900 | 1959 | ± 22 |
| 1750 | 26,531 | 31,276 | 2018 | ± 23 |
| 1800 | 38,562 | 30,681 | 2071 | ± 24 |
| 1850 | 54,707 | 30,082 | 2122 | ± 26 |
| 1900 | 65,536 | 28,693 | 2169 | ± 28 |
| 1950 | 73,545 | 26,888 | 2215 | ± 30 |
| 2000 | 92,682 | 25,751 | 2259 | ± 34 |
| 2050 | 94,651 | 23,951 | 2303 | not measured |
| 2100 | 133,856 | 22,544 | 2353 | not measured |
| 2150 | 189,301 | 21,507 | 2403 | not measured |
| 2200 | 267,712 | 21,012 | 2453 | not measured |
| 2250 | 378,603 | 20,386 | 2503 | not measured |
| 2300 | 524,288 | 19,934 | 2553 | not measured |
| 2347 | 524,288 | 18,571 | 2600 | not measured |

On the same 198,189 held-out positions, every row loses less than the one below it, from 0.1476 a
move at 800 to 0.0235 at 2347.

**The table, played.** A last run played the shipped table itself against the same anchors
(2026-12-08, 120,800 games in 151 matches, every `UCI_Elo` from 800 to 2300 in steps of 50, fitted
the same way). It tests what the first games didn't play: rows between the measured settings, and
each level opening from its own rating's book. Every level from 800 to 2050 measured within 11
points of its label (800 at 811 ± 33, 1500 at 1498 ± 21, 2000 at 1995 ± 36), and every level up to 2050 beat
the one 50 below it in their own match, by 39 to 100 points before the self-play factor. The
matches among levels 2000 to 2300, which search up to 2^19 nodes a move on both sides, didn't
finish in the machine's six hours. No anchor reaches them, so they would only have extended the
chain.

## Held-out results

Each fitted setting against the held-out moves of the players it was matched to (about 4,900
positions a setting, every 100 points shown). The level's figures are exact expectations over its
draw, its book included.

| Matched to | Nodes | τ (millionths) | Human loss | Level's loss | Level plays the human's move | Opening (ply 10–19), human / level | Middlegame | Endgame |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 600 | 512 | 96,547 | 0.0938 | 0.0951 | 13.3% | 0.1390 / 0.1484 | 0.0775 / 0.0753 | 0.0321 / 0.0240 |
| 700 | 724 | 91,217 | 0.0955 | 0.0936 | 14.3% | 0.1331 / 0.1421 | 0.0862 / 0.0763 | 0.0283 / 0.0230 |
| 800 | 724 | 77,109 | 0.0897 | 0.0936 | 16.0% | 0.1235 / 0.1379 | 0.0825 / 0.0804 | 0.0297 / 0.0268 |
| 900 | 1,024 | 68,345 | 0.0856 | 0.0864 | 17.7% | 0.1211 / 0.1316 | 0.0798 / 0.0745 | 0.0245 / 0.0229 |
| 1000 | 2,048 | 65,618 | 0.0810 | 0.0827 | 19.1% | 0.1171 / 0.1289 | 0.0734 / 0.0713 | 0.0337 / 0.0275 |
| 1100 | 2,048 | 56,929 | 0.0828 | 0.0810 | 20.1% | 0.1117 / 0.1220 | 0.0837 / 0.0742 | 0.0299 / 0.0283 |
| 1200 | 2,896 | 53,956 | 0.0786 | 0.0786 | 21.1% | 0.1014 / 0.1170 | 0.0844 / 0.0751 | 0.0274 / 0.0269 |
| 1300 | 5,793 | 52,996 | 0.0751 | 0.0741 | 21.7% | 0.1067 / 0.1153 | 0.0740 / 0.0697 | 0.0305 / 0.0240 |
| 1400 | 5,793 | 47,384 | 0.0772 | 0.0718 | 22.5% | 0.1036 / 0.1082 | 0.0784 / 0.0702 | 0.0387 / 0.0279 |
| 1500 | 8,192 | 45,613 | 0.0695 | 0.0685 | 23.2% | 0.0877 / 0.1009 | 0.0753 / 0.0687 | 0.0293 / 0.0252 |
| 1600 | 11,585 | 43,388 | 0.0687 | 0.0687 | 24.0% | 0.0834 / 0.0992 | 0.0732 / 0.0667 | 0.0360 / 0.0331 |
| 1700 | 11,585 | 39,371 | 0.0646 | 0.0680 | 24.3% | 0.0756 / 0.0958 | 0.0712 / 0.0696 | 0.0317 / 0.0293 |
| 1800 | 11,585 | 36,028 | 0.0619 | 0.0633 | 26.0% | 0.0685 / 0.0908 | 0.0702 / 0.0655 | 0.0313 / 0.0269 |
| 1900 | 16,384 | 34,148 | 0.0605 | 0.0604 | 27.9% | 0.0691 / 0.0869 | 0.0672 / 0.0613 | 0.0323 / 0.0291 |
| 2000 | 23,170 | 31,496 | 0.0583 | 0.0580 | 29.0% | 0.0637 / 0.0799 | 0.0662 / 0.0615 | 0.0312 / 0.0260 |
| 2100 | 46,341 | 30,430 | 0.0548 | 0.0531 | 30.3% | 0.0551 / 0.0748 | 0.0653 / 0.0560 | 0.0262 / 0.0238 |
| 2200 | 65,536 | 27,210 | 0.0510 | 0.0499 | 31.5% | 0.0512 / 0.0709 | 0.0597 / 0.0525 | 0.0286 / 0.0218 |
| 2300 | 92,682 | 24,024 | 0.0437 | 0.0470 | 34.1% | 0.0375 / 0.0605 | 0.0518 / 0.0509 | 0.0290 / 0.0234 |
| 2400 | 185,364 | 21,532 | 0.0408 | 0.0421 | 35.4% | 0.0347 / 0.0555 | 0.0496 / 0.0473 | 0.0261 / 0.0213 |
| 2500 | 370,728 | 20,406 | 0.0362 | 0.0376 | 36.6% | 0.0307 / 0.0465 | 0.0429 / 0.0447 | 0.0264 / 0.0164 |
| 2600 | 524,288 | 18,571 | 0.0313 | 0.0324 | 38.8% | 0.0301 / 0.0472 | 0.0371 / 0.0358 | 0.0204 / 0.0151 |

A 50-point step in rating changes the humans' loss by only about 2%, so each setting's own
held-out figure is accurate to a few of those steps; the fit's targets, which pool neighbouring
ratings, are accurate to about one. The levels still lose more than their humans in the opening
past the book, and less in the endgame, at every rating: the main known gap in how they play.

## Engine ladder (1.1.0's table)

These games were played with 1.1.0's table, whose 19 rows were labelled by the human fit
alone (853 to 2629): a level here is named by its 1.1.0 label, not by today's `UCI_Elo`. They
still show what the anchor games later confirmed, that the human fit spread the levels too far
apart. A cross-check in engine games, played on OpenBench on 2026-12-07 (fixed-games tests 109–136,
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

- **The scale is borrowed from bots.** The ratings rest on bots that people rated, not on games
  between people and Voyager. The anchors' own disagreement (above) is the best measure of that
  borrowing's error: about ±100 points below 1350, where the four lowest bots differ from the
  rest of the scale by 40 to 140 points, and perhaps ±50 to ±75 from 1350 to 2000.
- **Nothing above 2000 is measured.** No bot rated above about 1850 by people could anchor them,
  so rows 2050 to 2347 carry the offset measured from 2000 to 2300. They could be off by 100 to
  150 points either way.
- **What the games didn't play.** A row between two played settings is interpolated, and a level
  now opens from its own rating's book group, not its setting's. Both effects are small beside the
  intervals above.
- **How people play against Voyager**, the website's untimed games, and whether its players are
  like Lichess's pool can only be learned from real games.
- The top rows use the full 2^19 nodes: about 2 s a move in a desktop browser's WebAssembly
  build.
- The levels were fitted at a 16 MiB table (`strength::HASH_MB`) and Voyager's release search. A
  new net or search change can move them. `tests/strength_calibration.rs` catches drift beyond
  10%, and is run at each release.
