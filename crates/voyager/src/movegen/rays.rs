//! Square-pair geometry: what lies between two squares, and the line through them.
//!
//! Two 64 × 64 tables, built by `const fn` from the same single-step walk the ray-walk
//! sliders use, so the geometry here cannot disagree with the attack geometry about which
//! squares a ray passes through. Both are empty for a pair of squares that share no rank,
//! file or diagonal.
//!
//! - [`between`] is the squares strictly between two aligned squares. S1.8 reads it twice per
//!   node at most: once per enemy slider aimed at the king, to decide whether a single piece
//!   of ours stands in the way (a pin) or nothing does (a check); and once to build the check
//!   mask, the squares a non-king move must land on to answer a single slider check. The
//!   evasion generator blocks on exactly those squares.
//! - [`line`] is the whole edge-to-edge line through two aligned squares. A pinned piece may
//!   move only along the line through its king and itself, which is one lookup here.
//!
//! 64 KiB together, as statics: like the magic tables, a `const` would be copied into every
//! use site, and like them, no build script and no checked-in derived data (D-7).

use crate::board::{Bitboard, Square};

use super::attacks::{Direction, step};

/// The eight ray directions, each followed in this array by its own opposite.
///
/// The pairing is what [`build_line`] relies on: the line through two squares is the walk in
/// one direction, the walk in the opposite one, and the square itself.
const DIRECTIONS: [Direction; 8] = [
    Direction::North,
    Direction::South,
    Direction::East,
    Direction::West,
    Direction::NorthEast,
    Direction::SouthWest,
    Direction::NorthWest,
    Direction::SouthEast,
];

/// The union of two sets, in a form const evaluation accepts (`BitOr` is not a `const fn`).
const fn union(a: Bitboard, b: Bitboard) -> Bitboard {
    Bitboard::from_bits(a.bits() | b.bits())
}

/// The index of the one square in a single-square set.
#[allow(
    clippy::cast_possible_truncation,
    reason = "trailing_zeros of a non-empty u64 is below 64"
)]
const fn index_of(single: Bitboard) -> usize {
    single.bits().trailing_zeros() as usize
}

/// Every square reached walking from `square` in `direction` to the edge, excluding `square`.
const fn ray_to_edge(square: Square, direction: Direction) -> Bitboard {
    let mut reached = Bitboard::EMPTY;
    let mut current = Bitboard::from_square(square);
    loop {
        current = step(direction, current);
        if current.is_empty() {
            return reached;
        }
        reached = union(reached, current);
    }
}

/// Builds [`BETWEEN`]: for each origin and each direction, every square reached is assigned
/// the squares passed on the way to it.
#[allow(
    clippy::large_stack_arrays,
    reason = "a const-eval local, materialised into a static; never on the runtime stack"
)]
const fn build_between() -> [[Bitboard; 64]; 64] {
    let mut table = [[Bitboard::EMPTY; 64]; 64];
    let mut from = 0;
    while from < 64 {
        let mut direction = 0;
        while direction < 8 {
            let mut passed = Bitboard::EMPTY;
            let mut current = Bitboard::from_square(Square::ALL[from]);
            loop {
                current = step(DIRECTIONS[direction], current);
                if current.is_empty() {
                    break;
                }
                table[from][index_of(current)] = passed;
                passed = union(passed, current);
            }
            direction += 1;
        }
        from += 1;
    }
    table
}

/// Builds [`LINE`]: for each origin and each direction, every square reached is assigned the
/// full line through the origin in that direction and its opposite.
#[allow(
    clippy::large_stack_arrays,
    reason = "a const-eval local, materialised into a static; never on the runtime stack"
)]
const fn build_line() -> [[Bitboard; 64]; 64] {
    let mut table = [[Bitboard::EMPTY; 64]; 64];
    let mut from = 0;
    while from < 64 {
        let origin = Square::ALL[from];
        let mut pair = 0;
        while pair < 8 {
            let full = union(
                union(
                    ray_to_edge(origin, DIRECTIONS[pair]),
                    ray_to_edge(origin, DIRECTIONS[pair + 1]),
                ),
                Bitboard::from_square(origin),
            );
            // Both halves of the line name the same line, so assign it to every square on it.
            let mut targets = union(
                ray_to_edge(origin, DIRECTIONS[pair]),
                ray_to_edge(origin, DIRECTIONS[pair + 1]),
            );
            while !targets.is_empty() {
                let single = Bitboard::from_bits(targets.bits() & targets.bits().wrapping_neg());
                table[from][index_of(single)] = full;
                targets = Bitboard::from_bits(targets.bits() ^ single.bits());
            }
            pair += 2;
        }
        from += 1;
    }
    table
}

/// Squares strictly between two aligned squares, by origin then destination.
static BETWEEN: [[Bitboard; 64]; 64] = build_between();
/// The edge-to-edge line through two aligned squares, by origin then destination.
static LINE: [[Bitboard; 64]; 64] = build_line();

