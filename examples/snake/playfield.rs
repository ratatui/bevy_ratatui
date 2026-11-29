//! Whether the terminal can display the board, shared by the update and draw systems.

use bevy::prelude::*;
use ratatui::layout::Size;

use crate::{geometry::Board, terminal_cells::TERMINAL_COLUMNS_PER_CELL};

/// Rows reserved above and below the playfield.
pub const HUD_HEIGHT: u16 = 3;

pub const CONTROLS_HEIGHT: u16 = 3;

const BOARD_BORDER: u16 = 2;

/// Thirty double-width cells plus the border are 62 terminal columns; the controls need 61.
const MIN_BOARD_WIDTH: u16 = 30;

const MIN_BOARD_HEIGHT: u16 = 20;

/// Smallest terminal that fits the board and the fixed UI.
pub const MIN_TERMINAL_WIDTH: u16 = MIN_BOARD_WIDTH * TERMINAL_COLUMNS_PER_CELL + BOARD_BORDER;

pub const MIN_TERMINAL_HEIGHT: u16 = HUD_HEIGHT + CONTROLS_HEIGHT + BOARD_BORDER + MIN_BOARD_HEIGHT;

/// The board the terminal can show, or `None` while it is too small or unavailable. This is
/// separate from the player's pause state, so the round resumes when the terminal grows back.
#[derive(Debug, Default, Resource)]
pub struct Playfield {
    current: Option<Board>,
}

impl Playfield {
    /// Updates availability from the terminal size; `None` is a failed size query.
    pub fn update_for_size(&mut self, size: Option<Size>) -> Option<Board> {
        self.current = size.and_then(|size| board_for_terminal_size(size.width, size.height));
        self.current
    }

    pub fn is_available(&self) -> bool {
        self.current.is_some()
    }
}

/// The board that fits the terminal: two columns and one row per cell.
fn board_for_terminal_size(width: u16, height: u16) -> Option<Board> {
    if width < MIN_TERMINAL_WIDTH || height < MIN_TERMINAL_HEIGHT {
        return None;
    }

    let board_width = width.checked_sub(BOARD_BORDER)? / TERMINAL_COLUMNS_PER_CELL;
    let board_rows = height.checked_sub(HUD_HEIGHT + CONTROLS_HEIGHT + BOARD_BORDER)?;

    let board_width = i16::try_from(board_width).ok()?;
    let board_rows = i16::try_from(board_rows).ok()?;
    Board::try_new(board_width, board_rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_size_maps_to_double_width_board() {
        assert_eq!(board_for_terminal_size(100, 40), Some(Board::new(49, 32)));
    }

    #[test]
    fn minimum_size_fits_the_board_and_fixed_ui() {
        assert_eq!(
            board_for_terminal_size(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT),
            Some(Board::new(30, 20))
        );
        assert_eq!(
            board_for_terminal_size(MIN_TERMINAL_WIDTH - 1, MIN_TERMINAL_HEIGHT),
            None
        );
    }

    #[test]
    fn small_terminals_do_not_create_a_board() {
        assert_eq!(board_for_terminal_size(20, 15), None);
    }

    #[test]
    fn dimensions_larger_than_the_board_coordinate_type_are_rejected() {
        assert_eq!(board_for_terminal_size(100, u16::MAX), None);
    }

    #[test]
    fn unavailable_size_clears_playfield_availability() {
        let mut playfield = Playfield::default();
        playfield.update_for_size(Some(Size::new(100, 40)));
        assert!(playfield.is_available());

        playfield.update_for_size(None);
        assert!(!playfield.is_available());
    }
}
