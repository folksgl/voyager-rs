//! D-33's KPK bitbase: for every king-and-pawn-against-king position, whether the pawn's side
//! wins. The search reads it to call a drawn KPK node a draw without searching it.
//!
//! # The table
//!
//! One bit per position, set when the pawn's side wins with best play. The position is
//! normalised first: the pawn's side becomes White (every square's rank flipped when it is
//! Black's), and the pawn moves to files a–d (every square's file mirrored when it isn't). The
//! index is then
//!
//! ```text
//! ((stm × 24 + pawn) × 64 + strong_king) × 64 + weak_king
//! ```
//!
//! where `stm` is 0 when the pawn's side is to move, and `pawn = (rank − 1) × 4 + file` for a
//! pawn on ranks 2–7. That is 2 × 24 × 64 × 64 = 196,608 bits, 24 KiB. Illegal positions hold
//! 0.
//!
//! # Where it comes from
//!
//! [`generate`] computes it by retrograde analysis, and `kpk.bin` is its output, committed and
//! embedded with `include_bytes!` (D-33, D-7's pattern). Rerun `examples/kpk_gen.rs` rather
//! than editing the file; a test regenerates the table and compares. Another checks every
//! entry against the engine's own move generator, so the generator's small move rules are
//! verified independently of themselves.
//!
//! # How the search uses it
//!
//! Draws only (D-33, amended 2026-11-29). A drawn KPK node below the root returns
//! `draw_score`. A won one is searched as before: a win scored in the tablebase band would
//! outrank the net's evaluation of the position after promotion, and the engine would refuse
//! to promote.

use crate::board::{Bitboard, Color, PieceKind, Position, Square};
use crate::movegen::{king_attacks, pawn_attacks};

/// How many pawn squares the table covers: files a–d, ranks 2–7.
const PAWN_SQUARES: usize = 24;

/// Positions in the table.
pub const POSITIONS: usize = 2 * PAWN_SQUARES * 64 * 64;

/// The table's size in bytes.
pub const BYTES: usize = POSITIONS / 8;

/// The committed table, [`generate`]'s output.
static BITBASE: &[u8; BYTES] = include_bytes!("kpk.bin");

/// Whether the pawn's side wins `position`, if it is king and pawn against king: `Some(true)`
/// for a win, `Some(false)` for a draw, and `None` for any other material.
///
/// The position must be legal. It reads D-10's counts and one table bit.
///
/// ```
/// use voyager::notation::fen;
/// use voyager::search::kpk;
///
/// // The defending king reaches the corner in front of a rook pawn: a draw.
/// let drawn = fen::parse("k7/8/K7/P7/8/8/8/8 b - - 0 1").unwrap();
/// assert_eq!(kpk::probe(&drawn), Some(false));
/// // The king on the sixth, in front of its pawn, wins with either side to move.
/// let won = fen::parse("4k3/8/4K3/4P3/8/8/8/8 b - - 0 1").unwrap();
/// assert_eq!(kpk::probe(&won), Some(true));
/// assert_eq!(kpk::probe(&voyager::board::Position::startpos()), None);
/// ```
#[must_use]
pub fn probe(position: &Position) -> Option<bool> {
    let occupied = position.by_color(Color::White) | position.by_color(Color::Black);
    if occupied.count() != 3 {
        return None;
    }
    let strong = if position.count(Color::White, PieceKind::Pawn) == 1 {
        Color::White
    } else if position.count(Color::Black, PieceKind::Pawn) == 1 {
        Color::Black
    } else {
        return None;
    };
    let mut pawn = position.pieces(strong, PieceKind::Pawn);
    let pawn = pawn.pop_lsb()?;
    let normal = |square: Square| {
        let square = if strong == Color::Black {
            square.flip_rank()
        } else {
            square
        };
        // Flipping ranks keeps files, so the pawn's file decides the mirror either way.
        let index = if pawn.file().index() >= 4 {
            square.index() ^ 7
        } else {
            square.index()
        };
        usize::from(index)
    };
    let pawn = table_pawn(normal(pawn))?;
    let index = table_index(
        position.side_to_move() != strong,
        pawn,
        normal(position.king_square(strong)),
        normal(position.king_square(strong.opposite())),
    );
    Some(bit(BITBASE, index))
}

