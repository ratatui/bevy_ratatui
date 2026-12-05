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

use super::{Staged, TerminalInput, WINDOW, build_shared, finish_shared};
use crate::{
    MouseCell, TerminalMode,
    event::{InputSet, MouseMessage},
};

/// Terminal mouse input as Bevy input, with or without
/// [`TerminalKeysPlugin`](crate::TerminalKeysPlugin). It inserts [`MouseCell`] as it builds,
/// captures the mouse for every session from its first update (including one the app resumes
/// after a suspend; a failed write is retried, and reported as a
/// [`TerminalModeFailed`](crate::event::TerminalModeFailed)), and forwards [`MouseMessage`]s in
/// `PreUpdate`, as the [`translation`](crate::translation#mouse) docs describe. Without it, a
/// terminal app gets no Bevy mouse input or [`MouseCell`].
pub struct TerminalMousePlugin;

impl Plugin for TerminalMousePlugin {
    fn build(&self, app: &mut App) {
        build_shared(app, &[TerminalMode::Mouse, TerminalMode::Focus]);
        app.add_message::<MouseMessage>()
            .init_resource::<MouseCell>()
            .add_systems(PreUpdate, forward_mouse.in_set(InputSet::EmitBevy));
    }

    fn finish(&self, app: &mut App) {
        finish_shared(app);
    }
}

/// Each terminal button and its Bevy button; a button's bit in a mask is its index here.
const BUTTONS: [(TermButton, MouseButton); 3] = [
    (TermButton::Left, MouseButton::Left),
    (TermButton::Right, MouseButton::Right),
    (TermButton::Middle, MouseButton::Middle),
];

/// The bit of `button` in a mask of the [`BUTTONS`].
fn bit(button: TermButton) -> u8 {
    let index = BUTTONS.iter().position(|&(term, _)| term == button);
    index.map_or(0, |index| 1 << index)
}

/// Writes each button in `mask` with `state`, in [`BUTTONS`] order.
fn emit(mask: u8, out: &mut MessageWriter<MouseButtonInput>, state: ButtonState) {
    for (index, (_, button)) in BUTTONS.into_iter().enumerate() {
        if mask & 1 << index != 0 {
            out.write(MouseButtonInput {
                button,
                state,
                window: WINDOW,
            });
        }
    }
}

#[derive(Default)]
struct Mouse {
    /// The buttons believed down.
    held: u8,
    /// The session, and reports staged for the next update, in wire order.
    staged: Staged<MouseEvent>,
    /// The cell to publish next update, after a flushed update showed its last press's cell.
    cell: Option<MouseCell>,
}

impl Mouse {
    /// The held buttons that `kind` releases, best effort as the module docs describe.
    fn releases(&self, kind: MouseEventKind) -> u8 {
        let held = self.held;
        match kind {
            MouseEventKind::Down(button) => held & bit(button),
            MouseEventKind::Up(button) if held & bit(button) != 0 => bit(button),
            MouseEventKind::Up(_) if held.count_ones() == 1 => held,
            MouseEventKind::Moved => held,
            // Drags and wheel steps release nothing.
            _ => 0,
        }
    }

    /// The buttons `kind` presses; a drag of a button not held recovers a missed press.
    fn presses(&self, kind: MouseEventKind) -> u8 {
        match kind {
            MouseEventKind::Down(button) => bit(button),
            MouseEventKind::Drag(button) => bit(button) & !self.held,
            // Releases, motion and wheel steps press nothing.
            _ => 0,
        }
    }

    /// Releases every held button.
    fn release_all(&mut self, out: &mut MessageWriter<MouseButtonInput>) {
        emit(std::mem::take(&mut self.held), out, ButtonState::Released);
    }
}

/// Forwards [`MouseMessage`]s and focus loss as the module docs describe. A report that would
/// release a button pressed in this update, or move off the cell of an explicit press in it, is
/// staged, with every report after it. A flush stages nothing: it shows its last explicit press's
/// cell, and the final cell next update.
fn forward_mouse(
    mut mouse: Local<Mouse>,
    mut input: TerminalInput<MouseMessage>,
    mut buttons: MessageWriter<MouseButtonInput>,
    mut wheel: MessageWriter<MouseWheel>,
    mut cell: ResMut<MouseCell>,
) {
    let mouse = &mut *mouse;
    let mut begin = input.begin(&mut mouse.staged, false, |_| true);
    let next = mouse.cell.take();
    let mut write = begin.changed.then_some(MouseCell(None)).or(next);
    if begin.changed {
        mouse.release_all(&mut buttons);
    }
    let mut pressed_now = 0;
    let mut down_at = None;
    while let Some(event) = begin.events.next() {
        let at = Position::new(event.column, event.row);
        let released = mouse.releases(event.kind);
        let moved_off = down_at.is_some_and(|down| down != at);
        if !begin.flush && (released & pressed_now != 0 || moved_off) {
            mouse.staged.pending.push(event);
            mouse.staged.pending.extend(&mut begin.events);
            break;
        }
        emit(released, &mut buttons, ButtonState::Released);
        mouse.held &= !released;
        let pressed = mouse.presses(event.kind);
        emit(pressed, &mut buttons, ButtonState::Pressed);
        mouse.held |= pressed;
        pressed_now |= pressed;
        if matches!(event.kind, MouseEventKind::Down(_)) {
            down_at = Some(at);
        }
        // Winit's signs: positive lines reveal content above and to the left.
        let step = match event.kind {
            MouseEventKind::ScrollUp => Some((0.0, 1.0)),
            MouseEventKind::ScrollDown => Some((0.0, -1.0)),
            MouseEventKind::ScrollLeft => Some((1.0, 0.0)),
            MouseEventKind::ScrollRight => Some((-1.0, 0.0)),
            _ => None,
        };
        if let Some((x, y)) = step {
            wheel.write(MouseWheel {
                unit: MouseScrollUnit::Line,
                x,
                y,
                window: WINDOW,
                phase: TouchPhase::Moved,
            });
        }
        write = Some(MouseCell(Some(at)));
    }

    if begin.lost {
        mouse.release_all(&mut buttons);
        write = Some(MouseCell(None));
    }
    if let (true, Some(down)) = (begin.flush, down_at) {
        mouse.cell = write.replace(MouseCell(Some(down)));
    }
    if let Some(write) = write {
        cell.set_if_neq(write);
    }
}
