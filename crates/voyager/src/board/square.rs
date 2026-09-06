//! Board coordinates: files, ranks, and the 64 squares.

/// A board file, `a` through `h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct File(u8);

/// A board rank, `1` through `8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rank(u8);

/// A square index in `0..64`, ordered a1, b1, ... h8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Square(u8);

/// Builds the `File::ALL` table.
const fn all_files() -> [File; 8] {
    let mut files = [File(0); 8];
    let mut index = 0u8;
    while index < 8 {
        files[index as usize] = File(index);
        index += 1;
    }
    files
}

/// Builds the `Rank::ALL` table.
const fn all_ranks() -> [Rank; 8] {
    let mut ranks = [Rank(0); 8];
    let mut index = 0u8;
    while index < 8 {
        ranks[index as usize] = Rank(index);
        index += 1;
    }
    ranks
}

/// Builds the `Square::ALL` table.
const fn all_squares() -> [Square; 64] {
    let mut squares = [Square(0); 64];
    let mut index = 0u8;
    while index < 64 {
        squares[index as usize] = Square(index);
        index += 1;
    }
    squares
}

impl File {
    /// Every file, `a` through `h`, in index order.
    pub const ALL: [Self; 8] = all_files();

    /// Creates a file from an index in `0..8`, or `None` if out of range.
    #[must_use]
    pub const fn new(index: u8) -> Option<Self> {
        if index < 8 { Some(Self(index)) } else { None }
    }

    /// The file's index in `0..8`.
    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }
}

impl Rank {
    /// Every rank, `1` through `8`, in index order.
    pub const ALL: [Self; 8] = all_ranks();

    /// Creates a rank from an index in `0..8`, or `None` if out of range.
    #[must_use]
    pub const fn new(index: u8) -> Option<Self> {
        if index < 8 { Some(Self(index)) } else { None }
    }

    /// The rank's index in `0..8`.
    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }
}

