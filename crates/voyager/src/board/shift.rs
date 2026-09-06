//! Named direction shifts over D-8's LERF mapping.
//!
//! This is the **only** module in the crate allowed a bare direction shift, and CI
//! greps for violations. D-8's reasoning is that "a raw `<<8` is unreviewable,
//! `north(bb)` is not": the offset alone does not say which way the board runs, and
//! it silently omits the file mask that stops a shift wrapping onto the next rank.
//!
//! Under LERF (a1 = 0, h8 = 63) one rank is 8 bits and one file is 1 bit, so:
//!
//! ```text
//!   north_west  +7   north  +8   north_east  +9
//!         west  -1                     east  +1
//!   south_west  -9   south  -8   south_east  -7
//! ```
//!
//! Every helper with an east or west component masks the file it would wrap off
//! **before** shifting. That masking is the entire reason this module exists — an
//! unmasked `bb << 9` moves h2 to a4, which is not a diagonal step, and the bug is
//! invisible until perft disagrees at depth 4.
//!
//! The ±1 east and west shifts are here too, even though INVARIANT 7's grep cannot
//! match them without unacceptable false positives. That gap is real and stays
//! review-enforced; keeping the helpers in one place is what makes the review
//! tractable.

// S1.1 builds these; S1.4's attack tables and S1.7's en-passant pawn-shift test are the
// first non-test callers, so until then every helper is dead code to the compiler.
// `allow` and not `expect`, which was tried first and does not work here: under
// `--all-targets` the lib-test build calls all ten helpers from the tests below, so the
// lint does not fire in that build and the expectation is reported unfulfilled. Delete
// this attribute when S1.4 gives the helpers a non-test caller.
#![allow(dead_code, reason = "consumed from S1.4 onward; see the note above")]

use crate::board::Bitboard;

/// Every square except the a-file — what a westward shift must be masked to.
const NOT_FILE_A: u64 = !0x0101_0101_0101_0101;
/// Every square except the h-file — what an eastward shift must be masked to.
const NOT_FILE_H: u64 = !0x8080_8080_8080_8080;

/// Every square in `bb` moved one rank toward rank 8.
///
/// Squares on rank 8 fall off the board.
pub(crate) const fn north(bb: Bitboard) -> Bitboard {
    Bitboard::from_bits(bb.bits() << 8)
}

/// Every square in `bb` moved one rank toward rank 1.
///
/// Squares on rank 1 fall off the board.
pub(crate) const fn south(bb: Bitboard) -> Bitboard {
    Bitboard::from_bits(bb.bits() >> 8)
}

/// Every square in `bb` moved one file toward the h-file.
///
/// Squares on the h-file fall off the board rather than wrapping to the a-file of
/// the next rank.
pub(crate) const fn east(bb: Bitboard) -> Bitboard {
    Bitboard::from_bits((bb.bits() & NOT_FILE_H) << 1)
}

/// Every square in `bb` moved one file toward the a-file.
///
/// Squares on the a-file fall off the board rather than wrapping to the h-file of
/// the previous rank.
pub(crate) const fn west(bb: Bitboard) -> Bitboard {
    Bitboard::from_bits((bb.bits() & NOT_FILE_A) >> 1)
}

/// Every square in `bb` moved one step toward h8.
pub(crate) const fn north_east(bb: Bitboard) -> Bitboard {
    Bitboard::from_bits((bb.bits() & NOT_FILE_H) << 9)
}

/// Every square in `bb` moved one step toward a8.
pub(crate) const fn north_west(bb: Bitboard) -> Bitboard {
    Bitboard::from_bits((bb.bits() & NOT_FILE_A) << 7)
}

/// Every square in `bb` moved one step toward h1.
pub(crate) const fn south_east(bb: Bitboard) -> Bitboard {
    Bitboard::from_bits((bb.bits() & NOT_FILE_H) >> 7)
}

/// Every square in `bb` moved one step toward a1.
pub(crate) const fn south_west(bb: Bitboard) -> Bitboard {
    Bitboard::from_bits((bb.bits() & NOT_FILE_A) >> 9)
}

/// Every square in `bb` moved two ranks toward rank 8, for White's double pawn push.
///
/// Written as two [`north`] steps rather than a `<< 16`, which keeps the offset out
/// of the source entirely.
pub(crate) const fn north_north(bb: Bitboard) -> Bitboard {
    north(north(bb))
}

