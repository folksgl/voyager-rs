//! The game as the GUI described it: a root position, the moves played from it, and the
//! position keys along the way.
//!
//! The keys are what repetition detection needs (D-23). The search gets them as its history
//! (S4.8). Moves arrive as pure-spelling tokens and are resolved by generation (D-38). A token
//! that doesn't resolve is reported and never played.

use thiserror::Error;

use crate::board::{Key, Position};
use crate::movegen::{Move, make_move};
use crate::uci;

/// A `position … moves` token that didn't resolve to a legal move.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error(
    "move {index} (`{token}`) is not legal in the position it was played from; the game stops before it"
)]
pub struct GameError {
    /// Its index in the move list, from 0.
    pub index: usize,
    /// The token as the GUI spelled it.
    pub token: Move,
}

/// The current game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    /// The position before any move.
    root: Position,
    /// The position after every move.
    position: Position,
    /// The moves played from `root`, resolved.
    moves: Vec<Move>,
    /// The key of every position before the current one, oldest first.
    keys: Vec<Key>,
}

impl Game {
    /// A new game from the starting position.
    #[must_use]
    pub fn new() -> Self {
        Self::from_root(Position::startpos())
    }

    /// A game from `root` with no moves played.
    fn from_root(root: Position) -> Self {
        Self {
            position: root.clone(),
            root,
            moves: Vec::new(),
            keys: Vec::new(),
        }
    }

    /// Replaces the game with `root` followed by `tokens`. Each token is resolved with
    /// [`uci::resolve`] against the position it is played from.
    ///
    /// # Errors
    ///
    /// Returns the first token that doesn't resolve. The game keeps every move before it.
    pub fn set(&mut self, root: Position, tokens: &[Move]) -> Result<(), GameError> {
        *self = Self::from_root(root);
        for (index, &token) in tokens.iter().enumerate() {
            let m = uci::resolve(&self.position, token).ok_or(GameError { index, token })?;
            self.keys.push(self.position.key());
            // The game never takes a move back, so the undo token isn't kept.
            let _undo = make_move(&mut self.position, m);
            self.moves.push(m);
        }
        Ok(())
    }

    /// The position before any move.
    #[must_use]
    pub const fn root(&self) -> &Position {
        &self.root
    }

    /// The position after every move: the one the next `go` searches.
    #[must_use]
    pub const fn position(&self) -> &Position {
        &self.position
    }

    /// The moves played from the root.
    #[must_use]
    pub fn moves(&self) -> &[Move] {
        &self.moves
    }

    /// The key of every position before the current one, oldest first.
    ///
    /// It starts at the root, but a root parsed from FEN can carry a halfmove clock of up to
    /// 150 with no keys behind it. A repetition scan must look back
    /// `min(halfmove_clock, history.len())` plies, never `halfmove_clock` alone (S4.8).
    #[must_use]
    pub fn history(&self) -> &[Key] {
        &self.keys
    }
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::fen;

    #[test]
    fn a_position_without_moves_is_set() {
        let root = fen::parse("8/8/8/4k3/8/8/4K3/8 b - - 3 40").unwrap();
        let mut game = Game::new();
        game.set(root.clone(), &[]).unwrap();
        assert_eq!(game.root(), &root);
        assert_eq!(game.position(), &root);
        assert_eq!((game.moves().len(), game.history().len()), (0, 0));
    }

    #[test]
    fn an_unresolved_token_stops_the_game_before_it() {
        // The third token pushes a pawn into the pawn blocking it. The two moves before it
        // are kept, with their keys, and nothing after it is played.
        let tokens: Vec<Move> = ["e2e4", "e7e5", "e4e5", "g1f3"]
            .iter()
            .map(|t| t.parse().unwrap())
            .collect();
        let mut game = Game::new();
        assert_eq!(
            game.set(Position::startpos(), &tokens),
            Err(GameError {
                index: 2,
                token: tokens[2]
            })
        );
        assert_eq!((game.moves().len(), game.history().len()), (2, 2));
        let expected =
            fen::parse("rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq e6 0 2").unwrap();
        assert_eq!(game.position(), &expected);
        assert_eq!(game.history()[0], Position::startpos().key());
    }
}
