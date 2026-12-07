//! D-46's strength book: the moves Lichess Rapid players of a rating group chose in common
//! opening positions, in the proportions they chose them.
//!
//! A level whose [`Settings::book`](super::Settings::book) names a rating plays from the book
//! while the position is in it for that rating's group, without searching: it draws a move with
//! weights from the group's games, by the game's seed and the position's key ([`super::draw`]).
//! Out of the book, the strength search takes over. Full strength never reads it (D-32).
//!
//! `book.bin` is `tools/strength/book.py`'s output from CC0 Lichess games, never hand-edited
//! (`tools/strength/README.md` has its provenance). Its groups pool 100-point buckets
//! (800–1099, …, 2300–2699), and a position is in a group's book when that group's players
//! reached it often enough for their choices there to be well measured. It is keyed by D-11's
//! position key and records the start position's: a book built under another key scheme is
//! never used, and a test fails until it is rebuilt.

use super::draw;
use crate::board::{PieceKind, Position};
use crate::movegen::{self, CheckInfo, Move, MoveList};

/// The packed book.
static BOOK: &[u8] = include_bytes!("book.bin");

/// The format's magic, `book.py`'s `MAGIC`.
const MAGIC: &[u8] = b"VOYBOOK2";
/// The header's bytes: magic, fingerprint, then five `u32`s.
const HEADER: usize = 36;

/// Where the book's sections start, read from its header.
struct Layout {
    /// The start position's key when the book was built.
    fingerprint: u64,
    positions: usize,
    groups: usize,
    bounds: usize,
    keys: usize,
    offsets: usize,
    blob: usize,
}

fn bytes<const N: usize>(at: usize) -> Option<[u8; N]> {
    BOOK.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn u32_at(at: usize) -> Option<u32> {
    bytes(at).map(u32::from_le_bytes)
}

fn usize_at(at: usize) -> Option<usize> {
    usize::try_from(u32_at(at)?).ok()
}

fn u64_at(at: usize) -> Option<u64> {
    bytes(at).map(u64::from_le_bytes)
}

fn layout() -> Option<Layout> {
    if BOOK.get(..MAGIC.len())? != MAGIC {
        return None;
    }
    let positions = usize_at(20)?;
    let groups = usize_at(32)?.min(32);
    let bounds = HEADER;
    let keys = bounds + 4 * (groups + 1);
    let offsets = keys + 8 * positions;
    Some(Layout {
        fingerprint: u64_at(8)?,
        positions,
        groups,
        bounds,
        keys,
        offsets,
        blob: offsets + 4 * (positions + 1),
    })
}

impl Layout {
    /// The group a rating falls in, if the book covers it.
    fn group(&self, rating: u32) -> Option<u32> {
        (0..self.groups)
            .find(|&g| {
                let (Some(low), Some(high)) = (
                    u32_at(self.bounds + 4 * g),
                    u32_at(self.bounds + 4 * (g + 1)),
                ) else {
                    return false;
                };
                (low..high).contains(&rating)
            })
            .and_then(|g| u32::try_from(g).ok())
    }

    /// The index of the position with `key`.
    fn find(&self, key: u64) -> Option<usize> {
        let (mut low, mut high) = (0, self.positions);
        while low < high {
            let middle = low + (high - low) / 2;
            match u64_at(self.keys + 8 * middle)?.cmp(&key) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Some(middle),
            }
        }
        None
    }

    /// The move codes at position `index` and the weights `group` gives them, if it plays there.
    fn entry(&self, index: usize, group: u32) -> Option<(&'static [u8], &'static [u8])> {
        let start = self.blob + usize_at(self.offsets + 4 * index)?;
        let count = usize::from(*BOOK.get(start)?);
        let mask = u32_at(start + 1)?;
        if mask.checked_shr(group)? & 1 == 0 {
            return None;
        }
        let below = 1u32.checked_shl(group).map_or(u32::MAX, |bit| bit - 1);
        let row = usize::try_from((mask & below).count_ones()).ok()?;
        let moves_at = start + 5;
        let weights_at = moves_at + 2 * count + row * count;
        Some((
            BOOK.get(moves_at..moves_at + 2 * count)?,
            BOOK.get(weights_at..weights_at + count)?,
        ))
    }
}

/// The move the book plays at `position` for a level of `rating`, drawn by `seed` and the
/// position's key; `None` when the rating's group has no entry there, or the book was built
/// under another key scheme.
pub(crate) fn play(position: &Position, rating: u32, seed: u64) -> Option<Move> {
    let layout = layout().filter(|l| l.fingerprint == Position::startpos().key().bits())?;
    let group = layout.group(rating)?;
    let key = position.key();
    let (moves, weights) = layout.entry(layout.find(key.bits())?, group)?;
    let total: u32 = weights.iter().copied().map(u32::from).sum();
    if total == 0 {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a draw in [0, 1) times a total of at most 255 × 218"
    )]
    let target = (draw(seed, key) * f64::from(total)) as u32;
    let mut sum = 0;
    for (code, &weight) in moves.as_chunks::<2>().0.iter().zip(weights) {
        sum += u32::from(weight);
        if sum > target {
            return decode(position, u16::from_le_bytes(*code));
        }
    }
    None
}

