//! The snake: its segments, direction, queued turns and latest movement.

use std::collections::VecDeque;

use crate::geometry::{Board, Direction, Point};

pub const STARTING_LENGTH: usize = 4;

/// Queued turns kept between steps: two preserve a quick corner such as `Up, Left`.
const MAX_QUEUED_TURNS: usize = 2;

/// Segments are ordered from head to tail. At most one queued turn is applied per step.
#[derive(Debug)]
pub struct Snake {
    segments: VecDeque<Point>,

    movement: MovementSnapshot,

    direction: Direction,

    queued_turns: VecDeque<Direction>,
}

/// The endpoints before the latest step, for interpolation. `previous_tail` is `None` when the
/// snake grew, as the tail did not move.
#[derive(Clone, Copy, Debug)]
pub struct MovementSnapshot {
    previous_head: Point,

    previous_tail: Option<Point>,
}

impl MovementSnapshot {
    pub fn previous_head(self) -> Point {
        self.previous_head
    }

    pub fn previous_tail(self) -> Option<Point> {
        self.previous_tail
    }
}

impl Snake {
    /// Whether `board` can contain the initial horizontal snake.
    pub fn can_start_on(board: Board) -> bool {
        let head_x = board.width() / 2;
        head_x >= STARTING_LENGTH as i16 - 1
    }

    /// Creates a right-facing snake centered on `board`. Panics unless [`Self::can_start_on`].
    pub fn new(board: Board) -> Self {
        assert!(
            Self::can_start_on(board),
            "board must fit the starting snake"
        );
        let head = Point::new(board.width() / 2, board.height() / 2);
        let segments = (0..STARTING_LENGTH as i16)
            .map(|offset| Point::new(head.x - offset, head.y))
            .collect::<VecDeque<_>>();
        let tail = segments.back().copied();

        Self {
            movement: MovementSnapshot {
                previous_head: head,
                previous_tail: tail,
            },
            segments,
            direction: Direction::Right,
            queued_turns: VecDeque::new(),
        }
    }

    /// Queues a turn that does not reverse the newest queued one: `Right, Up, Left` is accepted,
    /// `Right, Up, Down` is not.
    pub fn queue_turn(&mut self, direction: Direction) -> bool {
        if self.queued_turns.len() >= MAX_QUEUED_TURNS {
            return false;
        }

        let previous_direction = self.queued_turns.back().copied().unwrap_or(self.direction);
        if direction == previous_direction || direction.is_opposite(previous_direction) {
            return false;
        }

        self.queued_turns.push_back(direction);
        true
    }

    pub fn apply_next_turn(&mut self) {
        if let Some(direction) = self.queued_turns.pop_front() {
            self.direction = direction;
        }
    }

    pub fn next_head(&self) -> Point {
        self.head().offset(self.direction)
    }

    /// Moves to `next_head`, keeping the tail when growing.
    pub fn advance(&mut self, next_head: Point, grows: bool) {
        let previous_head = self.head();
        let previous_tail = if !grows && self.segments.len() > 1 {
            self.segments.back().copied()
        } else {
            None
        };
        self.movement = MovementSnapshot {
            previous_head,
            previous_tail,
        };

        self.segments.push_front(next_head);
        if !grows {
            self.segments.pop_back();
        }
    }

    /// Whether `point` hits body that survives the move. The tail cell is free unless growing.
    pub fn would_collide(&self, point: Point, grows: bool) -> bool {
        let collidable_segments = if grows {
            self.segments.len()
        } else {
            self.segments.len().saturating_sub(1)
        };

        self.segments
            .iter()
            .take(collidable_segments)
            .any(|segment| *segment == point)
    }

    pub fn segments(&self) -> &VecDeque<Point> {
        &self.segments
    }

    pub fn movement(&self) -> MovementSnapshot {
        self.movement
    }

    pub fn head(&self) -> Point {
        self.segments
            .front()
            .copied()
            .expect("snake always has a head")
    }

    pub fn direction(&self) -> Direction {
        self.direction
    }

    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    pub fn contains(&self, point: Point) -> bool {
        self.segments.iter().any(|segment| *segment == point)
    }

    pub fn has_queued_turn(&self) -> bool {
        !self.queued_turns.is_empty()
    }
}

#[cfg(test)]
impl Snake {
    pub fn replace_segments_for_test(&mut self, segments: VecDeque<Point>, direction: Direction) {
        let previous_head = segments
            .front()
            .copied()
            .expect("test snake must have a head");
        let previous_tail = if segments.len() > 1 {
            segments.back().copied()
        } else {
            None
        };
        self.movement = MovementSnapshot {
            previous_head,
            previous_tail,
        };
        self.segments = segments;
        self.direction = direction;
        self.queued_turns.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_snake_is_contiguous_and_inside_the_board() {
        let board = Board::new(24, 20);
        let snake = Snake::new(board);

        assert_eq!(snake.segment_count(), STARTING_LENGTH);
        assert!(snake.segments().iter().all(|point| board.contains(*point)));
        assert!(
            snake
                .segments()
                .iter()
                .zip(snake.segments().iter().skip(1))
                .all(|(left, right)| left.x == right.x + 1 && left.y == right.y)
        );
    }

    #[test]
    fn starting_snake_requires_enough_space_left_of_center() {
        assert!(!Snake::can_start_on(Board::new(5, 20)));
        assert!(Snake::can_start_on(Board::new(6, 20)));
    }

    #[test]
    fn queued_turns_are_applied_one_step_at_a_time() {
        let mut snake = Snake::new(Board::new(24, 20));
        assert!(snake.queue_turn(Direction::Up));
        assert!(snake.queue_turn(Direction::Left));

        snake.apply_next_turn();
        let first_head = snake.next_head();
        snake.advance(first_head, false);
        assert_eq!(snake.direction(), Direction::Up);

        snake.apply_next_turn();
        let second_head = snake.next_head();
        snake.advance(second_head, false);
        assert_eq!(snake.direction(), Direction::Left);
    }

    #[test]
    fn ordinary_movement_records_both_previous_endpoints() {
        let mut snake = Snake::new(Board::new(24, 20));
        let previous_head = snake.head();
        let previous_tail = snake.segments().back().copied();

        snake.advance(snake.next_head(), false);

        assert_eq!(snake.movement().previous_head(), previous_head);
        assert_eq!(snake.movement().previous_tail(), previous_tail);
    }

    #[test]
    fn growth_records_that_the_tail_did_not_move() {
        let mut snake = Snake::new(Board::new(24, 20));

        snake.advance(snake.next_head(), true);

        assert_eq!(snake.movement().previous_tail(), None);
    }

    #[test]
    fn queue_rejects_duplicates_reversals_and_excess_turns() {
        let mut snake = Snake::new(Board::new(24, 20));

        assert!(!snake.queue_turn(Direction::Right));
        assert!(!snake.queue_turn(Direction::Left));
        assert!(snake.queue_turn(Direction::Up));
        assert!(!snake.queue_turn(Direction::Down));
        assert!(snake.queue_turn(Direction::Left));
        assert!(!snake.queue_turn(Direction::Down));
    }
}
