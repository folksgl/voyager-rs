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

impl File {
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

impl Square {
    /// Creates a square from an index in `0..64`, or `None` if out of range.
    #[must_use]
    pub const fn new(index: u8) -> Option<Self> {
        if index < 64 { Some(Self(index)) } else { None }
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
}
