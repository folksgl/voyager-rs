//! Turning moves into feature changes, and the two-perspective accumulator (D-25).
//!
//! The arithmetic is the inference crate's; this module decides only **which** pieces a move
//! adds and removes, and **when** a perspective must be refreshed instead of updated. The
//! per-ply stack of [`Accumulators`] and the [`RefreshCache`] that makes refreshes cheap live in
//! the search's `ThreadData` (D-24, INVARIANT 25); `Position` and `Undo` carry no evaluation
//! state.

use voyager_nnue as nnue;

use crate::board::{Bitboard, Color, Piece, PieceKind, Position, Square};
use crate::movegen::{Move, MoveFlag, castling_rook_squares, en_passant_victim};

/// Voyager's colour as the inference crate encodes it. The encodings agree (White = 0).
const fn nnue_color(color: Color) -> nnue::Color {
    match color {
        Color::White => nnue::Color::White,
        Color::Black => nnue::Color::Black,
    }
}

/// Voyager's piece as the inference crate encodes it. Kinds agree index for index.
const fn nnue_piece(piece: Piece) -> nnue::Piece {
    nnue::Piece::new(
        nnue_color(piece.color),
        nnue::PieceKind::ALL[piece.kind.index()],
    )
}

/// The most pieces a move adds or removes: castling moves two of each.
const MAX_CHANGES: usize = 2;

/// The pieces one move adds and removes, from both perspectives' point of view, plus the king
/// move that may force a refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Delta {
    added: [(nnue::Piece, u8); MAX_CHANGES],
    added_len: usize,
    removed: [(nnue::Piece, u8); MAX_CHANGES],
    removed_len: usize,
    /// The moving king's colour, origin and destination, if a king moved.
    king: Option<(Color, u8, u8)>,
}

impl Delta {
    const EMPTY: Self = Self {
        added: [(
            nnue::Piece::new(nnue::Color::White, nnue::PieceKind::Pawn),
            0,
        ); MAX_CHANGES],
        added_len: 0,
        removed: [(
            nnue::Piece::new(nnue::Color::White, nnue::PieceKind::Pawn),
            0,
        ); MAX_CHANGES],
        removed_len: 0,
        king: None,
    };

    fn add(&mut self, piece: Piece, square: Square) {
        debug_assert!(self.added_len < MAX_CHANGES);
        self.added[self.added_len] = (nnue_piece(piece), square.index());
        self.added_len += 1;
    }

    fn remove(&mut self, piece: Piece, square: Square) {
        debug_assert!(self.removed_len < MAX_CHANGES);
        self.removed[self.removed_len] = (nnue_piece(piece), square.index());
        self.removed_len += 1;
    }

    /// The pieces the move places.
    pub(crate) fn added(&self) -> &[(nnue::Piece, u8)] {
        &self.added[..self.added_len]
    }

    /// The pieces the move takes off their squares.
    pub(crate) fn removed(&self) -> &[(nnue::Piece, u8)] {
        &self.removed[..self.removed_len]
    }
}

/// The feature changes `m` makes, computed from the position **before** `m` is played.
///
/// `m` must be pseudo-legal for `before`, as for `make_move`. The rook squares for castling and
/// the victim square for en passant come from the same functions make/unmake uses.
pub(crate) fn delta(before: &Position, m: Move) -> Delta {
    let mut delta = Delta::EMPTY;
    let (from, to, flag) = (m.from(), m.to(), m.flag());
    let Some(mover) = before.piece_at(from) else {
        debug_assert!(false, "no piece on {from:?} for {m}");
        return delta;
    };
    delta.remove(mover, from);
    match flag {
        MoveFlag::KingCastle | MoveFlag::QueenCastle => {
            delta.add(mover, to);
            let (rook_from, rook_to) = castling_rook_squares(flag, from.rank());
            let rook = Piece::new(mover.color, PieceKind::Rook);
            delta.remove(rook, rook_from);
            delta.add(rook, rook_to);
        }
        MoveFlag::EnPassant => {
            delta.add(mover, to);
            let victim = Piece::new(mover.color.opposite(), PieceKind::Pawn);
            delta.remove(victim, en_passant_victim(from, to));
        }
        _ => {
            if flag.is_capture()
                && let Some(captured) = before.piece_at(to)
            {
                delta.remove(captured, to);
            }
            let placed = flag
                .promotion()
                .map_or(mover, |kind| Piece::new(mover.color, kind));
            delta.add(placed, to);
        }
    }
    if mover.kind == PieceKind::King {
        delta.king = Some((mover.color, from.index(), to.index()));
    }
    delta
}

