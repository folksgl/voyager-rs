//! Standard Algebraic Notation (SAN), written for test suites only.
//!
//! EPD suites give their `bm` and `am` moves in SAN, and the engine has no SAN codec. Writing
//! SAN is much simpler than parsing it: render each legal move and compare strings. So the test
//! side renders and never parses. It writes the move part only, with no `+` or `#`. [`normalize`]
//! strips those suffixes, and `!`/`?` annotations, from the suite's spelling before the compare.

use voyager::board::{PieceKind, Position, Square};
use voyager::movegen::{CheckInfo, Move, MoveFlag, MoveList, generate, is_legal};

/// Every legal move in `position`.
pub fn legal_moves(position: &Position) -> Vec<Move> {
    let check_info = CheckInfo::new(position);
    let mut list = MoveList::new();
    generate(position, &mut list);
    list.as_slice()
        .iter()
        .copied()
        .filter(|&m| is_legal(position, &check_info, m))
        .collect()
}

/// `square` as `e4`.
fn push_square(out: &mut String, square: Square) {
    out.push(char::from(b'a' + square.file().index()));
    out.push(char::from(b'1' + square.rank().index()));
}

/// The SAN letter of a piece kind. Pawns have none.
fn letter(kind: PieceKind) -> Option<char> {
    match kind {
        PieceKind::Pawn => None,
        PieceKind::Knight => Some('N'),
        PieceKind::Bishop => Some('B'),
        PieceKind::Rook => Some('R'),
        PieceKind::Queen => Some('Q'),
        PieceKind::King => Some('K'),
    }
}

/// The SAN of `m`, a move in `legal` (every legal move of `position`), without a check suffix.
///
/// # Panics
///
/// If `m`'s from-square is empty, which a legal move rules out.
pub fn write(position: &Position, legal: &[Move], m: Move) -> String {
    match m.flag() {
        MoveFlag::KingCastle => return "O-O".to_owned(),
        MoveFlag::QueenCastle => return "O-O-O".to_owned(),
        _ => {}
    }
    let kind = position
        .piece_at(m.from())
        .expect("a legal move starts on an occupied square")
        .kind;
    let mut out = String::new();
    if let Some(letter) = letter(kind) {
        out.push(letter);
        // Disambiguate by file, then rank, then both, against the other pieces of the same
        // kind that could also reach the destination.
        let rivals: Vec<Square> = legal
            .iter()
            .filter(|other| {
                other.to() == m.to()
                    && other.from() != m.from()
                    && position.piece_at(other.from()).map(|p| p.kind) == Some(kind)
            })
            .map(|other| other.from())
            .collect();
        if !rivals.is_empty() {
            let file_unique = rivals.iter().all(|s| s.file() != m.from().file());
            let rank_unique = rivals.iter().all(|s| s.rank() != m.from().rank());
            let mut from = String::new();
            push_square(&mut from, m.from());
            if file_unique {
                out.push_str(&from[..1]);
            } else if rank_unique {
                out.push_str(&from[1..]);
            } else {
                out.push_str(&from);
            }
        }
    } else if m.is_capture() {
        out.push(char::from(b'a' + m.from().file().index()));
    }
    if m.is_capture() {
        out.push('x');
    }
    push_square(&mut out, m.to());
    if let Some(promotion) = m.promotion() {
        out.push('=');
        out.extend(letter(promotion));
    }
    out
}

/// A suite's SAN with check, mate and annotation suffixes removed, and `=` written into a
/// promotion that omits it (`e8Q` becomes `e8=Q`), so it compares equal to [`write`]'s output.
pub fn normalize(san: &str) -> String {
    let trimmed = san.trim_end_matches(['+', '#', '!', '?']);
    let bytes = trimmed.as_bytes();
    if let [.., penultimate, last] = bytes
        && penultimate.is_ascii_digit()
        && matches!(last, b'N' | b'B' | b'R' | b'Q')
    {
        let (head, tail) = trimmed.split_at(trimmed.len() - 1);
        return format!("{head}={tail}");
    }
    trimmed.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use voyager::notation::fen;

    /// The SAN of every legal move in `record`, sorted.
    fn all(record: &str) -> Vec<String> {
        let position = fen::parse(record).expect("test FEN parses");
        let legal = legal_moves(&position);
        let mut sans: Vec<String> = legal.iter().map(|&m| write(&position, &legal, m)).collect();
        sans.sort();
        sans
    }

    #[test]
    fn startpos_has_twenty_plain_moves() {
        let sans = all("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
        assert_eq!(sans.len(), 20);
        for san in ["e4", "e3", "Nf3", "Na3", "h4"] {
            assert!(
                sans.contains(&san.to_owned()),
                "{san} missing from {sans:?}"
            );
        }
    }

    #[test]
    fn disambiguates_by_file_then_rank_then_both() {
        // Knights on b1 and f1 both reach d2: file. Rooks on a1 and a5 both reach a3: rank.
        let sans = all("4k3/8/8/R7/8/8/8/RN1K1N2 w - - 0 1");
        for san in ["Nbd2", "Nfd2", "R1a3", "R5a3"] {
            assert!(
                sans.contains(&san.to_owned()),
                "{san} missing from {sans:?}"
            );
        }
        // Queens on a1, a3 and c1 all reach b2: the a1 queen needs both coordinates.
        let sans = all("4k3/8/8/8/8/Q7/8/Q1Q1K3 w - - 0 1");
        for san in ["Qa1b2", "Q3b2", "Qcb2"] {
            assert!(
                sans.contains(&san.to_owned()),
                "{san} missing from {sans:?}"
            );
        }
    }

    #[test]
    fn writes_castling_promotion_and_en_passant() {
        let sans = all("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1");
        assert!(sans.contains(&"O-O".to_owned()) && sans.contains(&"O-O-O".to_owned()));
        let sans = all("1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1");
        for san in ["a8=Q", "a8=N", "axb8=Q", "axb8=R"] {
            assert!(
                sans.contains(&san.to_owned()),
                "{san} missing from {sans:?}"
            );
        }
        let sans = all("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1");
        assert!(sans.contains(&"exd6".to_owned()), "{sans:?}");
    }

    #[test]
    fn normalize_strips_suffixes_and_adds_promotion_equals() {
        assert_eq!(normalize("Rg5+"), "Rg5");
        assert_eq!(normalize("Qxf7#"), "Qxf7");
        assert_eq!(normalize("Nf3!?"), "Nf3");
        assert_eq!(normalize("e8Q"), "e8=Q");
        assert_eq!(normalize("bxa1=N+"), "bxa1=N");
        assert_eq!(normalize("Qe8"), "Qe8");
    }
}
