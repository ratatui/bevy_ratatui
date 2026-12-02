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

use super::{InputWindow, MAX_PENDING};
use crate::{
    MouseCell,
    context::CrosstermContext,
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
    /// The active session these reports come from.
    session: Option<u64>,
}

impl Mouse {
    /// The held buttons that `kind` releases. Where the terminal leaves the button unknown, this
    /// is best effort: a press of a held button means its release was missed, plain motion is
    /// only reported with no button down, and a release naming a button not held (as a legacy
    /// X10/RXVT release, which names none and parses as `Up(Left)`) releases the one held
    /// button, and none when several are held.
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
    fn release_all(&mut self, out: &mut MessageWriter<MouseButtonInput>, window: Entity) {
        write_buttons(out, self.held, ButtonState::Released, window);
        self.held = 0;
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
/// `MouseWheel` and [`MouseCell`], and captures the mouse for each new session.
///
/// Every report is forwarded once, in wire order. A report that would release a button pressed
/// in this update, or move off the cell of an explicit press in it, is staged, with every report
/// after it, for the next update: so a click or drag read in one poll is `pressed` for an update
/// with [`MouseCell`] on its cell. Focus loss (the last focus message of the update) and bursts of
/// more than [`MAX_PENDING`] reports forward everything at once.
#[allow(clippy::too_many_arguments)]
pub(super) fn forward_mouse(
    mut mouse: Local<Mouse>,
    context: Option<Res<CrosstermContext>>,
    mut reports: MessageReader<MouseMessage>,
    mut focus: MessageReader<FocusMessage>,
    mut buttons: MessageWriter<MouseButtonInput>,
    mut wheel: MessageWriter<MouseWheel>,
    mut cell: ResMut<MouseCell>,
    window: InputWindow,
) -> Result {
    let window = window.entity();
    // Only the last focus change counts; reading it drains the rest.
    let lost = focus.read().last() == Some(&FocusMessage::Lost);

    let mouse = &mut *mouse;
    let mut last = None;
    // The state is per session, and an inactive context (ended by a caught panic) has none.
    let session = context.as_ref().and_then(|context| context.active_id());
    let begun = session != mouse.session;
    if begun {
        mouse.session = session;
        mouse.pending.clear();
        mouse.release_all(&mut buttons, window);
        last = Some(None);
        // Reports read in the update the session ends would latch a button and cell nothing will
        // release.
        if session.is_none() {
            reports.clear();
        }
    }
    let pending = std::mem::take(&mut mouse.pending);
    let flush = lost || pending.len().saturating_add(reports.len()) > MAX_PENDING;
    let mut events = pending.into_iter().chain(reports.read().map(|m| m.0));
    let mut pressed_now = 0;
    let mut down_at = None;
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
        mouse.release_all(&mut buttons, window);
        last = Some(None);
    }
    if let Some(last) = last {
        cell.set_if_neq(MouseCell(last));
    }
    // After the alternate screen, which `init` entered; the session turns it off at teardown.
    if begun && let Some(context) = context.filter(|_| session.is_some()) {
        context.enable_mouse_capture()?;
    }
    Ok(())
}