/// The king square of `color`, a1 if there is none (only in malformed test positions).
fn king_square(position: &Position, color: Color) -> u8 {
    let mut kings = position.pieces(color, PieceKind::King);
    kings.pop_lsb().map_or(0, Square::index)
}

/// A placeholder feature, to fill fixed-size lists before they are written.
const NO_FEATURE: (nnue::Piece, u8) = (
    nnue::Piece::new(nnue::Color::White, nnue::PieceKind::Pawn),
    0,
);

/// Sets `accumulator` to `color`'s perspective of `position`, from every piece on the board.
fn refresh_from_scratch(
    accumulator: &mut nnue::Accumulator,
    net: &nnue::Network,
    position: &Position,
    color: Color,
) {
    // At most 64 pieces fit on the board; a legal position has at most 32.
    let mut pieces = [NO_FEATURE; 64];
    let mut len = 0;
    let occupied = position.by_color(Color::White) | position.by_color(Color::Black);
    for square in occupied {
        if let Some(piece) = position.piece_at(square) {
            pieces[len] = (nnue_piece(piece), square.index());
            len += 1;
        }
    }
    accumulator.refresh(
        net,
        nnue_color(color),
        &pieces[..len],
        king_square(position, color),
    );
}

/// King placements per perspective that share one feature set: each king bucket, on each side
/// of the mirroring line between files d and e.
const SLOTS: usize = 2 * nnue::KING_BUCKETS;

/// The refresh cache's slot for `color`'s king on `king_square`. Two squares share a slot
/// exactly when a king move between them needs no refresh (`nnue::needs_refresh`), which a test
/// checks for every pair.
fn slot(color: Color, king_square: u8) -> usize {
    nnue::king_bucket(nnue_color(color), king_square) * 2 + usize::from(king_square & 7 >= 4)
}

/// The pieces on the board as twelve sets, by colour, then kind.
type PieceSets = [[Bitboard; 6]; 2];

fn piece_sets(position: &Position) -> PieceSets {
    Color::ALL.map(|color| PieceKind::ALL.map(|kind| position.pieces(color, kind)))
}

/// One slot of the [`RefreshCache`]: the accumulator last refreshed there and the pieces it
/// holds, or `None` before the slot's first refresh.
#[derive(Debug, Clone, Copy, Default)]
struct CacheEntry {
    accumulator: nnue::Accumulator,
    pieces: Option<PieceSets>,
}

/// The per-thread refresh cache, the "Finny table" (D-25): for each perspective and king slot,
/// the accumulator last refreshed in that slot and the pieces it was computed from.
///
/// A king move that needs a refresh starts from its slot's accumulator and applies only the
/// pieces that differ, a handful in a game instead of every piece on the board. The crate's
/// arithmetic wraps in i16, so the result equals a full refresh bit for bit, which
/// [`Accumulators::update_from`]'s `debug_assert!` checks (INVARIANT 25). Any slot's contents
/// are valid for any position, so the cache never needs clearing between searches or games.
#[derive(Debug, Clone)]
pub(crate) struct RefreshCache {
    /// Slot `s` of perspective `color` is entry `color.index() * SLOTS + s`.
    entries: Box<[CacheEntry]>,
}

impl RefreshCache {
    /// An empty cache, on the heap: each slot's first refresh fills it.
    pub(crate) fn new() -> Self {
        Self {
            entries: vec![CacheEntry::default(); 2 * SLOTS].into_boxed_slice(),
        }
    }

    /// Sets `accumulator` to `color`'s perspective of `position`, starting from the slot of
    /// `color`'s king, and leaves that slot holding the result.
    fn refresh(
        &mut self,
        net: &nnue::Network,
        position: &Position,
        color: Color,
        accumulator: &mut nnue::Accumulator,
    ) {
        let king = king_square(position, color);
        let entry = &mut self.entries[color.index() * SLOTS + slot(color, king)];
        let now = piece_sets(position);
        if let Some(was) = entry.pieces {
            // A square appears at most once in each list.
            let (mut added, mut removed) = ([NO_FEATURE; 64], [NO_FEATURE; 64]);
            let (mut added_len, mut removed_len) = (0, 0);
            for side in Color::ALL {
                for kind in PieceKind::ALL {
                    let piece = nnue_piece(Piece::new(side, kind));
                    let (now, was) = (
                        now[side.index()][kind.index()],
                        was[side.index()][kind.index()],
                    );
                    for square in now - was {
                        added[added_len] = (piece, square.index());
                        added_len += 1;
                    }
                    for square in was - now {
                        removed[removed_len] = (piece, square.index());
                        removed_len += 1;
                    }
                }
            }
            accumulator.update_from(
                &entry.accumulator,
                net,
                nnue_color(color),
                &added[..added_len],
                &removed[..removed_len],
                king,
            );
        } else {
            refresh_from_scratch(accumulator, net, position, color);
        }
        entry.accumulator = *accumulator;
        entry.pieces = Some(now);
    }
}