/// The squares strictly between `a` and `b` if they share a rank, file or diagonal; otherwise
/// the empty set. Neither endpoint is included, and adjacent squares have nothing between them.
#[must_use]
pub(crate) fn between(a: Square, b: Square) -> Bitboard {
    BETWEEN[usize::from(a.index())][usize::from(b.index())]
}

/// The whole line, edge to edge, through `a` and `b` if they share a rank, file or diagonal;
/// otherwise the empty set. Both endpoints are included. A square with itself has no line.
#[must_use]
pub(crate) fn line(a: Square, b: Square) -> Bitboard {
    LINE[usize::from(a.index())][usize::from(b.index())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{File, Rank};

    /// The square at `(file, rank)` if both are on the board.
    fn at(file: i16, rank: i16) -> Option<Square> {
        let file = u8::try_from(file).ok().and_then(File::new)?;
        let rank = u8::try_from(rank).ok().and_then(Rank::new)?;
        Some(Square::from_coords(file, rank))
    }

    fn coords(square: Square) -> (i16, i16) {
        (
            i16::from(square.file().index()),
            i16::from(square.rank().index()),
        )
    }

    /// The unit step from `a` toward `b`, if they are aligned, by coordinate arithmetic alone.
    fn unit_step(a: Square, b: Square) -> Option<(i16, i16)> {
        let ((fa, ra), (fb, rb)) = (coords(a), coords(b));
        let (df, dr) = (fb - fa, rb - ra);
        let aligned = (df == 0) != (dr == 0) || (df != 0 && df.abs() == dr.abs());
        aligned.then_some((df.signum(), dr.signum()))
    }

    /// Walks from `start` by `delta`, collecting squares until `stop` returns true or the edge.
    fn walk(start: Square, delta: (i16, i16), stop: impl Fn(Square) -> bool) -> Bitboard {
        let (mut file, mut rank) = coords(start);
        let mut squares = Bitboard::EMPTY;
        loop {
            file += delta.0;
            rank += delta.1;
            let Some(square) = at(file, rank) else {
                return squares;
            };
            if stop(square) {
                return squares;
            }
            squares = squares.set(square);
        }
    }

    #[test]
    fn between_and_line_agree_with_coordinate_arithmetic_on_every_pair() {
        // D7: the tables are walked with `attacks::step` over bitboards; this derives the same
        // sets from file and rank arithmetic, which shares nothing with the shift helpers.
        for a in Square::ALL {
            for b in Square::ALL {
                let (expected_between, expected_line) = match unit_step(a, b) {
                    Some(delta) => {
                        let between = walk(a, delta, |s| s == b);
                        let forward = walk(a, delta, |_| false);
                        let backward = walk(a, (-delta.0, -delta.1), |_| false);
                        (between, forward | backward | Bitboard::from_square(a))
                    }
                    None => (Bitboard::EMPTY, Bitboard::EMPTY),
                };
                assert_eq!(between(a, b), expected_between, "between {a:?} and {b:?}");
                assert_eq!(line(a, b), expected_line, "line through {a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn the_tables_are_symmetric_and_nested() {
        for a in Square::ALL {
            for b in Square::ALL {
                assert_eq!(between(a, b), between(b, a), "{a:?} {b:?}");
                assert_eq!(line(a, b), line(b, a), "{a:?} {b:?}");
                if !line(a, b).is_empty() {
                    assert!(line(a, b).contains(a) && line(a, b).contains(b));
                    assert_eq!(between(a, b) - line(a, b), Bitboard::EMPTY);
                }
            }
            assert!(between(a, a).is_empty() && line(a, a).is_empty());
        }
    }

    #[test]
    fn hand_checked_pairs() {
        let set = |squares: &[Square]| squares.iter().fold(Bitboard::EMPTY, |b, &s| b.set(s));
        assert_eq!(
            between(Square::A1, Square::H8),
            set(&[
                Square::B2,
                Square::C3,
                Square::D4,
                Square::E5,
                Square::F6,
                Square::G7
            ])
        );
        assert_eq!(
            between(Square::E1, Square::E4),
            set(&[Square::E2, Square::E3])
        );
        assert_eq!(between(Square::E1, Square::F1), Bitboard::EMPTY);
        // A knight's step is not a line.
        assert_eq!(between(Square::G1, Square::F3), Bitboard::EMPTY);
        assert_eq!(line(Square::G1, Square::F3), Bitboard::EMPTY);
        // The line through b2 and c3 is the whole long diagonal.
        assert_eq!(line(Square::B2, Square::C3).count(), 8);
        assert!(line(Square::B2, Square::C3).contains(Square::A1));
        assert!(line(Square::B2, Square::C3).contains(Square::H8));
    }
}
