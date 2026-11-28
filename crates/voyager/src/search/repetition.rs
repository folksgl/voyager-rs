//! Repetition detection (D-23): one stack of position keys covering the game played before the
//! root and the search path below it.
//!
//! It is separate from D-9's `Undo` records, and has to be. Those are per-ply tokens that live
//! in the search's recursion frames and stop at the root, but a repetition must also see the
//! positions played before the search began.
//!
//! A node is a draw when its key appears earlier on the stack:
//! - **once, strictly after the root**: a twofold repetition inside the search. Waiting for
//!   the third occurrence only burns tempo (D-3, D-23).
//! - **twice, at or before the root**: a true threefold with the game's history (D-3). One
//!   earlier occurrence back there isn't enough. The opponent never agreed to repeat it inside
//!   this search.
//!
//! Keys are D-11 main keys. D-11 hashes castling rights, and hashes the en passant file only
//! when the capture exists (INVARIANT 9), so equal keys mean FIDE 9.2's "same position".
//!
//! The scan walks back in steps of two plies (the same side to move), starting four plies back
//! and going no further than the halfmove clock. An irreversible move makes everything older
//! unreachable. The clock is also clamped to the keys actually on the stack: a FEN root can
//! carry a clock of up to 150 with no history behind it.
//!
//! A null move (D-22) bounds the scan as well. Nothing before it can repeat a position after
//! it: the null move is not a move of the game, so a line through it can't repeat anything
//! the game played. The stack remembers where the latest null move on the path landed, and the
//! scan stops there.

use super::MAX_PLY;
use super::draw::FIFTY_MOVE_PLIES;
use crate::board::{Key, Position};

/// The closest an earlier occurrence of the same position can be: two moves by each side.
const MIN_DISTANCE: usize = 4;

/// The game's keys from the root back, then the search path's keys below it.
pub(crate) struct KeyStack {
    /// Oldest first. The last entry is the current position.
    keys: Vec<Key>,
    /// The root's index in `keys`.
    root: usize,
    /// The index in `keys` of the position the latest null move on the path reached, if any.
    null: Option<usize>,
}

impl KeyStack {
    /// An empty stack, with room for as much history as can matter plus a full search path,
    /// so that neither [`Self::reset`] nor [`Self::push`] allocates (INVARIANT 20).
    pub(crate) fn new() -> Self {
        Self {
            keys: Vec::with_capacity(usize::from(FIFTY_MOVE_PLIES) + MAX_PLY + 1),
            root: 0,
            null: None,
        }
    }

    /// Starts a search at `root`, after `history`: the game's keys before `root`, oldest first.
    ///
    /// Only the last `min(halfmove clock, FIFTY_MOVE_PLIES)` keys of `history` are kept. Nothing
    /// before the last irreversible move can repeat. Nothing a hundred plies back can be reached
    /// either: a node whose clock has got there returns the fifty-move draw before it scans.
    pub(crate) fn reset(&mut self, history: &[Key], root: &Position) {
        let kept = usize::from(root.halfmove_clock().min(FIFTY_MOVE_PLIES)).min(history.len());
        self.keys.clear();
        self.keys
            .extend_from_slice(&history[history.len() - kept..]);
        self.root = self.keys.len();
        self.null = None;
        self.keys.push(root.key());
    }

    /// Records the position just reached by a move.
    pub(crate) fn push(&mut self, key: Key) {
        debug_assert!(self.keys.len() < self.keys.capacity(), "would allocate");
        self.keys.push(key);
    }

    /// Forgets the position a move is being taken back from.
    pub(crate) fn pop(&mut self) {
        debug_assert!(self.keys.len() > self.root + 1, "popped the root");
        debug_assert!(
            self.null.is_none_or(|n| n < self.keys.len() - 1),
            "popped a null move with `pop`"
        );
        self.keys.pop();
    }

    /// Records the position a null move just reached. Returns the previous null move's index,
    /// which [`Self::pop_null`] restores.
    pub(crate) fn push_null(&mut self, key: Key) -> Option<usize> {
        self.push(key);
        self.null.replace(self.keys.len() - 1)
    }

    /// Forgets the position a null move is being taken back from. `previous` is what
    /// [`Self::push_null`] returned.
    pub(crate) fn pop_null(&mut self, previous: Option<usize>) {
        debug_assert_eq!(self.null, Some(self.keys.len() - 1), "not a null move");
        self.null = previous;
        self.keys.pop();
    }

    /// Whether the current position was reached by a null move.
    pub(crate) fn after_null(&self) -> bool {
        self.null == Some(self.keys.len() - 1)
    }

    /// How many positions are on the search path below the root.
    pub(crate) fn depth(&self) -> usize {
        self.keys.len() - self.root - 1
    }

