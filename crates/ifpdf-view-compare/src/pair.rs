//! Which ink of the first file is compared with which of the second.

/// Two inks compared with each other, by their places in the lists of the two files (`Sheet::inks`); without one, the
/// other is compared with an empty plate. The caller gives the pairs: nothing here tells which inks are the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    first: Option<usize>,
    second: Option<usize>,
}

impl Pair {
    /// The pair of these places; none where neither is given.
    pub fn new(first: Option<usize>, second: Option<usize>) -> Option<Self> {
        (first.is_some() || second.is_some()).then_some(Self { first, second })
    }

    /// The place of the ink in the first file's list.
    pub fn first(&self) -> Option<usize> {
        self.first
    }

    /// The place of the ink in the second file's list.
    pub fn second(&self) -> Option<usize> {
        self.second
    }
}
