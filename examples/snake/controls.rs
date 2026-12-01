//! Translates [`KeyboardInput`]s into [`GameCommand`]s, so the game rules never see key codes.

use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    prelude::*,
};

use crate::geometry::Direction;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Message)]
pub enum GameCommand {
    Turn(Direction),
    TogglePause,
    Restart,
    Quit,
}

pub fn translate_keyboard_input(
    mut key_messages: MessageReader<KeyboardInput>,
    mut game_commands: MessageWriter<GameCommand>,
) {
    for message in key_messages.read() {
        if message.state == ButtonState::Released {
            continue;
        }
        if let Some(command) = command_for_key(message.key_code, message.repeat) {
            game_commands.write(command);
        }
    }
}

/// Only turns repeat: pause, restart and quit ignore key-repeat presses.
fn command_for_key(code: KeyCode, repeat: bool) -> Option<GameCommand> {
    let command = match code {
        KeyCode::ArrowUp | KeyCode::KeyW => GameCommand::Turn(Direction::Up),
        KeyCode::ArrowDown | KeyCode::KeyS => GameCommand::Turn(Direction::Down),
        KeyCode::ArrowLeft | KeyCode::KeyA => GameCommand::Turn(Direction::Left),
        KeyCode::ArrowRight | KeyCode::KeyD => GameCommand::Turn(Direction::Right),
        KeyCode::Escape | KeyCode::KeyQ => GameCommand::Quit,
        KeyCode::Space | KeyCode::KeyP => GameCommand::TogglePause,
        KeyCode::KeyR => GameCommand::Restart,
        _ => return None,
    };

    if repeat && !matches!(command, GameCommand::Turn(_)) {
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
            command_for_key(KeyCode::ArrowUp, false),
            Some(GameCommand::Turn(Direction::Up))
        );
        assert_eq!(
            command_for_key(KeyCode::KeyA, false),
            Some(GameCommand::Turn(Direction::Left))
        );
    }

    #[test]
    fn maps_control_keys_to_commands() {
        assert_eq!(
            command_for_key(KeyCode::KeyP, false),
            Some(GameCommand::TogglePause)
        );
        assert_eq!(
            command_for_key(KeyCode::Space, false),
            Some(GameCommand::TogglePause)
        );
        assert_eq!(
            command_for_key(KeyCode::KeyR, false),
            Some(GameCommand::Restart)
        );
        assert_eq!(
            command_for_key(KeyCode::Escape, false),
            Some(GameCommand::Quit)
        );
    }

    #[test]
    fn repeats_only_repeat_movement_intent() {
        assert_eq!(
            command_for_key(KeyCode::ArrowUp, true),
            Some(GameCommand::Turn(Direction::Up))
        );
        assert_eq!(command_for_key(KeyCode::KeyP, true), None);
        assert_eq!(command_for_key(KeyCode::KeyR, true), None);
    }
}