/// Bit `index` of `table`.
fn bit(table: &[u8], index: usize) -> bool {
    (table[index / 8] >> (index % 8)) & 1 == 1
}

/// The table's pawn index for a normalised pawn square, or `None` off ranks 2–7 or files a–d.
fn table_pawn(square: usize) -> Option<usize> {
    let (file, rank) = (square % 8, square / 8);
    (file < 4 && (1..=6).contains(&rank)).then(|| (rank - 1) * 4 + file)
}

/// The normalised pawn square for a table pawn index.
const fn pawn_square(pawn: usize) -> usize {
    (pawn / 4 + 1) * 8 + pawn % 4
}

/// The table index of a normalised position.
const fn table_index(
    weak_to_move: bool,
    pawn: usize,
    strong_king: usize,
    weak_king: usize,
) -> usize {
    (((weak_to_move as usize) * PAWN_SQUARES + pawn) * 64 + strong_king) * 64 + weak_king
}

/// A position's state while the table is being built.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Not yet decided.
    Unknown,
    /// The pawn's side wins.
    Win,
    /// A draw.
    Draw,
    /// Not a legal position.
    Illegal,
}

/// The squares a king on `square` attacks.
fn king(square: usize) -> Bitboard {
    king_attacks(Square::ALL[square])
}

/// Whether `square` is in `set`.
fn has(set: Bitboard, square: usize) -> bool {
    set.contains(Square::ALL[square])
}

