//! Draws the snake: stable middle segments, and a head and tail drawn partway between cells.

use ratatui::{buffer::Buffer, layout::Rect, style::Color};

use crate::{
    geometry::Point,
    snake::Snake,
    terminal_cells::{
        BODY_COLOR, HEAD_COLOR, TERMINAL_COLUMNS_PER_CELL, Underlay, render_bottom_fraction,
        render_full_cell, render_left_fraction, render_right_fraction, render_snake_cell,
        render_top_fraction, render_underlay_cell,
    },
};

/// Middle segments stay on whole cells, as rounding each through a corner makes turns shimmer.
/// On growth the tail did not move, so it is drawn as a stable cell too.
pub fn render_snake(snake: &Snake, movement_progress: f32, board: Rect, buf: &mut Buffer) {
    let movement = snake.movement();
    let segments = snake.segments();
    let previous_tail = movement.previous_tail();
    let smooth_tail = previous_tail.is_some();
    let tail_index = segments.len().saturating_sub(1);

    for (index, segment) in segments.iter().enumerate().rev() {
        if index == 0 || smooth_tail && index == tail_index {
            continue;
        }

        render_snake_cell(buf, board.x, board.y, BODY_COLOR, *segment);
    }

    if let Some(previous) = previous_tail {
        let current_tail = segments.back().copied();
        if let Some(current) = current_tail {
            render_moving_snake_tail(buf, board.x, board.y, previous, current, movement_progress);
        }
    }

    if let Some(head) = segments.front().copied() {
        let previous = movement.previous_head();
        render_moving_snake_head(buf, board.x, board.y, previous, head, movement_progress);
    }
}

fn render_moving_snake_head(
    buf: &mut Buffer,
    board_x: u16,
    board_y: u16,
    previous: Point,
    current: Point,
    progress: f32,
) {
    let motion = EndMotion::head(previous, current, progress);
    render_moving_segment(buf, board_x, board_y, motion);
}

/// The tail's old cell reveals the board; its current cell keeps a body underlay.
fn render_moving_snake_tail(
    buf: &mut Buffer,
    board_x: u16,
    board_y: u16,
    previous: Point,
    current: Point,
    progress: f32,
) {
    let motion = EndMotion::tail(previous, current, progress);
    render_moving_segment(buf, board_x, board_y, motion);
}

/// One end of the snake moving between two cells, with what lies under each.
#[derive(Clone, Copy, Debug)]
struct EndMotion {
    previous: Point,
    current: Point,
    progress: f32,
    color: Color,
    previous_underlay: Underlay,
    current_underlay: Underlay,
}

impl EndMotion {
    fn head(previous: Point, current: Point, progress: f32) -> Self {
        Self {
            previous,
            current,
            progress: progress.clamp(0.0, 1.0),
            color: HEAD_COLOR,
            previous_underlay: Underlay::Body,
            current_underlay: Underlay::board(current),
        }
    }

    fn tail(previous: Point, current: Point, progress: f32) -> Self {
        Self {
            previous,
            current,
            progress: progress.clamp(0.0, 1.0),
            color: BODY_COLOR,
            previous_underlay: Underlay::board(previous),
            current_underlay: Underlay::Body,
        }
    }
}

/// How much of one terminal cell a moving segment covers, in eighths, along the movement axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coverage {
    Full,
    Leading(u8),
    Trailing(u8),
}

impl Coverage {
    fn for_span(start: f32, end: f32, cell_start: f32) -> Self {
        let cell_end = cell_start + 1.0;
        let covered_start = start.max(cell_start);
        let covered_end = end.min(cell_end);

        let covers_whole_cell =
            covered_start <= cell_start + f32::EPSILON && covered_end >= cell_end - f32::EPSILON;
        if covers_whole_cell {
            return Self::Full;
        }

        let amount = eighths(covered_end - covered_start);
        if covered_start <= cell_start + f32::EPSILON {
            Self::Leading(amount)
        } else {
            Self::Trailing(amount)
        }
    }
}

/// The terminal cells touched by a span.
fn covered_cells(start: f32, end: f32) -> std::ops::RangeInclusive<i16> {
    let start = start.floor() as i16;
    let end = (end.ceil() as i16 - 1).max(start);
    start..=end
}

