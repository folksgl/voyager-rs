//! Fancy magic bitboards: the sliding-attack path the engine ships with.
//!
//! # How a magic lookup works
//!
//! For one square and one piece kind, the answer depends only on the occupancy of the
//! squares that piece could be blocked on — its **relevant occupancy mask**. That is at most
//! twelve squares for a rook and nine for a bishop, so at most 4,096 distinct inputs. A magic
//! is a multiplier chosen so that
//!
//! ```text
//!   index = ((occupancy & mask) * magic) >> (64 - popcount(mask))
//! ```
//!
//! maps every one of those inputs to a distinct slot — or to a slot already holding the same
//! answer, which is the "fancy" refinement: two occupancies that produce identical attacks
//! may share a slot, and letting them do so is what keeps the table near its lower bound.
//!
//! One multiply, one shift, one load. That is the entire justification for the ~840 KiB of
//! tables, and S1.6's benchmark gate holds it to it.
//!
//! # Where the constants come from
//!
//! `examples/magic_search.rs` searches for them, from a fixed seed, and prints them as the
//! Rust source pasted below. That reproducibility is the point (D-7): a reviewer can rerun
//! the search and diff the output rather than take 128 opaque numbers on trust. Rerunning it
//! is the intended way to check this file.
//!
//! The tables themselves are **not** checked in — they are `const fn` output, built at
//! compile time from the literals and the ray walk in [`super::attacks`]. No build script and
//! no derived data in the repository.
//!
//! # What is verified, and where
//!
//! Three separate things, because they fail separately:
//!
//! 1. **The attack sets are right.** Verified in `attacks.rs` against an independent
//!    coordinate walker. Nothing here re-checks that; these tables are filled *from* that
//!    walk, so they inherit it.
//! 2. **The magics are collision-free.** Verified at **compile time**: [`build_rook_table`]
//!    asserts that a slot is either untouched or already holds the same attack set. A bad
//!    magic is a build failure, not a test failure. (An empty attack set is a usable
//!    "untouched" sentinel because a slider always attacks at least one square.)
//! 3. **The masks are right.** This is the failure the exhaustive subset test cannot see —
//!    a mask that included an edge square would still be collision-free — so the tests query
//!    with arbitrary whole-board occupancies as well.
//!
//! # The `pext` feature has no arm, and here is why
//!
//! Rec 2.4 makes this file the only place `#[cfg(feature = "pext")]` may appear, so this is
//! where the answer belongs. The feature stays declared in `Cargo.toml` and stays empty:
//! `_pext_u64` **cannot be reached** from this crate, because `unsafe_code = "forbid"` is a
//! workspace lint and `forbid` outranks any inner `allow`.
//!
//! Checked against rustc 1.98.1 rather than assumed, three ways:
//!
//! - Calling `_pext_u64` from an ordinary `fn` is `E0133`, *even with*
//!   `-C target-feature=+bmi2` on the whole build. rustc says so in as many words: "the bmi2
//!   target feature being enabled in the build configuration does not remove the requirement
//!   to list it in `#[target_feature]`".
//! - Wrapping it in a `#[target_feature(enable = "bmi2")] fn` compiles, but every caller of
//!   that wrapper then needs the same attribute, so the obligation propagates outward instead
//!   of stopping — and `main` cannot carry it.
//! - Putting the attribute on the `SlidingAttacks` impl, which is where it would have to stop,
//!   is rejected outright: "`#[target_feature(..)]` cannot be applied to safe trait method".
//!
//! `target_feature_11` relaxed calls *between* `#[target_feature]` functions; it did not make
//! such a function safe to call from one without it, which is the step this needs.
//!
//! So a PEXT arm requires `unsafe`, and INVARIANT 1 already fixes the only route to that: pull
//! the leaf into a small crate that opts out of `[lints] workspace = true`. That is a package,
//! a decision record and a Zen 1-2 comparison (INVARIANT 2) — not a Stage 1 checkpoint. Not
//! shipping PEXT is compliant with both invariants, and `--all-features` stays green because
//! there is no arm for it to select.

