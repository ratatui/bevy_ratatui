//! Translates [`KeyMessage`]s into [`GameCommand`]s, so the game rules never see key codes.

use bevy::prelude::*;
use bevy_ratatui::event::KeyMessage;
use ratatui::crossterm::event::{KeyCode, KeyEventKind};

use crate::geometry::Direction;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Message)]
pub enum GameCommand {
    Turn(Direction),
    TogglePause,
    Restart,
    Quit,
}

pub fn translate_keyboard_input(
    mut key_messages: MessageReader<KeyMessage>,
    mut game_commands: MessageWriter<GameCommand>,
) {
    for message in key_messages.read() {
        if let Some(command) = command_for_key(message.code, message.kind) {
            game_commands.write(command);
        }
    }
}

/// Only turns repeat: pause, restart and quit ignore key-repeat events.
fn command_for_key(code: KeyCode, kind: KeyEventKind) -> Option<GameCommand> {
    if kind == KeyEventKind::Release {
        return None;
    }

    let command = match code {
        KeyCode::Up => GameCommand::Turn(Direction::Up),
        KeyCode::Down => GameCommand::Turn(Direction::Down),
        KeyCode::Left => GameCommand::Turn(Direction::Left),
        KeyCode::Right => GameCommand::Turn(Direction::Right),
        KeyCode::Esc => GameCommand::Quit,
        KeyCode::Char(' ') => GameCommand::TogglePause,
        KeyCode::Char(character) => match character.to_ascii_lowercase() {
            'w' => GameCommand::Turn(Direction::Up),
            's' => GameCommand::Turn(Direction::Down),
            'a' => GameCommand::Turn(Direction::Left),
            'd' => GameCommand::Turn(Direction::Right),
            'p' => GameCommand::TogglePause,
            'r' => GameCommand::Restart,
            'q' => GameCommand::Quit,
            _ => return None,
        },
        _ => return None,
    };

    if kind == KeyEventKind::Repeat && !matches!(command, GameCommand::Turn(_)) {
        return None;
    }

    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_movement_keys_to_turns() {
        assert_eq!(
            command_for_key(KeyCode::Up, KeyEventKind::Press),
            Some(GameCommand::Turn(Direction::Up))
        );
        assert_eq!(
            command_for_key(KeyCode::Char('a'), KeyEventKind::Press),
            Some(GameCommand::Turn(Direction::Left))
        );
        assert_eq!(
            command_for_key(KeyCode::Char('D'), KeyEventKind::Press),
            Some(GameCommand::Turn(Direction::Right))
        );
    }

    #[test]
    fn maps_control_keys_to_commands() {
        assert_eq!(
            command_for_key(KeyCode::Char('p'), KeyEventKind::Press),
            Some(GameCommand::TogglePause)
        );
        assert_eq!(
            command_for_key(KeyCode::Char(' '), KeyEventKind::Press),
            Some(GameCommand::TogglePause)
        );
        assert_eq!(
            command_for_key(KeyCode::Char('r'), KeyEventKind::Press),
            Some(GameCommand::Restart)
        );
        assert_eq!(
            command_for_key(KeyCode::Esc, KeyEventKind::Press),
            Some(GameCommand::Quit)
        );
    }

    #[test]
    fn repeats_only_repeat_movement_intent() {
        assert_eq!(
            command_for_key(KeyCode::Up, KeyEventKind::Repeat),
            Some(GameCommand::Turn(Direction::Up))
        );
        assert_eq!(
            command_for_key(KeyCode::Char('p'), KeyEventKind::Repeat),
            None
        );
        assert_eq!(
            command_for_key(KeyCode::Char('r'), KeyEventKind::Repeat),
            None
        );
        assert_eq!(command_for_key(KeyCode::Up, KeyEventKind::Release), None);
    }
}