/// Both perspectives' feature-transformer outputs for one position, indexed by [`Color`].
///
/// Fixed size and allocation-free (two kilobytes); the search keeps one per ply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Accumulators([nnue::Accumulator; 2]);

impl Accumulators {
    /// One perspective's accumulator.
    pub(crate) fn perspective(&self, color: Color) -> &nnue::Accumulator {
        &self.0[color.index()]
    }

    /// Recomputes both perspectives from every piece on the board.
    pub fn refresh(&mut self, net: &nnue::Network, position: &Position) {
        for color in Color::ALL {
            self.refresh_one(net, position, color);
        }
    }

    fn refresh_one(&mut self, net: &nnue::Network, position: &Position, color: Color) {
        refresh_from_scratch(&mut self.0[color.index()], net, position, color);
    }

    /// Sets `self` to `parent` after the move described by `delta`, where `after` is the
    /// position once the move is made. A perspective whose own king changed its mirror half or
    /// king bucket (the crate's `needs_refresh`) is refreshed through `cache`; the other is
    /// updated incrementally.
    ///
    /// Every update is checked against a full refresh under `debug_assert!` (INVARIANT 25).
    pub(crate) fn update_from(
        &mut self,
        parent: &Self,
        net: &nnue::Network,
        after: &Position,
        delta: &Delta,
        cache: &mut RefreshCache,
    ) {
        for color in Color::ALL {
            match delta.king {
                Some((king_color, from, to))
                    if king_color == color && nnue::needs_refresh(nnue_color(color), from, to) =>
                {
                    cache.refresh(net, after, color, &mut self.0[color.index()]);
                }
                _ => self.0[color.index()].update_from(
                    &parent.0[color.index()],
                    net,
                    nnue_color(color),
                    delta.added(),
                    delta.removed(),
                    king_square(after, color),
                ),
            }
        }
        debug_assert!(
            {
                let mut fresh = Self::default();
                fresh.refresh(net, after);
                fresh == *self
            },
            "incremental accumulator differs from a full refresh"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::{evaluate, net};
    use crate::movegen::test_support::{pseudo_legal_moves, xorshift};
    use crate::movegen::{make_move, unmake_move};
    use crate::notation::fen;

    #[derive(Default)]
    struct Coverage {
        plies: usize,
        castles: usize,
        en_passant: usize,
        promotions: usize,
        capture_promotions: usize,
        refreshes: usize,
    }

    /// Plays a random pseudo-legal line, updating the accumulators move by move, checking each
    /// against a refresh and the evaluation against the mirror; then unwinds it.
    fn playout(
        net: &nnue::Network,
        seed: u64,
        depth: usize,
        coverage: &mut Coverage,
        cache: &mut RefreshCache,
    ) {
        let mut state = seed;
        let mut position = Position::startpos();
        let mut stack = vec![Accumulators::default()];
        stack[0].refresh(net, &position);
        let mut played = Vec::with_capacity(depth);

        for _ in 0..depth {
            let moves = pseudo_legal_moves(&position);
            if moves.is_empty() {
                break;
            }
            state = xorshift(state);
            let m = moves[usize::try_from(state % moves.len() as u64).unwrap()];
            let flag = m.flag();
            match flag {
                MoveFlag::KingCastle | MoveFlag::QueenCastle => coverage.castles += 1,
                MoveFlag::EnPassant => coverage.en_passant += 1,
                _ if flag.is_promotion() => {
                    coverage.promotions += 1;
                    coverage.capture_promotions += usize::from(flag.is_capture());
                }
                _ => {}
            }

            let d = delta(&position, m);
            if let Some((c, from, to)) = d.king {
                coverage.refreshes += usize::from(nnue::needs_refresh(nnue_color(c), from, to));
            }
            played.push((m, make_move(&mut position, m)));
            let mut child = Accumulators::default();
            child.update_from(stack.last().unwrap(), net, &position, &d, cache);

            let mut fresh = Accumulators::default();
            fresh.refresh(net, &position);
            assert_eq!(
                child,
                fresh,
                "update != refresh after {m} at {}",
                fen::serialize(&position)
            );

            let mirrored = position.mirror();
            let mut mirrored_acc = Accumulators::default();
            mirrored_acc.refresh(net, &mirrored);
            assert_eq!(
                evaluate(net, &position, &child),
                evaluate(net, &mirrored, &mirrored_acc),
                "eval(pos) != eval(mirror(pos)) at {}",
                fen::serialize(&position)
            );

            stack.push(child);
            coverage.plies += 1;
        }

        // Unmake back to the root: each popped entry is again the refresh of its position.
        while let Some((m, undo)) = played.pop() {
            stack.pop();
            unmake_move(&mut position, m, undo);
            let mut fresh = Accumulators::default();
            fresh.refresh(net, &position);
            assert_eq!(
                *stack.last().unwrap(),
                fresh,
                "stack entry stale after unmaking {m}"
            );
        }
    }

    #[test]
    fn incremental_updates_equal_refreshes_and_eval_is_symmetric() {
        let net = net::load().unwrap();
        let mut coverage = Coverage::default();
        // One cache across every playout, as across a search: its slots go stale between games.
        let mut cache = RefreshCache::new();
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        for _ in 0..PLAYOUTS {
            seed = xorshift(seed);
            playout(&net, seed, PLAYOUT_DEPTH, &mut coverage, &mut cache);
        }
        assert!(
            coverage.plies > PLAYOUTS * PLAYOUT_DEPTH / 2,
            "playouts ended early"
        );
        assert!(coverage.castles > 0, "no castling exercised");
        assert!(coverage.en_passant > 0, "no en passant exercised");
        assert!(coverage.promotions > 0, "no promotion exercised");
        assert!(
            coverage.capture_promotions > 0,
            "no capture-promotion exercised"
        );
        assert!(coverage.refreshes > 0, "no king move needed a refresh");
    }

    #[test]
    fn refresh_cache_slots_are_the_king_moves_that_need_no_refresh() {
        for color in Color::ALL {
            for from in 0..64 {
                for to in 0..64 {
                    assert_eq!(
                        slot(color, from) == slot(color, to),
                        !nnue::needs_refresh(nnue_color(color), from, to),
                        "{color:?} king {from} -> {to}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_cached_refresh_equals_a_full_refresh() {
        let net = net::load().unwrap();
        let mut cache = RefreshCache::new();
        // Twice over unrelated positions: the second pass starts every refresh from a slot that
        // another position filled.
        for fen in crate::bench::POSITIONS
            .iter()
            .chain(&crate::bench::POSITIONS)
        {
            let position = fen::parse(fen).unwrap();
            let mut full = Accumulators::default();
            full.refresh(&net, &position);
            for color in Color::ALL {
                let mut cached = nnue::Accumulator::default();
                cache.refresh(&net, &position, color, &mut cached);
                assert_eq!(&cached, full.perspective(color), "{color:?} at {fen}");
            }
        }
    }

    /// Expected added or removed pieces.
    type Changes<'a> = &'a [(nnue::Piece, u8)];

    #[test]
    fn deltas_of_special_moves() {
        use crate::board::Square as S;
        let pawn = |c| nnue_piece(Piece::new(c, PieceKind::Pawn));
        let rook = |c| nnue_piece(Piece::new(c, PieceKind::Rook));
        let king = |c| nnue_piece(Piece::new(c, PieceKind::King));
        let queen = |c| nnue_piece(Piece::new(c, PieceKind::Queen));
        let knight = |c| nnue_piece(Piece::new(c, PieceKind::Knight));
        let (w, b) = (Color::White, Color::Black);
        let cases: [(&str, Move, Changes<'_>, Changes<'_>); 4] = [
            (
                "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1",
                Move::new(S::E1, S::C1, MoveFlag::QueenCastle),
                &[(king(w), 2), (rook(w), 3)],
                &[(king(w), 4), (rook(w), 0)],
            ),
            (
                "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1",
                Move::new(S::E8, S::G8, MoveFlag::KingCastle),
                &[(king(b), 62), (rook(b), 61)],
                &[(king(b), 60), (rook(b), 63)],
            ),
            (
                "rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3",
                Move::new(S::E5, S::F6, MoveFlag::EnPassant),
                &[(pawn(w), 45)],
                &[(pawn(w), 36), (pawn(b), 37)],
            ),
            (
                "1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1",
                Move::new(S::A7, S::B8, MoveFlag::QueenPromotionCapture),
                &[(queen(w), 57)],
                &[(pawn(w), 48), (knight(b), 57)],
            ),
        ];
        for (record, m, added, removed) in cases {
            let d = delta(&fen::parse(record).unwrap(), m);
            assert_eq!(d.added(), added, "{record} {m}");
            assert_eq!(d.removed(), removed, "{record} {m}");
        }
    }

    /// How many lines the playout test walks.
    const PLAYOUTS: usize = 600;
    /// How deep each one goes.
    const PLAYOUT_DEPTH: usize = 60;
}
