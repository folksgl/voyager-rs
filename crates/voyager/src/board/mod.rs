//! Board representation: the vocabulary types, [`Bitboard`], and [`Position`].
//!
//! Nothing in this module depends on a module above it, which is what keeps the
//! crate's internal layering one-way. `Position`'s piece bitboards and mailbox are
//! private to the `position` submodule; the redundancy D-6 requires and the incremental state
//! D-10 requires are only maintainable if nothing outside can write them directly.

mod bitboard;
pub(crate) mod castling;
mod piece;
mod position;
pub(crate) mod shift;
mod square;
mod zobrist;

pub use bitboard::Bitboard;
pub use castling::CastlingRights;
pub use piece::{Color, Piece, PieceKind};
pub(crate) use position::Restored;
pub use position::{LegalityRule, Position};
pub use square::{File, Rank, Square};
pub(crate) use zobrist::NonPawnKey;
pub use zobrist::{Key, MaterialKey, PawnKey};