    /// Whether the current position is a draw by repetition, given its halfmove clock.
    pub(crate) fn is_repetition(&self, halfmove_clock: u16) -> bool {
        let Some(top) = self.keys.len().checked_sub(1) else {
            return false;
        };
        let current = self.keys[top];
        let floor = self.null.unwrap_or(0);
        let reach = usize::from(halfmove_clock).min(top - floor);
        let mut before_root = 0;
        for distance in (MIN_DISTANCE..=reach).step_by(2) {
            let i = top - distance;
            if self.keys[i] == current {
                if i > self.root {
                    return true;
                }
                before_root += 1;
                if before_root == 2 {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::fen;

    /// A distinct key per letter, so a sequence like `"ABCDA"` reads as a game.
    fn key(c: char) -> Key {
        Key::from_bits(0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(u64::from(c)))
    }

    /// A stack over `history` (the keys before the root), then `root`, then `path` below it,
    /// one key per letter.
    fn stack(history: &str, root: char, path: &str) -> KeyStack {
        let mut stack = KeyStack::new();
        stack.keys.extend(history.chars().map(key));
        stack.root = stack.keys.len();
        stack.keys.push(key(root));
        stack.keys.extend(path.chars().map(key));
        stack
    }

    #[test]
    fn repetitions_are_twofold_in_the_search_and_threefold_before_it() {
        // (history, root, path, halfmove clock, a draw?)
        let cases = [
            // Back to a position first seen inside the search.
            ("", 'R', "ABCDA", 10, true),
            // Back to the root once: not yet a draw.
            ("", 'R', "ABCR", 10, false),
            // Back to a position seen once before the root.
            ("AXYZ", 'R', "BCDA", 10, false),
            // The root itself, already seen once before: threefold.
            ("RXYZ", 'R', "ABCR", 10, true),
            // A position seen twice before the root: threefold.
            ("AXYZAXYZ", 'R', "BCDA", 20, true),
            // One occurrence before the root and one inside the search: twofold inside.
            ("AXYZ", 'R', "BCDAPQSA", 20, true),
            // An irreversible move since the earlier occurrence hides it.
            ("", 'R', "ABCDA", 3, false),
            ("RXYZ", 'R', "ABCR", 7, false),
            // A clock beyond every key on the stack.
            ("", 'R', "AB", 150, false),
            // An odd distance is the other side to move: never compared.
            ("", 'R', "ABCDEA", 10, false),
        ];
        for (history, root, path, clock, expected) in cases {
            let stack = stack(history, root, path);
            assert_eq!(
                stack.is_repetition(clock),
                expected,
                "{history} | {root} | {path} @ {clock}"
            );
        }
    }

    #[test]
    fn reset_keeps_only_the_history_the_clock_can_reach() {
        let history: Vec<Key> = "ABCDEFGH".chars().map(key).collect();
        let mut stack = KeyStack::new();
        let capacity = stack.keys.capacity();
        // (halfmove clock, history keys kept)
        for (clock, kept) in [(0, 0), (3, 3), (8, 8), (150, 8)] {
            let root = fen::parse(&format!("4k3/8/8/8/8/8/8/4K3 w - - {clock} 80")).unwrap();
            stack.reset(&history, &root);
            assert_eq!(stack.root, kept, "{clock}");
            assert_eq!(
                stack.keys[..kept],
                history[history.len() - kept..],
                "{clock}"
            );
            assert_eq!(stack.keys.last(), Some(&root.key()));
            assert_eq!(stack.depth(), 0);
        }
        // A long game keeps no more than a hundred plies.
        let long: Vec<Key> = (0..300_u64).map(Key::from_bits).collect();
        let root = fen::parse("4k3/8/8/8/8/8/8/4K3 w - - 140 200").unwrap();
        stack.reset(&long, &root);
        assert_eq!(stack.root, usize::from(FIFTY_MOVE_PLIES));
        assert_eq!(stack.keys.capacity(), capacity);
    }

    #[test]
    fn a_null_move_bounds_the_scan() {
        // The root R, then A B C D, a null move to N, then path keys after it.
        let mut stack = stack("", 'R', "ABCD");
        let previous = stack.push_null(key('N'));
        assert_eq!(previous, None);
        assert!(stack.after_null());
        // `C` again, four plies after `C` but across the null move: not a repetition.
        for c in "XYC".chars() {
            stack.push(key(c));
        }
        assert!(!stack.after_null());
        assert!(!stack.is_repetition(20));
        // `N` again, four plies after the null move landed on it: a repetition.
        stack.pop();
        stack.push(key('Z'));
        stack.push(key('N'));
        assert!(stack.is_repetition(20));
        // Back above the null move, the old reach returns.
        for _ in 0..4 {
            stack.pop();
        }
        stack.pop_null(previous);
        assert!(!stack.after_null());
        stack.push(key('E'));
        stack.push(key('B'));
        assert!(stack.is_repetition(20));
    }
}