/// Where a book code keeps the destination square, above the origin's six bits.
const TO_SHIFT: u32 = 6;
/// Where a book code keeps the promotion: 0 for none, then 1 to 4 for knight to queen.
const PROMOTION_SHIFT: u32 = 12;

/// The legal move a book code names: the origin, then [`TO_SHIFT`] the destination, then
/// [`PROMOTION_SHIFT`] the promotion (`tools/strength/book.py`'s `uci_code`).
fn decode(position: &Position, code: u16) -> Option<Move> {
    let promotion = match code >> PROMOTION_SHIFT {
        0 => None,
        1 => Some(PieceKind::Knight),
        2 => Some(PieceKind::Bishop),
        3 => Some(PieceKind::Rook),
        4 => Some(PieceKind::Queen),
        _ => return None,
    };
    let (from, to) = (code & 63, (code >> TO_SHIFT) & 63);
    let mut list = MoveList::new();
    movegen::generate(position, &mut list);
    let check_info = CheckInfo::new(position);
    list.as_slice().iter().copied().find(|&m| {
        u16::from(m.from().index()) == from
            && u16::from(m.to().index()) == to
            && m.promotion() == promotion
            && movegen::is_legal(position, &check_info, m)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::fen;

    #[test]
    fn the_book_was_built_with_this_key_scheme() {
        let layout = layout().expect("book.bin has the expected format");
        assert_eq!(
            layout.fingerprint,
            Position::startpos().key().bits(),
            "D-11's keys changed: rebuild book.bin (tools/strength/README.md)"
        );
        assert!(layout.positions > 1000);
        assert_eq!(layout.group(800), Some(0));
        assert_eq!(
            layout.group(2699),
            Some(u32::try_from(layout.groups - 1).unwrap())
        );
    }

    #[test]
    fn every_group_opens_from_the_book_with_legal_moves() {
        let start = Position::startpos();
        for rating in [800, 1099, 1100, 1500, 1900, 2200, 2600, 2699] {
            let moves: std::collections::HashSet<Move> = (0..200)
                .map(|seed| play(&start, rating, seed).expect("the start position is in the book"))
                .collect();
            assert!(moves.len() >= 2, "{rating}: {moves:?}");
            assert!(moves.iter().all(|m| {
                [
                    "e2e4", "d2d4", "g1f3", "c2c4", "e2e3", "g2g3", "b2b3", "f2f4", "b1c3", "b2b4",
                    "a2a3", "h2h3", "d2d3", "c2c3", "g2g4", "a2a4", "h2h4", "e2e3", "f2f3", "g1h3",
                    "b1a3",
                ]
                .contains(&m.to_string().as_str())
            }));
        }
    }

    #[test]
    fn the_same_seed_and_position_give_the_same_move() {
        let position =
            fen::parse("rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2").unwrap();
        for seed in 0..50 {
            assert_eq!(play(&position, 1500, seed), play(&position, 1500, seed));
            assert!(play(&position, 1500, seed).is_some());
        }
    }

    #[test]
    fn outside_its_ratings_or_its_positions_the_book_plays_nothing() {
        let start = Position::startpos();
        assert_eq!(play(&start, 799, 1), None);
        assert_eq!(play(&start, 2700, 1), None);
        let middlegame =
            fen::parse("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1")
                .unwrap();
        assert_eq!(play(&middlegame, 1500, 1), None);
    }

    #[test]
    fn the_draws_follow_the_weights() {
        let start = Position::startpos();
        let layout = layout().unwrap();
        let group = layout.group(1500).unwrap();
        let (moves, weights) = layout
            .entry(layout.find(start.key().bits()).unwrap(), group)
            .unwrap();
        let total: u32 = weights.iter().copied().map(u32::from).sum();
        let draws: u32 = 4000;
        for (code, &weight) in moves.as_chunks::<2>().0.iter().zip(weights) {
            let expected = f64::from(weight) / f64::from(total);
            let mv = decode(&start, u16::from_le_bytes(*code)).unwrap();
            let hits = (0..draws)
                .filter(|&s| play(&start, 1500, u64::from(s)) == Some(mv))
                .count();
            let share = f64::from(u32::try_from(hits).unwrap()) / f64::from(draws);
            assert!(
                (share - expected).abs() < 0.03,
                "{mv}: {share} vs {expected}"
            );
        }
    }
}