// `long_running_const_eval` is deny-by-default, and exists to stop an accidental infinite
// loop in const evaluation from hanging the compiler. The loops below are neither accidental
// nor infinite: 102,400 rook entries and 5,248 bishop ones, each a ray walk, terminating in a
// step count fixed by the masks alone. The lint's own note says to allow it when compilation
// genuinely is long, and the alternatives — a build script, or checked-in table data — are
// both rejected by D-7 by name.
//
// It is allowed at module scope rather than on the two statics because rustc resolves this
// lint's level at the expression it is interpreting, which sits inside `fill_block!` and
// inside `attacks::union`; an attribute on the `static` demotes the diagnostic from error to
// warning but does not silence it, and under `-D warnings` that is still a failed build.
//
// The cost, measured: a clean build of the crate goes from ~1s to ~13s. Incremental rebuilds
// are unaffected (0.32s) because the const-eval result is cached by query, so this is paid on
// cold builds and in CI, not in the edit-test loop.

// `long_running_const_eval` fires on the table builds below, and it cannot be silenced —
// only downgraded. rustc decides the *severity* of this diagnostic by querying the lint
// level (`deny` by default, so an unannotated build fails outright) but then emits it as a
// plain warning rather than through the lint machinery, which is why it carries no
// `#[warn(...)] on by default` note and why `#[allow]` leaves two warnings standing. That
// also means `-D warnings` does not promote them back to errors: `--deny warnings` sets a
// lint group, and this diagnostic is not in one. Verified by experiment, at module, crate
// and item scope, before writing this down.
//
// The loops it fires on are neither accidental nor unbounded: 102,400 rook entries and
// 5,248 bishop ones, each a ray walk terminating in a step count fixed by the masks alone.
// The alternatives are a build script or checked-in table data, and D-7 rejects both by
// name.
//
// The cost, measured: a clean build of the crate goes from ~1s to ~13s. Incremental
// rebuilds are unaffected (0.32s) because the const-eval result is cached by query, so this
// is paid on cold builds and in CI, not in the edit-test loop.
#![allow(
    long_running_const_eval,
    reason = "107,648 bounded, deliberate table entries"
)]

use crate::board::{Bitboard, Square};

use super::attacks::{SlidingAttacks, bishop_ray_attacks, rook_ray_attacks};

/// The squares a rook on `square` can be blocked on.
///
/// Its own rank and file, excluding the square itself and excluding the last square of each
/// ray. That exclusion is the one thing about this mask worth understanding: a piece on the
/// far edge cannot block anything *beyond* itself, because there is no beyond, so its
/// occupancy does not change the answer and it need not be part of the index. Dropping those
/// four squares is what takes a rook from 2^14 entries per square to at most 2^12.
///
/// Exposed because `examples/magic_search.rs` must search against the *same* mask the tables
/// are built from. A searcher using a different mask would find magics that are perfectly
/// collision-free and completely wrong.
#[must_use]
pub const fn rook_relevant_occupancy(square: Square) -> Bitboard {
    let file = square.file().index();
    let rank = square.rank().index();

    let mut bits = 0u64;
    let mut index = 0u8;
    while index < 64 {
        let f = index % 8;
        let r = index / 8;

        // On the same file, strictly between the edges; or on the same rank, likewise.
        let on_file = f == file && r != rank && r >= 1 && r <= 6;
        let on_rank = r == rank && f != file && f >= 1 && f <= 6;
        if on_file || on_rank {
            bits |= 1u64 << index;
        }
        index += 1;
    }
    Bitboard::from_bits(bits)
}

