//! Searches for the magic multipliers in `movegen::magic`, and prints them as Rust source.
//!
//! Run it, and paste the output over the two arrays in `crates/voyager/src/movegen/magic.rs`:
//!
//! ```sh
//! cargo run --release --example magic_search
//! ```
//!
//! # Why this is a rerunnable program and not a table in the repository
//!
//! D-7 checks the magic constants in as literals — searching for them is far too slow for
//! const evaluation and must never happen at engine startup — but 128 opaque 64-bit numbers
//! are unreviewable on their own. A **fixed seed** is what makes them reviewable: rerun this
//! and the output is byte-identical, so a reader can regenerate the constants instead of
//! trusting them. That is the whole reason the PRNG is a hand-rolled xorshift rather than a
//! `rand` dependency, which D-7 rejects by name: `rand` is one line shorter and gives up
//! reproducibility unless the seed is pinned anyway.
//!
//! It lives in `examples/` rather than in a package or a second `src/` binary because D-5
//! warrants a package only for dependencies the engine must not link — this has none — and
//! because `examples/` sits outside the tree INVARIANT 3 greps for `std::io`, so a tool that
//! prints to stdout needs no exemption.
//!
//! # The search
//!
//! For each square, try sparse random multipliers until one maps every occupancy subset of
//! that square's relevant mask to a distinct table slot — or to a slot already holding the
//! same attack set, which is the "fancy" refinement and is why the tables fit in ~840 KiB
//! rather than the ~2 MiB a strictly-injective mapping would need.
//!
//! Sparse candidates (three random words `AND`ed together, so roughly one bit in eight is set)
//! succeed far more often than dense ones, because a magic works by scattering the mask's
//! bits into the high end of the product without them interfering.

use voyager::board::{Bitboard, Square};
use voyager::movegen::{
    RayWalk, SlidingAttacks, bishop_relevant_occupancy, rook_relevant_occupancy,
};

/// The seed. Any non-zero value works; this one is the golden-ratio constant, the same
/// nothing-up-my-sleeve number `board::zobrist` uses.
const SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// One xorshift64 step, on the (12, 25, 27) triple.
///
/// The same triple as `board::zobrist`, chosen there so INVARIANT 7's shift grep needs no
/// exemption. That grep does not scan `examples/`, but using two different generators in one
/// project for no reason is worse than using one.
fn next(state: &mut u64) -> u64 {
    *state ^= *state << 12;
    *state ^= *state >> 25;
    *state ^= *state << 27;
    *state
}

/// A candidate multiplier: sparse, because dense ones almost never work.
fn sparse(state: &mut u64) -> u64 {
    next(state) & next(state) & next(state)
}

/// Every occupancy subset of `mask`, by the carry-rippler trick.
///
/// Repeatedly subtracting the mask and re-masking walks the subsets in a Gray-code-like
/// order and visits each exactly once, ending back at zero.
fn subsets(mask: Bitboard) -> Vec<Bitboard> {
    let mut out = Vec::with_capacity(1 << mask.count());
    let mut subset = 0u64;
    loop {
        out.push(Bitboard::from_bits(subset));
        subset = subset.wrapping_sub(mask.bits()) & mask.bits();
        if subset == 0 {
            break;
        }
    }
    out
}

/// Whether `magic` indexes every occupancy without a destructive collision.
///
/// Two occupancies may land on the same slot as long as they produce the same attacks. That
/// is exactly what `movegen::magic`'s compile-time assertion permits, so the two definitions
/// of "works" are the same one.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the shift leaves at most 12 bits, and usize is at least 16"
)]
fn is_usable(magic: u64, shift: u32, occupancies: &[Bitboard], attacks: &[Bitboard]) -> bool {
    let mut table = vec![Bitboard::EMPTY; 1 << (64 - shift)];

    for (occupancy, &expected) in occupancies.iter().zip(attacks) {
        let index = (occupancy.bits().wrapping_mul(magic) >> shift) as usize;
        let slot = table[index];
        if slot.is_empty() {
            table[index] = expected;
        } else if slot != expected {
            return false;
        }
    }
    true
}

/// Finds one magic for one square.
fn search(state: &mut u64, mask: Bitboard, attacks: &[Bitboard], occupancies: &[Bitboard]) -> u64 {
    let shift = 64 - mask.count();

    loop {
        let magic = sparse(state);

        // A magic has to move the mask's bits into the top byte of the product; if fewer
        // than six of them land there, the index cannot be well spread and the fill below
        // will almost certainly fail. Rejecting those first is the difference between a
        // search that takes a second and one that takes a minute.
        if (mask.bits().wrapping_mul(magic) >> 56).count_ones() < 6 {
            continue;
        }
        if is_usable(magic, shift, occupancies, attacks) {
            return magic;
        }
    }
}

/// Formats one multiplier as `0xffff_ffff_ffff_ffff`.
///
/// The digit grouping is not decoration: `clippy::unreadable_literal` is a workspace lint, so
/// an unseparated literal fails the build. Emitting them already grouped is what keeps the
/// output paste-ready and keeps a rerun byte-identical to the file it is diffed against.
fn literal(magic: u64) -> String {
    let digits = format!("{magic:016x}");
    let groups: Vec<&str> = (0..4).map(|i| &digits[i * 4..i * 4 + 4]).collect();
    format!("0x{}", groups.join("_"))
}

/// Prints one array of literals in a form that can be pasted into `magic.rs`.
fn emit(name: &str, magics: &[u64; 64]) {
    println!("#[rustfmt::skip]");
    println!("const {name}: [u64; 64] = [");
    for row in magics.chunks(4) {
        let cells: Vec<String> = row.iter().copied().map(literal).collect();
        println!("    {},", cells.join(", "));
    }
    println!("];");
}

fn main() {
    let mut state = SEED;
    let mut rook_magics = [0u64; 64];
    let mut bishop_magics = [0u64; 64];
    let mut rook_entries = 0usize;
    let mut bishop_entries = 0usize;

    // Rooks first, then bishops, one square at a time from a single stream. The order is
    // what makes the output reproducible, so it must not be reshuffled.
    for (index, square) in Square::ALL.into_iter().enumerate() {
        let mask = rook_relevant_occupancy(square);
        let occupancies = subsets(mask);
        let attacks: Vec<Bitboard> = occupancies
            .iter()
            .map(|&occupancy| RayWalk::rook_attacks(square, occupancy))
            .collect();

        rook_entries += occupancies.len();
        rook_magics[index] = search(&mut state, mask, &attacks, &occupancies);
    }

    for (index, square) in Square::ALL.into_iter().enumerate() {
        let mask = bishop_relevant_occupancy(square);
        let occupancies = subsets(mask);
        let attacks: Vec<Bitboard> = occupancies
            .iter()
            .map(|&occupancy| RayWalk::bishop_attacks(square, occupancy))
            .collect();

        bishop_entries += occupancies.len();
        bishop_magics[index] = search(&mut state, mask, &attacks, &occupancies);
    }

    emit("ROOK_MAGICS", &rook_magics);
    println!();
    emit("BISHOP_MAGICS", &bishop_magics);

    let bytes = (rook_entries + bishop_entries) * size_of::<Bitboard>();
    println!();
    println!("// rook table:   {rook_entries} entries");
    println!("// bishop table: {bishop_entries} entries");
    // Integer tenths rather than a float: `usize as f64` is a precision-loss lint for a
    // figure that is only ever read to one decimal place anyway.
    let tenths = bytes * 10 / 1024;
    println!(
        "// total:        {bytes} bytes ({}.{} KiB)",
        tenths / 10,
        tenths % 10
    );
}
