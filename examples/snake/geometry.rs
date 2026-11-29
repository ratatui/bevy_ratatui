//! Board geometry and movement directions.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    /// Whether the two directions are opposite.
    pub fn is_opposite(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Up, Self::Down)
                | (Self::Down, Self::Up)
                | (Self::Left, Self::Right)
                | (Self::Right, Self::Left)
        )
    }
}

/// Logical board dimensions in snake cells.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Board {
    width: i16,

    height: i16,
}

impl Board {
    /// Panics when either dimension is not positive; see [`Self::try_new`].
    pub fn new(width: i16, height: i16) -> Self {
        Self::try_new(width, height).expect("board dimensions must be positive")
    }

    pub fn try_new(width: i16, height: i16) -> Option<Self> {
        (width > 0 && height > 0).then_some(Self { width, height })
    }

    pub fn width(self) -> i16 {
        self.width
    }

    pub fn height(self) -> i16 {
        self.height
    }

    pub fn contains(self, point: Point) -> bool {
        point.x >= 0 && point.y >= 0 && point.x < self.width && point.y < self.height
    }
}

/// A board cell; `y` increases downward.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Point {
    pub x: i16,
    pub y: i16,
}

impl Point {
    pub fn new(x: i16, y: i16) -> Self {
        Self { x, y }
    }

    pub fn offset(self, direction: Direction) -> Self {
        match direction {
            Direction::Up => Self::new(self.x, self.y - 1),
            Direction::Down => Self::new(self.x, self.y + 1),
            Direction::Left => Self::new(self.x - 1, self.y),
            Direction::Right => Self::new(self.x + 1, self.y),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_constructor_rejects_non_positive_dimensions() {
        assert_eq!(Board::try_new(0, 20), None);
        assert_eq!(Board::try_new(20, 0), None);
        assert_eq!(Board::try_new(-1, 20), None);
    }
}