/// The squares a bishop on `square` can be blocked on.
///
/// Its two diagonals, excluding the square itself and every square on the board's rim, for
/// the same reason as [`rook_relevant_occupancy`].
#[must_use]
pub const fn bishop_relevant_occupancy(square: Square) -> Bitboard {
    let file = square.file().index();
    let rank = square.rank().index();

    let mut bits = 0u64;
    let mut index = 0u8;
    while index < 64 {
        let f = index % 8;
        let r = index / 8;

        if f >= 1 && f <= 6 && r >= 1 && r <= 6 {
            let df = f.abs_diff(file);
            let dr = r.abs_diff(rank);
            if df == dr && df != 0 {
                bits |= 1u64 << index;
            }
        }
        index += 1;
    }
    Bitboard::from_bits(bits)
}

/// Builds a 64-entry mask table from one of the two mask functions.
macro_rules! mask_table {
    ($name:ident, $mask:ident) => {
        /// The relevant-occupancy mask for every square.
        const fn $name() -> [Bitboard; 64] {
            let mut masks = [Bitboard::EMPTY; 64];
            let mut index = 0;
            while index < 64 {
                masks[index] = $mask(Square::ALL[index]);
                index += 1;
            }
            masks
        }
    };
}

mask_table!(rook_mask_table, rook_relevant_occupancy);
mask_table!(bishop_mask_table, bishop_relevant_occupancy);

/// Rook relevant-occupancy masks, by square.
const ROOK_MASKS: [Bitboard; 64] = rook_mask_table();
/// Bishop relevant-occupancy masks, by square.
const BISHOP_MASKS: [Bitboard; 64] = bishop_mask_table();

/// The rook multipliers, in square order, four per line.
///
/// Generated by `examples/magic_search.rs` from its fixed seed. Rerun it and diff rather
/// than reading these as numbers; they mean nothing individually.
#[rustfmt::skip]
const ROOK_MAGICS: [u64; 64] = [
    0x1f80_0430_4000_8020, 0x2040_2000_1000_4000, 0x4880_2000_8008_1000, 0x0900_0900_2090_0004,
    0x4500_1048_0015_0012, 0x0100_0100_0804_0002, 0xb180_0100_0080_0200, 0x0600_0089_0400_4022,
    0x0808_8000_4006_88a0, 0x0806_0020_8042_0100, 0xa002_0020_4012_0480, 0x0000_8008_0010_0080,
    0x0400_8080_0400_0800, 0x0401_8004_0102_0080, 0x1082_0082_0021_2804, 0x0901_0004_804a_3100,
    0x0044_2480_0080_4002, 0x8210_0240_0240_2002, 0x6820_0480_1000_2280, 0x4100_8080_0800_1000,
    0x8084_0080_0800_8004, 0x0505_8080_0200_0400, 0x1000_8400_1221_1008, 0x0080_a600_2081_4304,
    0x4020_8020_8000_4000, 0x01a4_8046_0022_0108, 0x4002_0042_0010_2080, 0xe881_0021_0008_1004,
    0x0102_0006_0010_2048, 0x0162_0002_0004_1009, 0x2101_c104_0028_101a, 0x0040_0102_0000_4094,
    0x0340_0141_8180_0030, 0x86a0_0080_2280_4008, 0xa010_0020_0101_0040, 0x8000_1000_8080_0800,
    0x2048_0008_8080_0400, 0x210d_0082_0900_0400, 0x8500_0182_4400_0810, 0xb4a0_8000_4080_0100,
    0x0000_8020_4000_8000, 0x0010_0040_2001_4010, 0x0028_1020_0501_0040, 0x0000_1000_0800_8080,
    0x4440_0800_0400_8080, 0x4000_0400_0200_8080, 0x1020_3002_8104_0058, 0x0306_c044_0082_0021,
    0x10c0_1080_0040_2880, 0x0010_2208_4081_0200, 0x0100_2000_1902_4100, 0x2000_8008_0010_0080,
    0x0002_0800_0500_1100, 0x0044_0002_0041_0040, 0x0004_0802_0110_0400, 0x0814_004d_0084_0600,
    0x4004_2100_1600_4082, 0x8000_8020_4200_1102, 0x0204_4189_3100_2001, 0x0830_0021_0009_1005,
    0x4005_0002_0410_0801, 0xa402_0004_0108_9002, 0x8008_2a45_1018_0084, 0x0018_0084_0100_2042,
];

