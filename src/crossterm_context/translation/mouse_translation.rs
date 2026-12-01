use bevy::{
    input::{
        ButtonState,
        mouse::{MouseButton, MouseButtonInput, MouseScrollUnit, MouseWheel},
        touch::TouchPhase,
    },
    prelude::*,
};
use ratatui::{
    crossterm::event::{MouseButton as TermButton, MouseEvent, MouseEventKind},
    layout::Position,
};

use super::{MAX_PENDING, TerminalWindow};
use crate::{
    MouseCell,
    event::{FocusMessage, MouseMessage},
};

const BUTTONS: [MouseButton; 3] = [MouseButton::Left, MouseButton::Right, MouseButton::Middle];

const fn bit(button: TermButton) -> u8 {
    match button {
        TermButton::Left => 1,
        TermButton::Right => 2,
        TermButton::Middle => 4,
    }
}

#[derive(Default)]
pub(super) struct Mouse {
    /// The buttons believed down, as `bit`s.
    held: u8,
    /// Reports staged for the next update, in wire order.
    pending: Vec<MouseEvent>,
}

impl Mouse {
    /// The held buttons that `kind` releases. Where the terminal leaves the button unknown, this
    /// is best effort: a press of a held button means its release was missed, plain motion is
    /// only reported with no button down, and a legacy X10/RXVT release names no button and
    /// parses as `Up(Left)`. That is taken at its word while Left is held, else releases the one
    /// held button, and none when several are held.
    fn releases(&self, kind: MouseEventKind) -> u8 {
        match kind {
            MouseEventKind::Down(button) => self.held & bit(button),
            MouseEventKind::Up(button) if self.held & bit(button) != 0 => bit(button),
            MouseEventKind::Up(TermButton::Left) if self.held.count_ones() == 1 => self.held,
            MouseEventKind::Moved => self.held,
            _ => 0,
        }
    }

    /// The buttons `kind` presses; a drag of a button not held recovers a missed press.
    fn presses(&self, kind: MouseEventKind) -> u8 {
        match kind {
            MouseEventKind::Down(button) => bit(button),
            MouseEventKind::Drag(button) => bit(button) & !self.held,
            _ => 0,
        }
    }
}

fn write_buttons(
    out: &mut MessageWriter<MouseButtonInput>,
    mask: u8,
    state: ButtonState,
    window: Entity,
) {
    for (index, button) in BUTTONS.into_iter().enumerate() {
        if mask & (1 << index) != 0 {
            out.write(MouseButtonInput {
                button,
                state,
                window,
            });
        }
    }
}

/// Translates terminal [`MouseMessage`]s and [`FocusMessage::Lost`] into `MouseButtonInput`,
/// `MouseWheel` and [`MouseCell`].
///
/// Every report is forwarded once, in wire order. A report that would release a button pressed
/// in this update, or move off the cell of a press in it, is staged, with every report after it,
/// for the next update: so a click or drag read in one poll is `pressed` for an update with
/// [`MouseCell`] on its cell. Focus loss and bursts of more than [`MAX_PENDING`] reports forward
/// everything at once.
pub(super) fn forward_mouse(
    mut mouse: Local<Mouse>,
    mut reports: MessageReader<MouseMessage>,
    mut focus: MessageReader<FocusMessage>,
    mut buttons: MessageWriter<MouseButtonInput>,
    mut wheel: MessageWriter<MouseWheel>,
    mut cell: ResMut<MouseCell>,
    window: Res<TerminalWindow>,
) {
    let window = window.0;
    // Drain every focus message, so a second `Lost` cannot leak into the next update.
    let mut lost = false;
    for message in focus.read() {
        lost |= *message == FocusMessage::Lost;
    }

    let mouse = &mut *mouse;
    let pending = std::mem::take(&mut mouse.pending);
    let flush = lost || pending.len().saturating_add(reports.len()) > MAX_PENDING;
    let mut events = pending.into_iter().chain(reports.read().map(|m| m.0));
    let mut pressed_now = 0;
    let mut down_at = None;
    let mut last = None;
    while let Some(event) = events.next() {
        let at = Position::new(event.column, event.row);
        let released = mouse.releases(event.kind);
        let moved_off = down_at.is_some_and(|down| down != at);
        if !flush && (released & pressed_now != 0 || moved_off) {
            mouse.pending.push(event);
            mouse.pending.extend(events);
            break;
        }
        write_buttons(&mut buttons, released, ButtonState::Released, window);
        mouse.held &= !released;
        let pressed = mouse.presses(event.kind);
        write_buttons(&mut buttons, pressed, ButtonState::Pressed, window);
        mouse.held |= pressed;
        pressed_now |= pressed;
        if matches!(event.kind, MouseEventKind::Down(_)) {
            down_at = Some(at);
        }
        // Winit's signs: positive lines reveal content above and to the left.
        let (x, y) = match event.kind {
            MouseEventKind::ScrollUp => (0.0, 1.0),
            MouseEventKind::ScrollDown => (0.0, -1.0),
            MouseEventKind::ScrollLeft => (1.0, 0.0),
            MouseEventKind::ScrollRight => (-1.0, 0.0),
            _ => (0.0, 0.0),
        };
        if (x, y) != (0.0, 0.0) {
            wheel.write(MouseWheel {
                unit: MouseScrollUnit::Line,
                x,
                y,
                window,
                phase: TouchPhase::Moved,
            });
        }
        last = Some(Some(at));
    }

    if lost {
        write_buttons(&mut buttons, mouse.held, ButtonState::Released, window);
        mouse.held = 0;
        last = Some(None);
    }
    if let Some(last) = last {
        cell.set_if_neq(MouseCell(last));
    }
}
