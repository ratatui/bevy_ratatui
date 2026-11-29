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

fn press(
    (bit, button): (u8, MouseButton),
    held: &mut u8,
    window: Entity,
    buttons: &mut MessageWriter<MouseButtonInput>,
) {
    // A press of a button believed down means its release was missed: release it first.
    release_mask(*held & bit, held, window, buttons);
    *held |= bit;
    buttons.write(MouseButtonInput {
        button,
        state: ButtonState::Pressed,
        window,
    });
}

fn write_wheel(wheel: &mut MessageWriter<MouseWheel>, window: Entity, x: f32, y: f32) {
    wheel.write(MouseWheel {
        unit: MouseScrollUnit::Line,
        x,
        y,
        window,
        phase: TouchPhase::Moved,
    });
}

/// Translates terminal [`MouseMessage`]s and [`FocusMessage::Lost`] into Bevy mouse input
/// (`MouseButtonInput`, `MouseWheel`) and [`MouseCell`].
///
/// Every transition is written, in report order, in the update that reads it; nothing is held
/// back for a later update. [`MouseCell`] becomes the last reported cell. `held` is the set of
/// buttons believed down, kept only to release them on focus loss and for best-effort recovery
/// when the terminal does not say which button changed.
pub(super) fn forward_mouse(
    window: Res<TerminalWindow>,
    mut mouse_events: MessageReader<MouseMessage>,
    mut focus_events: MessageReader<FocusMessage>,
    mut held: Local<u8>,
    mut buttons: MessageWriter<MouseButtonInput>,
    mut wheel: MessageWriter<MouseWheel>,
    mut cell: ResMut<MouseCell>,
) {
    let win = window.0;
    let mut next_cell: Option<Option<Position>> = None;

    for ev in mouse_events.read() {
        match ev.kind {
            MouseEventKind::Down(b) => press(button_bit(b), &mut held, win, &mut buttons),
            MouseEventKind::Up(b) => {
                let (bit, _) = button_bit(b);
                // A release of a held button is taken at its word, so an SGR chord keeps its
                // other buttons. Legacy X10/RXVT terminals report every release as `Up(Left)`,
                // which is also taken at its word while Left is held. With Left not held, it
                // releases the one held button, and is ignored when several are held, which
                // then stay down until plain motion or focus loss.
                let mask = if (*held & bit) != 0 {
                    bit
                } else if b == CtMouseButton::Left && held.count_ones() == 1 {
                    *held
                } else {
                    0
                };
                release_mask(mask, &mut held, win, &mut buttons);
            }
            // A drag of a button not believed down recovers a press that was never reported.
            MouseEventKind::Drag(b) => {
                let button = button_bit(b);
                if (*held & button.0) == 0 {
                    press(button, &mut held, win, &mut buttons);
                }
            }
            // Plain motion is only reported with no button down, so any hold left is stale.
            MouseEventKind::Moved => release_mask(*held, &mut held, win, &mut buttons),
            MouseEventKind::ScrollUp => write_wheel(&mut wheel, win, 0.0, 1.0),
            MouseEventKind::ScrollDown => write_wheel(&mut wheel, win, 0.0, -1.0),
            MouseEventKind::ScrollLeft => write_wheel(&mut wheel, win, 1.0, 0.0),
            MouseEventKind::ScrollRight => write_wheel(&mut wheel, win, -1.0, 0.0),
        }
        next_cell = Some(Some(Position::new(ev.column, ev.row)));
    }

    // The event system ends a poll at every focus change, so a loss follows this update's mouse
    // reports. Drain every focus message so a second `Lost` cannot leak into the next update.
    let mut lost = false;
    for focus in focus_events.read() {
        lost |= matches!(focus, FocusMessage::Lost);
    }
    if lost {
        release_mask(*held, &mut held, win, &mut buttons);
        next_cell = Some(None);
    }

    if let Some(desired) = next_cell
        && cell.0 != desired
    {
        cell.0 = desired;
    }
}
