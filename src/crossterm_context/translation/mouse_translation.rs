use bevy::{
    input::{
        ButtonState,
        mouse::{MouseButton, MouseButtonInput, MouseScrollUnit, MouseWheel},
        touch::TouchPhase,
    },
    prelude::*,
};
use ratatui::{
    crossterm::event::{MouseButton as CtMouseButton, MouseEventKind},
    layout::Position,
};

use super::TerminalWindow;
use crate::{
    MouseCell,
    event::{FocusMessage, MouseMessage},
};

const LEFT: u8 = 1 << 0;
const RIGHT: u8 = 1 << 1;
const MIDDLE: u8 = 1 << 2;
const BUTTONS: [(u8, MouseButton); 3] = [
    (LEFT, MouseButton::Left),
    (RIGHT, MouseButton::Right),
    (MIDDLE, MouseButton::Middle),
];

const fn button_bit(button: CtMouseButton) -> (u8, MouseButton) {
    match button {
        CtMouseButton::Left => (LEFT, MouseButton::Left),
        CtMouseButton::Right => (RIGHT, MouseButton::Right),
        CtMouseButton::Middle => (MIDDLE, MouseButton::Middle),
    }
}

fn release_mask(
    mask: u8,
    held: &mut u8,
    window: Entity,
    buttons: &mut MessageWriter<MouseButtonInput>,
) {
    for (bit, button) in BUTTONS {
        if (mask & bit) != 0 {
            *held &= !bit;
            buttons.write(MouseButtonInput {
                button,
                state: ButtonState::Released,
                window,
            });
        }
    }
}

#[derive(Default)]
pub(super) struct MouseState {
    held: u8,
    /// Buttons pressed and released in one poll batch; released next frame so `pressed()` sees it.
    deferred_up: u8,
    /// Trailing `Moved` cell received after a same-batch tap, applied on the release frame.
    deferred_cell: Option<Position>,
}

/// Translates terminal [`MouseMessage`]s and [`FocusMessage::Lost`] into Bevy mouse input
/// (`MouseButtonInput`, `MouseWheel`) and [`MouseCell`].
pub(super) fn forward_mouse(
    window: Res<TerminalWindow>,
    mut mouse_events: MessageReader<MouseMessage>,
    mut focus_events: MessageReader<FocusMessage>,
    mut state: Local<MouseState>,
    mut buttons: MessageWriter<MouseButtonInput>,
    mut wheel: MessageWriter<MouseWheel>,
    mut cell: ResMut<MouseCell>,
) {
    let win = window.0;
    let mut next_cell: Option<Option<Position>> = state.deferred_cell.take().map(Some);

    if state.deferred_up != 0 {
        release_mask(state.deferred_up, &mut state.held, win, &mut buttons);
        state.deferred_up = 0;
    }

    let mut pressed_this_frame = 0u8;
    for ev in mouse_events.read() {
        let pos = Position::new(ev.column, ev.row);
        if state.deferred_up != 0 && matches!(ev.kind, MouseEventKind::Moved) {
            state.deferred_cell = Some(pos);
        } else {
            next_cell = Some(Some(pos));
        }

        match ev.kind {
            MouseEventKind::Down(b) => {
                let (bit, button) = button_bit(b);
                pressed_this_frame |= bit;
                state.held |= bit;
                state.deferred_up &= !bit;
                buttons.write(MouseButtonInput {
                    button,
                    state: ButtonState::Pressed,
                    window: win,
                });
            }
            MouseEventKind::Up(b) => {
                let (bit, _) = button_bit(b);
                // Legacy X10/RXVT terminals send `cb = 3` (parsed as `Up(Left)`) for any release.
                let mask = if b == CtMouseButton::Left && (state.held & LEFT) == 0 {
                    state.held
                } else {
                    state.held & bit
                };
                state.deferred_up |= mask & pressed_this_frame;
                release_mask(
                    mask & !pressed_this_frame,
                    &mut state.held,
                    win,
                    &mut buttons,
                );
            }
            MouseEventKind::Drag(b) => {
                let (bit, button) = button_bit(b);
                if (state.held & bit) == 0 {
                    pressed_this_frame |= bit;
                    state.held |= bit;
                    buttons.write(MouseButtonInput {
                        button,
                        state: ButtonState::Pressed,
                        window: win,
                    });
                }
            }
            MouseEventKind::Moved => {
                if state.held != 0 && pressed_this_frame == 0 && state.deferred_up == 0 {
                    release_mask(state.held, &mut state.held, win, &mut buttons);
                }
            }
            MouseEventKind::ScrollUp
            | MouseEventKind::ScrollDown
            | MouseEventKind::ScrollLeft
            | MouseEventKind::ScrollRight => {
                let (x, y) = match ev.kind {
                    MouseEventKind::ScrollUp => (0.0, 1.0),
                    MouseEventKind::ScrollDown => (0.0, -1.0),
                    MouseEventKind::ScrollLeft => (1.0, 0.0),
                    MouseEventKind::ScrollRight => (-1.0, 0.0),
                    _ => unreachable!(),
                };
                wheel.write(MouseWheel {
                    unit: MouseScrollUnit::Line,
                    x,
                    y,
                    window: win,
                    phase: TouchPhase::Moved,
                });
            }
        }
    }

    if focus_events.read().any(|f| matches!(f, FocusMessage::Lost)) {
        release_mask(state.held, &mut state.held, win, &mut buttons);
        state.deferred_up = 0;
        state.deferred_cell = None;
        next_cell = Some(None);
    }

    if let Some(desired) = next_cell
        && cell.0 != desired
    {
        cell.0 = desired;
    }
}