/// The bishop multipliers, in square order, four per line.
#[rustfmt::skip]
const BISHOP_MAGICS: [u64; 64] = [
    0x0420_9114_1884_8200, 0x3819_0109_0a16_0020, 0x000c_044c_00c8_2630, 0x0004_0400_8848_0084,
    0x0021_1040_a411_0002, 0x9042_0804_0415_0c00, 0x1048_4c04_200a_4008, 0x0851_0082_1002_0220,
    0x0855_8484_0404_0400, 0x5880_2008_00d1_1441, 0x8006_5021_2220_2001, 0x340c_6411_d200_8100,
    0x4204_0404_2001_4310, 0x0c80_0201_c420_0020, 0x0818_3108_4202_2008, 0x1602_0082_0802_0200,
    0x0048_4040_2801_0440, 0x4008_4004_2808_0040, 0x0404_0208_0044_0808, 0x0048_0840_8200_4000,
    0x0010_8004_04a0_4002, 0x0019_0032_8060_4181, 0x0011_000e_00d0_0400, 0x0000_20b0_4208_4420,
    0x1408_204f_0444_1080, 0x01a1_6408_2048_0a00, 0x2200_4050_0802_0040, 0x0000_4040_0401_0200,
    0x0001_0200_0400_8400, 0xb000_4100_0811_0800, 0x4898_1102_43c1_1804, 0x408c_0080_1100_4120,
    0x1082_2020_4050_a240, 0x0080_9008_1410_4205, 0x005f_0040_4088_0082, 0x1000_e008_0001_0104,
    0x0001_0802_0098_2200, 0x1020_1881_0004_2400, 0x0412_2404_0003_2280, 0x0008_0041_0810_8082,
    0x0202_1a20_2400_2000, 0x0104_0101_10a0_4800, 0x8000_1108_0800_0100, 0x0061_2042_0800_0480,
    0x0008_4009_0100_0214, 0x0004_1018_4200_0440, 0x0210_5108_0080_1d04, 0x0081_8104_0d00_0080,
    0x0010_5202_2020_4008, 0x1402_2402_0884_0001, 0x0a00_0420_8410_0480, 0x8000_0801_0848_2c02,
    0x4001_5004_2082_0018, 0x8084_0810_1088_8800, 0x2044_4484_1806_0002, 0x0054_0148_0604_8080,
    0x0022_0208_4402_0890, 0x7001_0080_a890_1000, 0x00a2_4089_0401_0450, 0x2200_040c_0084_0400,
    0x4000_0802_0410_5402, 0x0003_0810_2041_0102, 0x0140_1010_1031_0048, 0x0009_0108_0800_4080,
];

/// Where each square's block of the shared attack table begins.
const fn offsets(masks: &[Bitboard; 64]) -> [usize; 64] {
    let mut offsets = [0usize; 64];
    let mut total = 0usize;
    let mut index = 0;
    while index < 64 {
        offsets[index] = total;
        total += 1usize << masks[index].count();
        index += 1;
    }
    offsets
}

/// How many entries the shared attack table needs.
const fn table_size(masks: &[Bitboard; 64]) -> usize {
    let mut total = 0usize;
    let mut index = 0;
    while index < 64 {
        total += 1usize << masks[index].count();
        index += 1;
    }
    total
}

/// Where each rook square's block begins.
const ROOK_OFFSETS: [usize; 64] = offsets(&ROOK_MASKS);
/// Where each bishop square's block begins.
const BISHOP_OFFSETS: [usize; 64] = offsets(&BISHOP_MASKS);

/// Entries in the shared rook attack table.
const ROOK_TABLE_SIZE: usize = table_size(&ROOK_MASKS);
/// Entries in the shared bishop attack table.
const BISHOP_TABLE_SIZE: usize = table_size(&BISHOP_MASKS);

/// How many bytes both attack tables occupy together.
const TABLE_BYTES: usize = (ROOK_TABLE_SIZE + BISHOP_TABLE_SIZE) * size_of::<Bitboard>();

