//! The single draw-score choke point (D-23, D-30, INVARIANT 18).
//!
//! Every draw the search returns goes through [`draw_score`]: fifty-move, repetition,
//! stalemate and insufficient material. None of them is written as a literal zero. Contempt,
//! if it ever arrives, is a one-line change here and never touches the evaluation
//! (INVARIANT 27).

/// The score of a draw reached `ply` plies from the root, from the side to move's point of
/// view.
///
/// Exactly 0 in v1, which `bench` reproducibility requires (D-39).
#[must_use]
pub const fn draw_score(ply: usize) -> i32 {
    let _ = ply;
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draw_is_zero_at_every_ply() {
        assert!((0..256).all(|ply| draw_score(ply) == 0));
    }
}