fn cell_overlaps(cell_start: f32, span_start: f32, span_end: f32) -> bool {
    let cell_end = cell_start + 1.0;
    cell_start < span_end && cell_end > span_start
}

/// Rounds coverage to eighth blocks.
fn eighths(amount: f32) -> u8 {
    (amount.clamp(0.0, 1.0) * 8.0).round() as u8
}

/// Draws one moving end. Points that are not adjacent fall back to one stable cell.
fn render_moving_segment(buf: &mut Buffer, board_x: u16, board_y: u16, motion: EndMotion) {
    render_moving_underlays(buf, board_x, board_y, motion);

    match (
        motion.current.x - motion.previous.x,
        motion.current.y - motion.previous.y,
    ) {
        (-1 | 1, 0) => render_horizontal_segment(buf, board_x, board_y, motion),
        (0, -1 | 1) => render_vertical_segment(buf, board_x, board_y, motion),
        _ => render_snake_cell(buf, board_x, board_y, motion.color, motion.current),
    }
}

/// Repaints both cells' underlays, so no glyph of a wider previous fraction survives the diff.
fn render_moving_underlays(buf: &mut Buffer, board_x: u16, board_y: u16, motion: EndMotion) {
    render_underlay_cell(
        buf,
        board_x,
        board_y,
        motion.previous,
        motion.previous_underlay,
    );
    render_underlay_cell(
        buf,
        board_x,
        board_y,
        motion.current,
        motion.current_underlay,
    );
}

fn render_horizontal_segment(buf: &mut Buffer, board_x: u16, board_y: u16, motion: EndMotion) {
    let cell_width = f32::from(TERMINAL_COLUMNS_PER_CELL);
    let previous_left = motion.previous.x as f32 * cell_width;
    let current_left = motion.current.x as f32 * cell_width;
    let left = previous_left + (current_left - previous_left) * motion.progress;
    let right = left + cell_width;
    let previous_right = previous_left + cell_width;
    let terminal_y = board_y + motion.previous.y.max(0) as u16;

    for column in covered_cells(left, right) {
        let coverage = Coverage::for_span(left, right, column as f32);
        let underlay = if cell_overlaps(column as f32, previous_left, previous_right) {
            motion.previous_underlay
        } else {
            motion.current_underlay
        };
        let terminal_x = board_x + column.max(0) as u16;
        render_horizontal_coverage(
            buf,
            terminal_x,
            terminal_y,
            coverage,
            motion.color,
            underlay,
        );
    }
}

fn render_vertical_segment(buf: &mut Buffer, board_x: u16, board_y: u16, motion: EndMotion) {
    let previous_top = motion.previous.y as f32;
    let current_top = motion.current.y as f32;
    let top = previous_top + (current_top - previous_top) * motion.progress;
    let bottom = top + 1.0;
    let previous_bottom = previous_top + 1.0;
    let terminal_x = board_x + motion.previous.x.max(0) as u16 * TERMINAL_COLUMNS_PER_CELL;

    for row in covered_cells(top, bottom) {
        let coverage = Coverage::for_span(top, bottom, row as f32);
        let underlay = if cell_overlaps(row as f32, previous_top, previous_bottom) {
            motion.previous_underlay
        } else {
            motion.current_underlay
        };
        let terminal_y = board_y + row.max(0) as u16;
        for column in terminal_x..terminal_x + TERMINAL_COLUMNS_PER_CELL {
            render_vertical_coverage(buf, column, terminal_y, coverage, motion.color, underlay);
        }
    }
}

fn render_horizontal_coverage(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    coverage: Coverage,
    color: Color,
    underlay: Underlay,
) {
    match coverage {
        Coverage::Full => render_full_cell(buf, x, y, color),
        Coverage::Leading(amount) => render_left_fraction(buf, x, y, amount, color, underlay),
        Coverage::Trailing(amount) => render_right_fraction(buf, x, y, amount, color, underlay),
    }
}