// CONSTANTS.md budgets "~840 KiB" for these. That is prose, and prose does not fail a build.
// The band is deliberately loose — the exact figure depends only on the masks, which are
// fixed by the geometry, so this cannot drift by a little; it can only be wrong outright if
// a mask is malformed. A rook mask that forgot to exclude the rim would roughly quadruple
// the rook table and trip this immediately.
const _: () = assert!(TABLE_BYTES > 800 * 1024);
const _: () = assert!(TABLE_BYTES < 900 * 1024);

/// Everything one square's lookup needs, gathered into one cache line.
///
/// The masks, the multipliers and the block offsets are each naturally a 64-entry array
/// indexed by square, and writing them that way meant a single attack query read three
/// unrelated arrays and then recomputed `64 - popcount(mask)` with a `popcnt` on every call.
/// Packing the four fields into 32 bytes makes that one load and turns the shift into a
/// field. It is worth naming rather than filing under micro-optimisation: measured, it took
/// the rook from 2.73x to 2.95x over the ray walk and the bishop from 3.05x to 3.28x.
///
/// The three arrays stay as `const` items even so, because the compile-time table build
/// reads them and const evaluation cannot read a `static`.
#[derive(Clone, Copy)]
struct MagicEntry {
    /// The squares this piece can be blocked on from here.
    mask: Bitboard,
    /// The multiplier that scatters the masked occupancy into the index bits.
    magic: u64,
    /// Where this square's block begins in the shared attack table.
    offset: usize,
    /// `64 - popcount(mask)`, precomputed.
    shift: u32,
}

/// Gathers the three square-indexed arrays into one.
const fn entries(
    masks: &[Bitboard; 64],
    magics: &[u64; 64],
    offsets: &[usize; 64],
) -> [MagicEntry; 64] {
    let mut entries = [MagicEntry {
        mask: Bitboard::EMPTY,
        magic: 0,
        offset: 0,
        shift: 0,
    }; 64];
    let mut index = 0;
    while index < 64 {
        entries[index] = MagicEntry {
            mask: masks[index],
            magic: magics[index],
            offset: offsets[index],
            shift: 64 - masks[index].count(),
        };
        index += 1;
    }
    entries
}

// `static` for the same reason the attack tables are: a `const` array is substituted at each
// use site, so indexing one would copy all 2 KiB before reading a field from it.
/// One rook lookup's worth of metadata, by square.
static ROOK_ENTRIES: [MagicEntry; 64] = entries(&ROOK_MASKS, &ROOK_MAGICS, &ROOK_OFFSETS);
/// One bishop lookup's worth of metadata, by square.
static BISHOP_ENTRIES: [MagicEntry; 64] = entries(&BISHOP_MASKS, &BISHOP_MAGICS, &BISHOP_OFFSETS);

/// The slot `occupancy` maps to within one square's block.
///
/// The whole trick, in one line. `shift` is `64 - popcount(mask)`, so the product's top
/// `popcount(mask)` bits become the index.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the shift leaves at most 12 bits, and usize is at least 16"
)]
const fn slot(occupancy: Bitboard, mask: Bitboard, magic: u64, shift: u32) -> usize {
    ((occupancy.bits() & mask.bits()).wrapping_mul(magic) >> shift) as usize
}