/// Every square in `bb` moved two ranks toward rank 1, for Black's double pawn push.
pub(crate) const fn south_south(bb: Bitboard) -> Bitboard {
    south(south(bb))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{File, Rank, Square};

    /// A bitboard holding exactly `square`.
    fn one(square: Square) -> Bitboard {
        Bitboard::from_square(square)
    }

    /// The square at `(file, rank)` if both are on the board.
    fn at(file: i8, rank: i8) -> Option<Square> {
        let file = u8::try_from(file).ok().and_then(File::new)?;
        let rank = u8::try_from(rank).ok().and_then(Rank::new)?;
        Some(Square::from_coords(file, rank))
    }

    /// One direction helper, as a plain function pointer.
    type Shift = fn(Bitboard) -> Bitboard;

    /// Every helper, paired with the (file, rank) offset it is defined to apply.
    ///
    /// This table is the specification: each test below checks a helper against the
    /// offset rather than against another helper, so a shared sign error cannot make
    /// two of them agree with each other and both be wrong.
    const HELPERS: [(&str, Shift, i8, i8); 10] = [
        ("north", north, 0, 1),
        ("south", south, 0, -1),
        ("east", east, 1, 0),
        ("west", west, -1, 0),
        ("north_east", north_east, 1, 1),
        ("north_west", north_west, -1, 1),
        ("south_east", south_east, 1, -1),
        ("south_west", south_west, -1, -1),
        ("north_north", north_north, 0, 2),
        ("south_south", south_south, 0, -2),
    ];

    #[test]
    fn every_helper_matches_its_coordinate_offset_on_every_square() {
        for (name, shift, df, dr) in HELPERS {
            for square in Square::ALL {
                let file = i8::try_from(square.file().index()).unwrap();
                let rank = i8::try_from(square.rank().index()).unwrap();
                let expected = at(file + df, rank + dr).map_or(Bitboard::EMPTY, one);

                assert_eq!(
                    shift(one(square)),
                    expected,
                    "{name} from {}{} (index {})",
                    (b'a' + square.file().index()) as char,
                    square.rank().index() + 1,
                    square.index(),
                );
            }
        }
    }

    #[test]
    fn shifting_off_the_edge_yields_nothing() {
        // The failure this guards is a wrap, not a loss: an unmasked `<< 9` moves h2
        // to a4, which still leaves a bit set, so a popcount-based test would pass.
        // Checking the specific edge is what catches it.
        let cases: [(&str, Shift, Bitboard); 6] = [
            (
                "north off rank 8",
                north,
                Bitboard::from_bits(0xff00_0000_0000_0000),
            ),
            (
                "south off rank 1",
                south,
                Bitboard::from_bits(0x0000_0000_0000_00ff),
            ),
            (
                "east off the h-file",
                east,
                Bitboard::from_bits(0x8080_8080_8080_8080),
            ),
            (
                "west off the a-file",
                west,
                Bitboard::from_bits(0x0101_0101_0101_0101),
            ),
            (
                "north_east off the h-file",
                north_east,
                Bitboard::from_bits(0x8080_8080_8080_8080),
            ),
            (
                "south_west off the a-file",
                south_west,
                Bitboard::from_bits(0x0101_0101_0101_0101),
            ),
        ];

        for (name, shift, edge) in cases {
            assert_eq!(shift(edge), Bitboard::EMPTY, "{name}");
        }
    }

    #[test]
    fn diagonals_compose_from_the_orthogonals() {
        // An independent derivation of the same result: if `north_east`'s mask were
        // wrong, this disagrees with it. Deliberately not how north_east is written.
        for square in Square::ALL {
            let bb = one(square);
            assert_eq!(north_east(bb), north(east(bb)), "north_east at {square:?}");
            assert_eq!(north_west(bb), north(west(bb)), "north_west at {square:?}");
            assert_eq!(south_east(bb), south(east(bb)), "south_east at {square:?}");
            assert_eq!(south_west(bb), south(west(bb)), "south_west at {square:?}");
        }
    }

    #[test]
    fn opposite_directions_undo_each_other_away_from_the_edges() {
        // Interior squares only: a shift off the board is not invertible, and
        // asserting otherwise would be asserting the bug.
        for square in Square::ALL {
            let (file, rank) = (square.file().index(), square.rank().index());
            let bb = one(square);

            if (1..7).contains(&rank) {
                assert_eq!(south(north(bb)), bb, "north/south at {square:?}");
            }
            if (1..7).contains(&file) {
                assert_eq!(west(east(bb)), bb, "east/west at {square:?}");
            }
            if (1..7).contains(&rank) && (1..7).contains(&file) {
                assert_eq!(south_west(north_east(bb)), bb, "NE/SW at {square:?}");
                assert_eq!(south_east(north_west(bb)), bb, "NW/SE at {square:?}");
            }
        }
    }

    #[test]
    fn shifts_distribute_over_a_whole_set() {
        // The helpers are used on multi-square boards far more often than on single
        // squares, and a mask applied after the shift instead of before would pass
        // every single-square test above while corrupting a full one.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        for _ in 0..1_000 {
            state ^= state << 12;
            state ^= state >> 25;
            state ^= state << 27;
            let board = Bitboard::from_bits(state);

            for (name, shift, ..) in HELPERS {
                let union = board
                    .into_iter()
                    .map(|square| shift(one(square)))
                    .fold(Bitboard::EMPTY, |acc, bb| acc | bb);
                assert_eq!(shift(board), union, "{name} over {:#018x}", board.bits());
            }
        }
    }
}
