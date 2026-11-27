//! Score units and sentinels (D-26).
//!
//! One centipawn value, side-to-move relative. Scores are stored as `i16` and searched as `i32`
//! (INVARIANT 24); the bands below are CONSTANTS.md's, ordered so one comparison classifies a
//! score.

/// The deepest ply the search can reach.
pub const MAX_PLY: i32 = 256;
/// A mate delivered at the root. Mate scores lie in `[MATE_IN_MAX_PLY, MATE]`.
pub const MATE: i32 = 32_000;
/// The smallest mate score.
pub const MATE_IN_MAX_PLY: i32 = MATE - MAX_PLY;
/// A tablebase win at the root. Tablebase scores lie in `[TB_WIN_IN_MAX_PLY, TB_WIN]` (D-33).
pub const TB_WIN: i32 = MATE_IN_MAX_PLY - 1;
/// The smallest tablebase-win score; normal evaluations are strictly smaller in magnitude.
pub const TB_WIN_IN_MAX_PLY: i32 = TB_WIN - MAX_PLY;

/// Above every score the search can return, with headroom over [`MATE`] (D-17, D-26). The
/// search's full window is `[-INFINITE, INFINITE]`.
pub const INFINITE: i32 = MATE + 1;

const _: () = assert!(INFINITE <= i16::MAX as i32 && TB_WIN_IN_MAX_PLY == 31_487);

/// Clamps a raw evaluation strictly inside the normal-eval band, so it can never be read as a
/// tablebase or mate score (D-26).
#[must_use]
pub const fn clamp_eval(cp: i32) -> i32 {
    let limit = TB_WIN_IN_MAX_PLY - 1;
    if cp > limit {
        limit
    } else if cp < -limit {
        -limit
    } else {
        cp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentinels_match_constants_md() {
        assert_eq!(
            (INFINITE, MATE, MATE_IN_MAX_PLY, TB_WIN, TB_WIN_IN_MAX_PLY),
            (32_001, 32_000, 31_744, 31_743, 31_487)
        );
    }

    #[test]
    fn clamp_stays_strictly_inside_the_band() {
        let cases = [
            (0, 0),
            (-25, -25),
            (31_486, 31_486),
            (31_487, 31_486),
            (-31_487, -31_486),
            (i32::MAX, 31_486),
            (i32::MIN, -31_486),
        ];
        for (raw, clamped) in cases {
            assert_eq!(clamp_eval(raw), clamped, "{raw}");
            assert!(clamp_eval(raw).abs() < TB_WIN_IN_MAX_PLY);
        }
    }
}