/// Names every square as an associated constant, `A1` through `H8`.
///
/// `Square::ALL[usize::from(4)]` for e1 is unreviewable in exactly the way D-8 says a
/// bare northward shift is, and it is the spelling `position.rs` reached for four
/// times. (Spelled out rather than written as the shift itself: INVARIANT 7's grep
/// does not read comments, and it is a better gate for staying that simple.) The
/// macro exists because writing sixty-four `pub const` lines by hand invites a
/// transcription error in the one place where a transcription error is invisible.
macro_rules! named_squares {
    ($($name:ident = $index:expr),+ $(,)?) => {
        impl Square {
            $(
                #[doc = concat!("The square at index ", stringify!($index), ".")]
                pub const $name: Self = Self($index);
            )+

            /// Every named constant paired with its index, for the test that checks
            /// the names against [`Square::from_coords`].
            #[cfg(test)]
            const NAMED: [(&'static str, Self, u8); 64] =
                [$((stringify!($name), Self::$name, $index)),+];
        }
    };
}

named_squares! {
    A1 =  0, B1 =  1, C1 =  2, D1 =  3, E1 =  4, F1 =  5, G1 =  6, H1 =  7,
    A2 =  8, B2 =  9, C2 = 10, D2 = 11, E2 = 12, F2 = 13, G2 = 14, H2 = 15,
    A3 = 16, B3 = 17, C3 = 18, D3 = 19, E3 = 20, F3 = 21, G3 = 22, H3 = 23,
    A4 = 24, B4 = 25, C4 = 26, D4 = 27, E4 = 28, F4 = 29, G4 = 30, H4 = 31,
    A5 = 32, B5 = 33, C5 = 34, D5 = 35, E5 = 36, F5 = 37, G5 = 38, H5 = 39,
    A6 = 40, B6 = 41, C6 = 42, D6 = 43, E6 = 44, F6 = 45, G6 = 46, H6 = 47,
    A7 = 48, B7 = 49, C7 = 50, D7 = 51, E7 = 52, F7 = 53, G7 = 54, H7 = 55,
    A8 = 56, B8 = 57, C8 = 58, D8 = 59, E8 = 60, F8 = 61, G8 = 62, H8 = 63,
}

impl Square {
    /// Every square, a1 through h8, in index order.
    pub const ALL: [Self; 64] = all_squares();

    /// Creates a square from an index in `0..64`, or `None` if out of range.
    #[must_use]
    pub const fn new(index: u8) -> Option<Self> {
        if index < 64 { Some(Self(index)) } else { None }
    }

    /// Creates a square from the low six bits of `bits`, discarding the rest.
    ///
    /// Total and panic-free, which is the whole point. D-13 packs `from` and `to`
    /// into 6-bit fields that are valid squares by construction, and INVARIANT 1's
    /// `forbid(unsafe_code)` leaves no way to assert that to the compiler. Without
    /// this the decode path fills with `.expect()` — banned outside `#[cfg(test)]` —
    /// or with `Square::ALL[usize::from(i)]`, which panics on a bug rather than
    /// containing it.
    ///
    /// Use [`Square::new`] wherever the input is genuinely untrusted, such as a
    /// parsed protocol token: there, an out-of-range value is a real error and
    /// masking it silently would hide it.
    #[must_use]
    pub(crate) const fn from_u6(bits: u8) -> Self {
        Self(bits & 63)
    }

    /// The square mirrored across the board's horizontal midline: a1 becomes a8.
    ///
    /// The file is unchanged and the rank becomes `7 - rank`, which under D-8's LERF
    /// mapping is one XOR. It earns its place three times over — colour-mirrored
    /// tables, D-28's `Position::mirror` and pawn direction handling — and is free
    /// now against a retrofit across every call site at S5.2.
    #[must_use]
    pub const fn flip_rank(self) -> Self {
        // The rank occupies bits 3..6 under LERF, so flipping it is one XOR against a
        // full rank field. Written in binary because it is a bit pattern, not the
        // number fifty-six.
        Self(self.0 ^ 0b11_1000)
    }

    /// Creates a square from its file and rank.
    #[must_use]
    pub const fn from_coords(file: File, rank: Rank) -> Self {
        Self(rank.0 * 8 + file.0)
    }

    /// The square's index in `0..64`.
    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }

    /// The square's file.
    #[must_use]
    pub const fn file(self) -> File {
        File(self.0 % 8)
    }

    /// The square's rank.
    #[must_use]
    pub const fn rank(self) -> Rank {
        Rank(self.0 / 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coords_round_trip() {
        for index in 0..64 {
            let square = Square::new(index).unwrap();
            assert_eq!(Square::from_coords(square.file(), square.rank()), square);
        }
    }

    #[test]
    fn rejects_out_of_range() {
        assert!(Square::new(64).is_none());
        assert!(File::new(8).is_none());
        assert!(Rank::new(8).is_none());
    }

    #[test]
    fn named_constants_agree_with_their_coordinates() {
        // Checks the names against `from_coords`, not against their own indices —
        // otherwise the table would only be asserting that `E4 = 28` says `28`.
        for (name, square, index) in Square::NAMED {
            let file = File::new(name.as_bytes()[0] - b'A').unwrap();
            let rank = Rank::new(name.as_bytes()[1] - b'1').unwrap();

            assert_eq!(square, Square::from_coords(file, rank), "{name}");
            assert_eq!(square.index(), index, "{name}");
        }
    }

    #[test]
    fn named_constants_cover_every_square_exactly_once() {
        let mut seen = [false; 64];
        for (name, square, _) in Square::NAMED {
            let slot = &mut seen[usize::from(square.index())];
            assert!(!*slot, "{name} duplicates an earlier index");
            *slot = true;
        }
        assert!(seen.into_iter().all(|hit| hit));
    }

    #[test]
    fn from_u6_is_total() {
        for bits in 0..=u8::MAX {
            assert_eq!(Square::from_u6(bits).index(), bits & 63);
        }
    }

    #[test]
    fn flip_rank_is_an_involution_that_keeps_the_file() {
        for square in Square::ALL {
            let flipped = square.flip_rank();
            assert_eq!(flipped.flip_rank(), square);
            assert_eq!(flipped.file(), square.file());
            assert_eq!(flipped.rank().index(), 7 - square.rank().index());
        }
    }

    #[test]
    fn flip_rank_maps_the_home_ranks_onto_each_other() {
        let pairs = [
            (Square::A1, Square::A8),
            (Square::E1, Square::E8),
            (Square::H1, Square::H8),
            (Square::D4, Square::D5),
        ];
        for (from, to) in pairs {
            assert_eq!(from.flip_rank(), to);
            assert_eq!(to.flip_rank(), from);
        }
    }

    #[test]
    fn all_tables_are_in_index_order() {
        for (index, square) in Square::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(square.index()), index);
        }
        for (index, file) in File::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(file.index()), index);
        }
        for (index, rank) in Rank::ALL.into_iter().enumerate() {
            assert_eq!(usize::from(rank.index()), index);
        }
    }
}
