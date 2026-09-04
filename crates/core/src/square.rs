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

impl Square {
    /// Every square, a1 through h8, in index order.
    pub const ALL: [Self; 64] = all_squares();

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
