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

use super::{Staged, WINDOW, build_shared, finish_shared, focus_lost};
use crate::{
    MouseCell,
    context::CrosstermContext,
    event::{FocusMessage, InputSet, MouseMessage},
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
        build_shared(app);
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

fn bit(button: TermButton) -> u8 {
    BUTTONS
        .iter()
        .position(|&(term, _)| term == button)
        .map_or(0, |index| 1 << index)
}

#[derive(Default)]
struct Mouse {
    /// The buttons believed down, as `bit`s.
    held: u8,
    /// The session, and reports staged for the next update, in wire order.
    staged: Staged<MouseEvent>,
}

impl Mouse {
    /// The held buttons that `kind` releases, best effort as the module docs describe.
    fn releases(&self, kind: MouseEventKind) -> u8 {
        match kind {
            MouseEventKind::Down(button) => self.held & bit(button),
            MouseEventKind::Up(button) if self.held & bit(button) != 0 => bit(button),
            MouseEventKind::Up(_) if self.held.count_ones() == 1 => self.held,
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

    /// Releases every held button.
    fn release_all(&mut self, out: &mut MessageWriter<MouseButtonInput>) {
        write_buttons(out, self.held, ButtonState::Released);
        self.held = 0;
    }
}

fn write_buttons(out: &mut MessageWriter<MouseButtonInput>, mask: u8, state: ButtonState) {
    for (index, (_, button)) in BUTTONS.into_iter().enumerate() {
        if mask & (1 << index) != 0 {
            out.write(MouseButtonInput {
                button,
                state,
                window: WINDOW,
            });
        }
    }
}

/// Forwards [`MouseMessage`]s and focus loss as the module docs describe, and keeps the mouse
/// captured for the session. A report that would release a button pressed in this update, or move
/// off the cell of an explicit press in it, is staged, with every report after it.
fn forward_mouse(
    mut mouse: Local<Mouse>,
    context: Option<Res<CrosstermContext>>,
    mut reports: MessageReader<MouseMessage>,
    mut focus: MessageReader<FocusMessage>,
    mut buttons: MessageWriter<MouseButtonInput>,
    mut wheel: MessageWriter<MouseWheel>,
    mut cell: ResMut<MouseCell>,
) {
    let lost = focus_lost(&mut focus);
    let mouse = &mut *mouse;
    let context = context.as_deref();
    let mut last = None;
    if mouse.staged.follow(context, &mut reports) {
        mouse.release_all(&mut buttons);
        last = Some(None);
    }
    let (pending, flush) = mouse.staged.take(reports.len(), lost);
    let mut events = pending.into_iter().chain(reports.read().map(|m| m.0));
    let mut pressed_now = 0;
    let mut down_at = None;
    while let Some(event) = events.next() {
        let at = Position::new(event.column, event.row);
        let released = mouse.releases(event.kind);
        let moved_off = down_at.is_some_and(|down| down != at);
        if !flush && (released & pressed_now != 0 || moved_off) {
            mouse.staged.pending.push(event);
            mouse.staged.pending.extend(events);
            break;
        }
        write_buttons(&mut buttons, released, ButtonState::Released);
        mouse.held &= !released;
        let pressed = mouse.presses(event.kind);
        write_buttons(&mut buttons, pressed, ButtonState::Pressed);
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
        last = Some(Some(at));
    }

    if lost {
        mouse.release_all(&mut buttons);
        last = Some(None);
    }
    if let Some(last) = last {
        cell.set_if_neq(MouseCell(last));
    }
    // After the alternate screen, which `init` entered; retried until it succeeds, and the session
    // turns it off at teardown.
    if let Some(context) = context
        && mouse.staged.session.is_some()
        && !context.mouse_enabled()
    {
        let _ = context.enable_mouse_capture();
    }
}