/// Builds the table by retrograde analysis: every position is classified from its children
/// until nothing changes, and whatever is still undecided is a draw.
///
/// The rules, with White the pawn's side:
/// - **Illegal:** two pieces on a square, adjacent kings, or Black in check with White to
///   move.
/// - **White to move:** a pawn on the seventh whose promotion square is empty and either out
///   of the black king's reach or defended by White's king wins outright: the new queen can't
///   be taken, and where a queen would stalemate, a rook mates. Otherwise White wins when a
///   king move, a single push or a double push from the second reaches a won position.
/// - **Black to move:** no legal move is mate (a win) in check and stalemate (a draw)
///   otherwise. Taking an undefended pawn draws. Otherwise White wins when every move
///   reaches a won position, and it's a draw when one reaches a drawn one.
#[must_use]
pub fn generate() -> Vec<u8> {
    let mut states = vec![State::Unknown; POSITIONS];
    for (index, state) in states.iter_mut().enumerate() {
        let (weak_to_move, pawn, strong_king, weak_king) = decode(index);
        if !is_legal(weak_to_move, pawn, strong_king, weak_king) {
            *state = State::Illegal;
        }
    }
    loop {
        let mut changed = false;
        for index in 0..POSITIONS {
            if states[index] != State::Unknown {
                continue;
            }
            let state = classify(index, &states);
            if state != State::Unknown {
                states[index] = state;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut table = vec![0; BYTES];
    for (index, state) in states.iter().enumerate() {
        if *state == State::Win {
            table[index / 8] |= 1 << (index % 8);
        }
    }
    table
}

/// A table index's parts: whether Black (the weak side) is to move, the pawn index, and the
/// two kings' squares.
const fn decode(index: usize) -> (bool, usize, usize, usize) {
    let weak_king = index % 64;
    let strong_king = index / 64 % 64;
    let pawn = index / (64 * 64) % PAWN_SQUARES;
    let weak_to_move = index / (64 * 64 * PAWN_SQUARES) == 1;
    (weak_to_move, pawn, strong_king, weak_king)
}

/// Whether a normalised position is legal.
fn is_legal(weak_to_move: bool, pawn: usize, strong_king: usize, weak_king: usize) -> bool {
    let pawn = pawn_square(pawn);
    if strong_king == weak_king || pawn == strong_king || pawn == weak_king {
        return false;
    }
    if has(king(strong_king), weak_king) {
        return false;
    }
    weak_to_move || !has(pawn_attacks(Color::White, Square::ALL[pawn]), weak_king)
}

/// A legal, undecided position's state from its children's, or `Unknown` while one it
/// depends on is.
fn classify(index: usize, states: &[State]) -> State {
    let (weak_to_move, pawn_index, strong_king, weak_king) = decode(index);
    let pawn = pawn_square(pawn_index);
    if weak_to_move {
        classify_weak(pawn, pawn_index, strong_king, weak_king, states)
    } else {
        classify_strong(pawn, pawn_index, strong_king, weak_king, states)
    }
}

/// White, the pawn's side, to move.
fn classify_strong(
    pawn: usize,
    pawn_index: usize,
    strong_king: usize,
    weak_king: usize,
    states: &[State],
) -> State {
    let push = pawn + 8;
    let push_free = push != strong_king && push != weak_king;
    if pawn / 8 == 6 && push_free && (!has(king(weak_king), push) || has(king(strong_king), push)) {
        return State::Win;
    }
    let mut unknown = false;
    let mut child = |state: State| match state {
        State::Win => true,
        State::Unknown => {
            unknown = true;
            false
        }
        State::Draw | State::Illegal => false,
    };
    for to in king(strong_king) {
        let to = usize::from(to.index());
        if to == pawn || has(king(weak_king), to) {
            continue;
        }
        if child(states[table_index(true, pawn_index, to, weak_king)]) {
            return State::Win;
        }
    }
    if pawn / 8 < 6 && push_free {
        if let Some(pushed) = table_pawn(push)
            && child(states[table_index(true, pushed, strong_king, weak_king)])
        {
            return State::Win;
        }
        let double = push + 8;
        if pawn / 8 == 1
            && double != strong_king
            && double != weak_king
            && let Some(pushed) = table_pawn(double)
            && child(states[table_index(true, pushed, strong_king, weak_king)])
        {
            return State::Win;
        }
    }
    if unknown { State::Unknown } else { State::Draw }
}

/// Black, the lone king, to move.
fn classify_weak(
    pawn: usize,
    pawn_index: usize,
    strong_king: usize,
    weak_king: usize,
    states: &[State],
) -> State {
    let guarded = king(strong_king) | pawn_attacks(Color::White, Square::ALL[pawn]);
    let in_check = has(pawn_attacks(Color::White, Square::ALL[pawn]), weak_king);
    let mut moves = 0;
    let mut unknown = false;
    for to in king(weak_king) {
        let to = usize::from(to.index());
        if has(guarded, to) {
            continue;
        }
        moves += 1;
        if to == pawn {
            // The pawn is undefended (the guard above), and two bare kings draw.
            return State::Draw;
        }
        match states[table_index(false, pawn_index, strong_king, to)] {
            State::Draw => return State::Draw,
            State::Unknown => unknown = true,
            State::Win | State::Illegal => {}
        }
    }
    if moves == 0 {
        return if in_check { State::Win } else { State::Draw };
    }
    if unknown { State::Unknown } else { State::Win }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::board::Piece;
    use crate::movegen::{self, CheckInfo, MoveList};
    use crate::notation::fen;

    /// The legal position a table index describes, White to move or Black.
    pub(crate) fn position(index: usize) -> Option<Position> {
        let (weak_to_move, pawn, strong_king, weak_king) = decode(index);
        if !is_legal(weak_to_move, pawn, strong_king, weak_king) {
            return None;
        }
        let mut position = Position::empty();
        position.put(
            Square::ALL[strong_king],
            Piece::new(Color::White, PieceKind::King),
        );
        position.put(
            Square::ALL[weak_king],
            Piece::new(Color::Black, PieceKind::King),
        );
        position.put(
            Square::ALL[pawn_square(pawn)],
            Piece::new(Color::White, PieceKind::Pawn),
        );
        if weak_to_move {
            position.set_side_to_move(Color::Black);
        }
        Some(position)
    }

    /// `position` as FEN, for assertion messages.
    fn text(position: &Position) -> String {
        let mut buf = [0; fen::MAX_FEN_LEN];
        fen::write_into(position, &mut buf).to_owned()
    }

    #[test]
    fn the_committed_table_is_the_generators() {
        assert!(
            generate() == BITBASE.as_slice(),
            "rerun examples/kpk_gen.rs"
        );
    }

    /// Every entry, checked against the engine's move generator rather than the generator's
    /// own move rules: a win for White to move has a legal move to a win, a win for Black to
    /// move has every legal move go to one, and a draw has neither.
    #[test]
    #[ignore = "T1, per push in CI: 196,608 positions through make/unmake, about 20 s in debug; `cargo test --profile perft -p voyager --lib -- --ignored`"]
    fn every_entry_agrees_with_the_move_generator() {
        let mut checked = 0;
        for index in 0..POSITIONS {
            let Some(mut position) = position(index) else {
                assert!(!bit(BITBASE, index), "illegal index {index} is set");
                continue;
            };
            let check_info = CheckInfo::new(&position);
            let mut list = MoveList::new();
            movegen::generate(&position, &mut list);
            let white = position.side_to_move() == Color::White;
            let (mut any_win, mut all_win, mut moves) = (false, true, 0);
            for &m in list.as_slice() {
                if !movegen::is_legal(&position, &check_info, m) {
                    continue;
                }
                moves += 1;
                let win = if m.promotion() == Some(PieceKind::Queen) {
                    // The promotion rule, stated once: the new queen can't be taken.
                    let attacked =
                        king(position.king_square(Color::Black).index().into()).contains(m.to());
                    let defended =
                        king(position.king_square(Color::White).index().into()).contains(m.to());
                    !attacked || defended
                } else if m.promotion().is_some() {
                    // Underpromotions never do better than the queen's rule above.
                    continue;
                } else {
                    let undo = movegen::make_move(&mut position, m);
                    let child = probe(&position);
                    movegen::unmake_move(&mut position, m, undo);
                    // A capture leaves bare kings: a draw.
                    child.unwrap_or(false)
                };
                any_win |= win;
                all_win &= win;
            }
            let expected = if white {
                any_win
            } else if moves == 0 {
                check_info.in_check()
            } else {
                all_win
            };
            assert_eq!(bit(BITBASE, index), expected, "{}", text(&position));
            checked += 1;
        }
        assert!(checked > 150_000, "{checked}");
    }

    #[test]
    fn probing_is_colour_and_file_symmetric() {
        for index in (0..POSITIONS).step_by(7) {
            let Some(position) = position(index) else {
                continue;
            };
            let expected = probe(&position);
            assert_eq!(probe(&position.mirror()), expected, "{}", text(&position));
            let mut flipped = Position::empty();
            for square in Square::ALL {
                if let Some(piece) = position.piece_at(square) {
                    flipped.put(Square::ALL[usize::from(square.index() ^ 7)], piece);
                }
            }
            flipped.set_side_to_move(position.side_to_move());
            assert_eq!(probe(&flipped), expected, "{}", text(&position));
        }
    }

    #[test]
    fn known_positions() {
        // (fen, pawn's side wins), each confirmed by Stockfish 19 at depth 22.
        let cases = [
            // A rook pawn with the defender in front of it: a draw whoever moves.
            ("k7/8/K7/P7/8/8/8/8 w - - 0 1", Some(false)),
            ("7k/8/7K/7P/8/8/8/8 b - - 0 1", Some(false)),
            // The king on the sixth in front of its pawn wins, whoever moves.
            ("4k3/8/4K3/4P3/8/8/8/8 w - - 0 1", Some(true)),
            ("4k3/8/4K3/4P3/8/8/8/8 b - - 0 1", Some(true)),
            // Two squares ahead of its pawn, the king wins too.
            ("4k3/8/4K3/8/4P3/8/8/8 w - - 0 1", Some(true)),
            // The opposition: one square ahead, with the kings facing, whoever must move
            // gives way. White to move draws; Black to move loses.
            ("8/4k3/8/4K3/4P3/8/8/8 w - - 0 1", Some(false)),
            ("8/4k3/8/4K3/4P3/8/8/8 b - - 0 1", Some(true)),
            // The defender takes the pawn.
            ("8/8/8/8/3kP3/8/8/7K b - - 0 1", Some(false)),
            // Stalemate: the defender has no move and isn't in check.
            ("k7/P7/1K6/8/8/8/8/8 b - - 0 1", Some(false)),
            // Black's pawn, mirrored: the same rook-pawn draw.
            ("8/8/8/8/p7/k7/8/K7 w - - 0 1", Some(false)),
            // Not KPK.
            ("4k3/8/8/8/8/8/4P3/3NK3 w - - 0 1", None),
        ];
        for (text, expected) in cases {
            assert_eq!(probe(&fen::parse(text).unwrap()), expected, "{text}");
        }
    }
}
