//! Ordering primitives: the captured piece and the MVV-LVA key (D-21).
//!
//! A 16-bit [`Move`] carries neither the piece that moves nor the piece it takes (D-13), so
//! ordering reads both from D-6's mailbox (INVARIANT 22, D-21). The moving
//! piece is `position.piece_at(m.from())`. The captured piece needs [`captured_kind`],
//! because an en passant victim isn't on the destination square.
//!
//! Quiescence (D-20) orders by [`tactical_key`]: MVV-LVA with a queen promotion counted as
//! winning a queen. The main search's ordering (D-21) weights the same key and adds capture
//! history on both sides of a SEE partition, around the table move, the killers and quiet
//! history, which are search's.

use crate::board::{PieceKind, Position};

use super::moves::{Move, MoveFlag};

/// The most valuable victim's weight, by [`PieceKind::index`]: pawn 8 up to king 48. The step
/// of 8 exceeds any attacker's index, so the victim always decides first.
const VICTIM: [i32; 6] = [8, 16, 24, 32, 40, 48];

/// The least valuable attacker's penalty, by [`PieceKind::index`].
const ATTACKER: [i32; 6] = [0, 1, 2, 3, 4, 5];

/// The kind of piece `m` captures, or `None` for a move that captures nothing.
///
/// En passant takes a pawn that isn't on the destination square. Every other capture takes
/// whatever the mailbox holds there.
#[must_use]
pub fn captured_kind(position: &Position, m: Move) -> Option<PieceKind> {
    match m.flag() {
        MoveFlag::EnPassant => Some(PieceKind::Pawn),
        flag if flag.is_capture() => position.piece_at(m.to()).map(|piece| piece.kind),
        _ => None,
    }
}

/// The MVV-LVA key of `m`: most valuable victim first, then least valuable attacker. Higher
/// sorts first.
///
/// The key is `8 × victim − attacker` over piece indices, so every capture scores at least
/// 3 (king takes pawn), and a move that captures nothing scores minus its attacker's index,
/// from 0 for a pawn to −5 for a king. The key alone is not a total order: two pawns taking
/// the same queen tie, and a capture-promotion scores the same whatever it promotes to.
/// Ties are left to the caller. The search breaks them by generation order, which makes the
/// order total, as D-14's picker needs. Where promotions rank is the caller's policy, not this
/// key's: quiescence uses [`tactical_key`].
#[must_use]
pub fn mvv_lva(position: &Position, m: Move) -> i32 {
    let victim = captured_kind(position, m).map_or(0, |kind| VICTIM[kind.index()]);
    let attacker = position
        .piece_at(m.from())
        .map_or(0, |piece| ATTACKER[piece.kind.index()]);
    victim - attacker
}

/// Quiescence's ordering key (D-20): [`mvv_lva`], plus a queen's victim weight when `m`
/// promotes to a queen. A quiet queen promotion ranks with pawn takes queen, and a capture
/// that promotes to a queen ranks above every plain capture of the same victim.
/// Under-promotions get no bonus: quiescence doesn't search them.
#[must_use]
pub fn tactical_key(position: &Position, m: Move) -> i32 {
    let promotion = if m.promotion() == Some(PieceKind::Queen) {
        VICTIM[PieceKind::Queen.index()]
    } else {
        0
    };
    mvv_lva(position, m) + promotion
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movegen::test_support::legal_moves;
    use crate::notation::fen;

    fn find(position: &Position, uci: &str) -> Move {
        legal_moves(position)
            .into_iter()
            .find(|m| m.to_string() == uci)
            .unwrap_or_else(|| panic!("{uci} is not legal in {}", fen::serialize(position)))
    }

    #[test]
    fn victims_decide_first_then_attackers() {
        // d4 and f4 pawns, the c4 knight and the e1 queen all reach the e5 queen; the d4 pawn
        // also reaches the c5 rook.
        let position = fen::parse("4k3/8/8/2r1q3/2NP1P2/8/8/4QK2 w - - 0 1").unwrap();
        let keys: Vec<i32> = ["d4e5", "c4e5", "e1e5", "d4c5"]
            .iter()
            .map(|uci| mvv_lva(&position, find(&position, uci)))
            .collect();
        assert_eq!(keys, [40, 39, 36, 32]);
        assert_eq!(
            mvv_lva(&position, find(&position, "f4e5")),
            mvv_lva(&position, find(&position, "d4e5"))
        );

        // The weakest capture still outranks every quiet move.
        let position = fen::parse("4k3/8/8/8/8/8/3p4/4K3 w - - 0 1").unwrap();
        let king_takes_pawn = mvv_lva(&position, find(&position, "e1d2"));
        assert_eq!(king_takes_pawn, 3);
        for m in legal_moves(&position) {
            if !m.is_capture() {
                assert!(mvv_lva(&position, m) <= 0, "{m}");
            }
        }

        // En passant is pawn takes pawn.
        let position = fen::parse("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1").unwrap();
        assert_eq!(mvv_lva(&position, find(&position, "e5d6")), 8);
    }

    #[test]
    fn captured_kind_reads_the_mailbox_and_knows_en_passant() {
        let cases = [
            (
                "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1",
                "e5d6",
                Some(PieceKind::Pawn),
            ),
            ("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1", "e5e6", None),
            (
                "4k3/8/8/2r1q3/2NP1P2/8/8/4QK2 w - - 0 1",
                "e1e5",
                Some(PieceKind::Queen),
            ),
            ("4k3/8/8/8/8/8/8/4K2R w K - 0 1", "e1g1", None),
            (
                "1r2k3/P7/8/8/8/8/8/4K3 w - - 0 1",
                "a7b8q",
                Some(PieceKind::Rook),
            ),
            ("1r2k3/P7/8/8/8/8/8/4K3 w - - 0 1", "a7a8q", None),
        ];
        for (record, uci, expected) in cases {
            let position = fen::parse(record).unwrap();
            assert_eq!(
                captured_kind(&position, find(&position, uci)),
                expected,
                "{record} {uci}"
            );
        }
    }

    #[test]
    fn tactical_key_counts_a_queen_promotion_as_winning_a_queen() {
        let position = fen::parse("1r2k3/P7/8/8/8/8/8/4K3 w - - 0 1").unwrap();
        let key = |uci| tactical_key(&position, find(&position, uci));
        assert_eq!(key("a7a8q"), 40);
        assert_eq!(key("a7b8q"), 72);
        // Under-promotions get no bonus.
        assert_eq!(key("a7a8n"), 0);
        assert_eq!(key("a7b8n"), 32);

        // A plain capture keeps its MVV-LVA key.
        let position = fen::parse("4k3/8/8/2r1q3/2NP1P2/8/8/4QK2 w - - 0 1").unwrap();
        for m in legal_moves(&position) {
            assert_eq!(tactical_key(&position, m), mvv_lva(&position, m), "{m}");
        }
    }
}