fn render_vertical_coverage(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    coverage: Coverage,
    color: Color,
    underlay: Underlay,
) {
    match coverage {
        Coverage::Full => render_full_cell(buf, x, y, color),
        Coverage::Leading(amount) => render_top_fraction(buf, x, y, amount, color, underlay),
        Coverage::Trailing(amount) => {
            render_bottom_fraction(buf, x, y, amount, color, underlay);
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::buffer::Buffer;

    use super::{render_moving_snake_head, render_moving_snake_tail, render_snake};
    use crate::{
        geometry::{Board, Direction, Point},
        snake::Snake,
        terminal_cells::{BOARD_BACKGROUND, BOARD_BACKGROUND_ALT, BODY_COLOR, HEAD_COLOR},
    };

    #[test]
    fn coverage_tracks_leading_full_and_trailing_cells() {
        assert_eq!(
            super::Coverage::for_span(0.25, 2.25, 0.0),
            super::Coverage::Trailing(6)
        );
        assert_eq!(
            super::Coverage::for_span(0.25, 2.25, 1.0),
            super::Coverage::Full
        );
        assert_eq!(
            super::Coverage::for_span(0.25, 2.25, 2.0),
            super::Coverage::Leading(2)
        );
    }

    #[test]
    fn fractions_round_to_terminal_block_steps() {
        assert_eq!(super::eighths(0.0), 0);
        assert_eq!(super::eighths(0.125), 1);
        assert_eq!(super::eighths(0.5), 4);
        assert_eq!(super::eighths(1.0), 8);
    }

    #[test]
    fn moving_tail_paints_the_whole_current_tail_underlay() {
        let mut buffer = Buffer::empty(ratatui::layout::Rect::new(0, 0, 4, 1));

        render_moving_snake_tail(&mut buffer, 0, 0, Point::new(0, 0), Point::new(1, 0), 0.25);

        assert_ne!(buffer[(3, 0)].symbol(), " ");
        assert_eq!(buffer[(3, 0)].style().fg, Some(BODY_COLOR));
    }

    #[test]
    fn moving_head_reveals_body_without_a_different_colored_gap() {
        let mut buffer = Buffer::empty(ratatui::layout::Rect::new(0, 0, 4, 1));

        render_moving_snake_head(&mut buffer, 0, 0, Point::new(0, 0), Point::new(1, 0), 0.25);

        assert_ne!(buffer[(0, 0)].symbol(), " ");
        assert_eq!(buffer[(0, 0)].style().fg, Some(BODY_COLOR));
        assert_eq!(buffer[(0, 0)].style().bg, Some(HEAD_COLOR));
        assert_eq!(buffer[(1, 0)].style().fg, Some(HEAD_COLOR));
    }

    #[test]
    fn moving_tail_reveals_the_previous_cell_board_background() {
        let mut buffer = Buffer::empty(ratatui::layout::Rect::new(0, 0, 4, 1));

        render_moving_snake_tail(&mut buffer, 0, 0, Point::new(1, 0), Point::new(0, 0), 0.25);

        assert_eq!(buffer[(3, 0)].style().bg, Some(BOARD_BACKGROUND_ALT));
    }

    #[test]
    fn vertical_tail_uses_partial_height_blocks() {
        let mut buffer = Buffer::empty(ratatui::layout::Rect::new(0, 0, 2, 2));

        render_moving_snake_tail(&mut buffer, 0, 0, Point::new(0, 0), Point::new(0, 1), 0.25);

        assert_ne!(buffer[(0, 0)].symbol(), " ");
        assert_ne!(buffer[(1, 0)].symbol(), " ");
        assert_eq!(buffer[(0, 0)].style().fg, Some(BODY_COLOR));
        assert_eq!(buffer[(0, 0)].style().bg, Some(BOARD_BACKGROUND));
    }

    #[test]
    fn growth_keeps_the_new_tail_as_a_stable_body_cell() {
        let mut snake = Snake::new(Board::new(24, 20));
        snake.replace_segments_for_test(
            std::collections::VecDeque::from([Point::new(1, 0), Point::new(0, 0)]),
            Direction::Right,
        );
        snake.advance(Point::new(2, 0), true);
        let mut buffer = Buffer::empty(ratatui::layout::Rect::new(0, 0, 6, 1));

        render_snake(
            &snake,
            0.5,
            ratatui::layout::Rect::new(0, 0, 6, 1),
            &mut buffer,
        );

        assert_ne!(buffer[(0, 0)].symbol(), " ");
        assert_ne!(buffer[(1, 0)].symbol(), " ");
        assert_eq!(buffer[(0, 0)].style().fg, Some(BODY_COLOR));
    }
}