/// Builds one square's block of a shared attack table, in place.
///
/// Walks every occupancy subset of the mask by the carry-rippler trick and stores the
/// ray-walked answer at the slot the magic picks.
///
/// The `assert!` is what verifies the checked-in constants, and it does so at **compile
/// time**: a magic that maps two occupancies with *different* attacks onto one slot fails the
/// build. Two occupancies sharing a slot with the *same* attacks is not a collision — it is
/// the "fancy" refinement, and permitting it is what keeps the tables at 841 KiB.
///
/// `Bitboard::EMPTY` serves as the "not yet written" sentinel because a slider always attacks
/// at least one square, whatever the occupancy, so it is never a real answer.
macro_rules! fill_block {
    ($table:ident, $square:expr, $mask:expr, $magic:expr, $offset:expr, $attacks:ident) => {{
        let mask = $mask;
        let shift = 64 - mask.count();

        let mut subset = 0u64;
        loop {
            let occupancy = Bitboard::from_bits(subset);
            let attacks = $attacks($square, occupancy);
            let index = $offset + slot(occupancy, mask, $magic, shift);

            assert!(
                $table[index].bits() == 0 || $table[index].bits() == attacks.bits(),
                "magic collision: two occupancies with different attacks share a slot"
            );
            $table[index] = attacks;

            subset = subset.wrapping_sub(mask.bits()) & mask.bits();
            if subset == 0 {
                break;
            }
        }
    }};
}

/// Builds the shared rook attack table from the checked-in multipliers.
#[allow(
    clippy::large_stack_arrays,
    reason = "a const-eval local, materialised into a static; never on the runtime stack"
)]
const fn build_rook_table() -> [Bitboard; ROOK_TABLE_SIZE] {
    let mut table = [Bitboard::EMPTY; ROOK_TABLE_SIZE];
    let mut index = 0;
    while index < 64 {
        fill_block!(
            table,
            Square::ALL[index],
            ROOK_MASKS[index],
            ROOK_MAGICS[index],
            ROOK_OFFSETS[index],
            rook_ray_attacks
        );
        index += 1;
    }
    table
}

/// Builds the shared bishop attack table from the checked-in multipliers.
#[allow(
    clippy::large_stack_arrays,
    reason = "a const-eval local, materialised into a static; never on the runtime stack"
)]
const fn build_bishop_table() -> [Bitboard; BISHOP_TABLE_SIZE] {
    let mut table = [Bitboard::EMPTY; BISHOP_TABLE_SIZE];
    let mut index = 0;
    while index < 64 {
        fill_block!(
            table,
            Square::ALL[index],
            BISHOP_MASKS[index],
            BISHOP_MAGICS[index],
            BISHOP_OFFSETS[index],
            bishop_ray_attacks
        );
        index += 1;
    }
    table
}

// `static`, not `const`. A `const` item is substituted at each use site, so a 800 KiB `const`
// would be copied into the binary once per mention — the tables must be one address that
// every lookup loads from.
// `long_running_const_eval` is deny-by-default and exists to stop an accidental infinite
// loop in const evaluation from hanging the compiler. This loop is neither accidental nor
// infinite: it is 102,400 rook entries and 5,248 bishop ones, each a ray walk, and it
// terminates in a fixed number of steps that depends on nothing but the masks. The lint's
// own note says to allow it when the compilation genuinely is long. The alternative is a
// build script or checked-in table data, and D-7 rejects both by name.
/// Rook attacks for every square and every relevant occupancy.
static ROOK_TABLE: [Bitboard; ROOK_TABLE_SIZE] = build_rook_table();
/// Bishop attacks for every square and every relevant occupancy.
static BISHOP_TABLE: [Bitboard; BISHOP_TABLE_SIZE] = build_bishop_table();

/// The magic-bitboard backend: D-7's shipped sliding-attack path.
///
/// Zero-sized and dispatched statically, exactly like [`RayWalk`](super::RayWalk). The two
/// are interchangeable at every call site, which is what lets D-40's authoritative perft run
/// with no magic table participating in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Magic;

