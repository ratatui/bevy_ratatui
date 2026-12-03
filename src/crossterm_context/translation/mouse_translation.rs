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

use super::{Begin, Staged, TerminalInput, WINDOW, build_shared, finish_shared};
use crate::{
    MouseCell,
    crossterm_context::context::Mode,
    event::{InputSet, MouseMessage},
};

/// Terminal mouse input as Bevy input, with or without
/// [`TerminalKeysPlugin`](crate::TerminalKeysPlugin). It inserts [`MouseCell`] as it builds,
/// captures the mouse for every session from its first update (including one the app inserts, as
/// on resuming from a suspend), and forwards [`MouseMessage`]s in `PreUpdate`, as the
/// [`translation`](crate::translation#mouse) docs describe. Without it, a terminal app gets no Bevy
/// mouse input or [`MouseCell`].
pub struct TerminalMousePlugin;

impl Plugin for TerminalMousePlugin {
    fn build(&self, app: &mut App) {
        build_shared(app, &[Mode::Mouse, Mode::Focus]);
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

    fn buttons(self) -> impl Iterator<Item = MouseButton> {
        let has = move |index: &usize| self.0 & 1 << index != 0;
        (0..BUTTONS.len())
            .filter(has)
            .filter_map(|index| BUTTONS.get(index).map(|&(_, b)| b))
    }

    /// Writes each button in the mask with `state`.
    fn write(self, out: &mut MessageWriter<MouseButtonInput>, state: ButtonState) {
        for button in self.buttons() {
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
    held: ButtonMask,
    /// The session, and reports staged for the next update, in wire order.
    staged: Staged<MouseEvent>,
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
            MouseEventKind::Up(_) if held.buttons().count() == 1 => held,
            MouseEventKind::Moved => held,
            _ => ButtonMask(0),
        }
    }

    /// The buttons `kind` presses; a drag of a button not held recovers a missed press.
    fn presses(&self, kind: MouseEventKind) -> ButtonMask {
        match kind {
            MouseEventKind::Down(button) => ButtonMask::of(button),
            MouseEventKind::Drag(button) => ButtonMask::of(button).without(self.held),
            _ => ButtonMask(0),
        }
    }

    /// Releases every held button.
    fn release_all(&mut self, out: &mut MessageWriter<MouseButtonInput>) {
        self.held.write(out, ButtonState::Released);
        self.held = ButtonMask(0);
    }
}

/// Forwards [`MouseMessage`]s and focus loss as the module docs describe. A report that would
/// release a button pressed in this update, or move off the cell of an explicit press in it, is
/// staged, with every report after it.
fn forward_mouse(
    mut mouse: Local<Mouse>,
    mut input: TerminalInput<MouseMessage>,
    mut buttons: MessageWriter<MouseButtonInput>,
    mut wheel: MessageWriter<MouseWheel>,
    mut cell: ResMut<MouseCell>,
) {
    let mouse = &mut *mouse;
    let Begin {
        changed,
        lost,
        flush,
        events,
    } = input.begin(&mut mouse.staged);
    let mut write = None;
    if changed {
        mouse.release_all(&mut buttons);
        write = Some(MouseCell(None));
    }
    let mut events = events.into_iter();
    let mut pressed_now = ButtonMask(0);
    let mut down_at = None;
    while let Some(event) = events.next() {
        let at = Position::new(event.column, event.row);
        let released = mouse.releases(event.kind);
        let moved_off = down_at.is_some_and(|down| down != at);
        if !flush && (released.and(pressed_now) != ButtonMask(0) || moved_off) {
            mouse.staged.pending.push(event);
            mouse.staged.pending.extend(events);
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

    if lost {
        mouse.release_all(&mut buttons);
        write = Some(MouseCell(None));
    }
    if let Some(write) = write {
        cell.set_if_neq(write);
    }
}
