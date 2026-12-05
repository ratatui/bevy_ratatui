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
/// captures the mouse for every session from its first update (including one the app inserts, as
/// on resuming from a suspend; a failed write is retried, and reported as a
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

/// Each terminal button and its Bevy button; a button's bit in a [`ButtonMask`] is its index here.
const BUTTONS: [(TermButton, MouseButton); 3] = [
    (TermButton::Left, MouseButton::Left),
    (TermButton::Right, MouseButton::Right),
    (TermButton::Middle, MouseButton::Middle),
];

/// A set of the [`BUTTONS`].
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ButtonMask(u8);

impl ButtonMask {
    fn of(button: TermButton) -> Self {
        let index = BUTTONS.iter().position(|&(term, _)| term == button);
        Self(index.map_or(0, |index| 1 << index))
    }

    fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Writes each button in the mask with `state`.
    fn write(self, out: &mut MessageWriter<MouseButtonInput>, state: ButtonState) {
        for (index, (_, button)) in BUTTONS.into_iter().enumerate() {
            if self.0 & 1 << index != 0 {
                out.write(MouseButtonInput {
                    button,
                    state,
                    window: WINDOW,
                });
            }
        }
    }
}

#[derive(Default)]
struct Mouse {
    /// The buttons believed down.
    held: ButtonMask,
    /// The session, and reports staged for the next update, in wire order.
    staged: Staged<MouseEvent>,
    /// The cell to publish next update, after a flushed update showed its last press's cell.
    cell: Option<MouseCell>,
}

impl Mouse {
    /// The held buttons that `kind` releases, best effort as the module docs describe.
    fn releases(&self, kind: MouseEventKind) -> ButtonMask {
        let held = self.held;
        match kind {
            MouseEventKind::Down(button) => held.and(ButtonMask::of(button)),
            MouseEventKind::Up(button) if held.and(ButtonMask::of(button)) != ButtonMask(0) => {
                ButtonMask::of(button)
            }
            MouseEventKind::Up(_) if held.0.count_ones() == 1 => held,
            MouseEventKind::Moved => held,
            // Drags and wheel steps release nothing.
            _ => ButtonMask(0),
        }
    }

    /// The buttons `kind` presses; a drag of a button not held recovers a missed press.
    fn presses(&self, kind: MouseEventKind) -> ButtonMask {
        match kind {
            MouseEventKind::Down(button) => ButtonMask::of(button),
            MouseEventKind::Drag(button) => ButtonMask::of(button).without(self.held),
            // Releases, motion and wheel steps press nothing.
            _ => ButtonMask(0),
        }
    }

    /// Releases every held button.
    fn release_all(&mut self, out: &mut MessageWriter<MouseButtonInput>) {
        std::mem::take(&mut self.held).write(out, ButtonState::Released);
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
    let mut pressed_now = ButtonMask(0);
    let mut down_at = None;
    while let Some(event) = begin.events.next() {
        let at = Position::new(event.column, event.row);
        let released = mouse.releases(event.kind);
        let moved_off = down_at.is_some_and(|down| down != at);
        if !begin.flush && (released.and(pressed_now) != ButtonMask(0) || moved_off) {
            mouse.staged.pending.push(event);
            mouse.staged.pending.extend(&mut begin.events);
            break;
        }
        released.write(&mut buttons, ButtonState::Released);
        mouse.held = mouse.held.without(released);
        let pressed = mouse.presses(event.kind);
        pressed.write(&mut buttons, ButtonState::Pressed);
        mouse.held = mouse.held.or(pressed);
        pressed_now = pressed_now.or(pressed);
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