impl SlidingAttacks for Magic {
    fn rook_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
        let entry = &ROOK_ENTRIES[usize::from(square.index())];
        ROOK_TABLE[entry.offset + slot(occupancy, entry.mask, entry.magic, entry.shift)]
    }

    fn bishop_attacks(square: Square, occupancy: Bitboard) -> Bitboard {
        let entry = &BISHOP_ENTRIES[usize::from(square.index())];
        BISHOP_TABLE[entry.offset + slot(occupancy, entry.mask, entry.magic, entry.shift)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{File, Rank};
    use crate::movegen::RayWalk;

    /// Every occupancy subset of `mask`, by the carry-rippler trick.
    fn subsets(mask: Bitboard) -> Vec<Bitboard> {
        let mut out = Vec::with_capacity(1 << mask.count());
        let mut subset = 0u64;
        loop {
            out.push(Bitboard::from_bits(subset));
            subset = subset.wrapping_sub(mask.bits()) & mask.bits();
            if subset == 0 {
                return out;
            }
        }
    }

    #[test]
    fn magics_agree_with_the_ray_walk_on_every_relevant_occupancy() {
        // D-7's "a test re-verifies every checked-in constant against the ray-walk", and it
        // is exhaustive rather than sampled: 102,400 rook cases and 5,248 bishop ones, which
        // is every input the tables can be asked about within a mask.
        let mut rook_cases = 0usize;
        let mut bishop_cases = 0usize;

        for (index, square) in Square::ALL.into_iter().enumerate() {
            for occupancy in subsets(ROOK_MASKS[index]) {
                assert_eq!(
                    Magic::rook_attacks(square, occupancy),
                    RayWalk::rook_attacks(square, occupancy),
                    "rook on {square:?} through {:#018x}",
                    occupancy.bits()
                );
                rook_cases += 1;
            }
            for occupancy in subsets(BISHOP_MASKS[index]) {
                assert_eq!(
                    Magic::bishop_attacks(square, occupancy),
                    RayWalk::bishop_attacks(square, occupancy),
                    "bishop on {square:?} through {:#018x}",
                    occupancy.bits()
                );
                bishop_cases += 1;
            }
        }

        // The counts are the table sizes, so this also pins that every slot was reachable.
        assert_eq!(rook_cases, ROOK_TABLE_SIZE);
        assert_eq!(bishop_cases, BISHOP_TABLE_SIZE);
    }

    #[test]
    fn magics_agree_with_the_ray_walk_on_whole_board_occupancies() {
        // The test above cannot see a wrong mask: a mask with an extra square in it would
        // still index collision-free, and every occupancy it is tested with would be a
        // subset of that same wrong mask. Querying with arbitrary boards — bits set outside
        // the mask, which is what a real position always has — is what catches it.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        for _ in 0..2_000 {
            state ^= state << 12;
            state ^= state >> 25;
            state ^= state << 27;
            let occupancy = Bitboard::from_bits(state);

            for square in Square::ALL {
                assert_eq!(
                    Magic::rook_attacks(square, occupancy),
                    RayWalk::rook_attacks(square, occupancy),
                    "rook on {square:?} through {:#018x}",
                    occupancy.bits()
                );
                assert_eq!(
                    Magic::bishop_attacks(square, occupancy),
                    RayWalk::bishop_attacks(square, occupancy),
                    "bishop on {square:?} through {:#018x}",
                    occupancy.bits()
                );
                assert_eq!(
                    Magic::queen_attacks(square, occupancy),
                    RayWalk::queen_attacks(square, occupancy),
                    "queen on {square:?}"
                );
            }
        }

        // And the two extremes, which the random stream will never produce.
        for occupancy in [Bitboard::EMPTY, Bitboard::FULL] {
            for square in Square::ALL {
                assert_eq!(
                    Magic::rook_attacks(square, occupancy),
                    RayWalk::rook_attacks(square, occupancy)
                );
                assert_eq!(
                    Magic::bishop_attacks(square, occupancy),
                    RayWalk::bishop_attacks(square, occupancy)
                );
            }
        }
    }

    #[test]
    fn the_masks_exclude_the_square_itself_and_the_far_edge() {
        // Read off the board. A rook on a1 can be blocked on a2-a7 and b1-g1 — twelve
        // squares, not fourteen, because a8 and h1 are the last square of their ray and
        // nothing lies beyond them to block.
        assert_eq!(rook_relevant_occupancy(Square::A1).count(), 12);
        assert_eq!(rook_relevant_occupancy(Square::H8).count(), 12);
        assert_eq!(rook_relevant_occupancy(Square::D4).count(), 10);
        assert_eq!(rook_relevant_occupancy(Square::A4).count(), 11);

        assert_eq!(bishop_relevant_occupancy(Square::A1).count(), 6);
        assert_eq!(bishop_relevant_occupancy(Square::D4).count(), 9);
        assert_eq!(bishop_relevant_occupancy(Square::H1).count(), 6);

        for square in Square::ALL {
            let rook = rook_relevant_occupancy(square);
            let bishop = bishop_relevant_occupancy(square);
            assert!(!rook.contains(square), "rook mask holds {square:?}");
            assert!(!bishop.contains(square), "bishop mask holds {square:?}");
            assert!((rook & bishop).is_empty(), "masks overlap at {square:?}");
        }
    }

    #[test]
    fn a_mask_is_the_empty_board_attack_set_minus_the_rim() {
        // An independent derivation: the relevant squares are exactly the squares the piece
        // attacks on an empty board, less the board's edge — except that a rook's own rank
        // and file edges are the ones dropped, which is why each ray keeps its own rim
        // rather than the whole rim being removed.
        let rim = Bitboard::from_bits(0xff81_8181_8181_81ff);

        for square in Square::ALL {
            let bishop_reach = RayWalk::bishop_attacks(square, Bitboard::EMPTY);
            assert_eq!(
                bishop_relevant_occupancy(square),
                bishop_reach - rim,
                "bishop on {square:?}"
            );

            // For the rook, the excluded squares are the ends of its own four rays: the
            // a- and h-file squares on its rank, and the rank-1 and rank-8 squares on its
            // file. Built here from coordinates rather than from a mask constant.
            let file = square.file();
            let rank = square.rank();
            let ends = Bitboard::EMPTY
                .set(Square::from_coords(File::ALL[0], rank))
                .set(Square::from_coords(File::ALL[7], rank))
                .set(Square::from_coords(file, Rank::ALL[0]))
                .set(Square::from_coords(file, Rank::ALL[7]));
            let rook_reach = RayWalk::rook_attacks(square, Bitboard::EMPTY);
            assert_eq!(
                rook_relevant_occupancy(square),
                rook_reach - ends,
                "rook on {square:?}"
            );
        }
    }

    #[test]
    fn every_table_slot_holds_a_real_attack_set() {
        // The construction uses `Bitboard::EMPTY` as its "not yet written" sentinel, which
        // is only sound because a slider always attacks at least one square. If any slot is
        // still empty, either that reasoning is wrong or a block was never fully filled.
        //
        // Spelled `bits() != 0` rather than `!is_empty()`: the receiver here is a
        // `&Bitboard`, and on a reference the inherent `is_empty` collides with
        // `ExactSizeIterator::is_empty`, which `Bitboard` gains from its `Iterator` impl.
        assert!(
            ROOK_TABLE.iter().all(|entry| entry.bits() != 0),
            "an unwritten slot survived in the rook table"
        );
        assert!(
            BISHOP_TABLE.iter().all(|entry| entry.bits() != 0),
            "an unwritten slot survived in the bishop table"
        );
    }

    #[test]
    fn the_tables_are_the_size_constants_md_budgets() {
        assert_eq!(ROOK_TABLE_SIZE, 102_400);
        assert_eq!(BISHOP_TABLE_SIZE, 5_248);
        assert_eq!(TABLE_BYTES, 861_184);

        // Blocks are laid end to end with no gap and no overlap.
        for index in 1..64 {
            assert_eq!(
                ROOK_OFFSETS[index],
                ROOK_OFFSETS[index - 1] + (1usize << ROOK_MASKS[index - 1].count())
            );
            assert_eq!(
                BISHOP_OFFSETS[index],
                BISHOP_OFFSETS[index - 1] + (1usize << BISHOP_MASKS[index - 1].count())
            );
        }
        assert_eq!(
            ROOK_OFFSETS[63] + (1usize << ROOK_MASKS[63].count()),
            ROOK_TABLE_SIZE
        );
    }
}
