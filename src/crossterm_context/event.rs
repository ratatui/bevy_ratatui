//! Terminal events, read from crossterm and sent as Bevy messages.
use std::{io, time::Duration};

use bevy::{app::AppExit, input::InputSystems, prelude::*};
use ratatui::crossterm::event::{self, Event::Key, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::Size;

use crate::{CrosstermContext, TerminalMode};

/// Reads terminal events in `PreUpdate`, only while a [`CrosstermContext`] owns the terminal, and
/// sends each as a [`CrosstermMessage`] and as the message for its kind.
pub struct EventPlugin {
    /// Exit the app when Ctrl+C is read.
    pub control_c_interrupt: bool,
}

impl Default for EventPlugin {
    fn default() -> Self {
        Self {
            control_c_interrupt: true,
        }
    }
}

impl Plugin for EventPlugin {
    fn build(&self, app: &mut bevy::prelude::App) {
        app.add_message::<KeyMessage>()
            .add_message::<MouseMessage>()
            .add_message::<FocusMessage>()
            .add_message::<ResizeMessage>()
            .add_message::<PasteMessage>()
            .add_message::<CrosstermMessage>()
            .add_message::<TerminalModeFailed>();

        configure_input_sets(app);
        app.add_systems(
            PreUpdate,
            crossterm_event_system
                .run_if(|ctx: Option<Res<CrosstermContext>>| {
                    ctx.and_then(|c| c.active_id()).is_some()
                })
                .in_set(InputSet::EmitCrossterm),
        );

        if self.control_c_interrupt {
            app.add_systems(PreUpdate, control_c_interrupt_system.in_set(InputSet::Post));
        }
    }
}

/// Orders the input sets, with Bevy's input systems between `EmitBevy` and `Post`; every plugin
/// that uses them calls it, and calling it twice is harmless.
pub(crate) fn configure_input_sets(app: &mut App) {
    app.configure_sets(
        PreUpdate,
        (
            InputSet::Pre,
            InputSet::EmitCrossterm,
            InputSet::EmitBevy.before(InputSystems),
            InputSet::Post.after(InputSystems),
        )
            .chain(),
    );
}

/// Input phases, in this order. They are configured in [`PreUpdate`] only, so add systems that
/// use them to that schedule.
#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
pub enum InputSet {
    /// Run before any input messages are emitted.
    Pre,
    /// Emit the crossterm messages.
    EmitCrossterm,
    /// Emit the bevy messages if `TerminalKeysPlugin` or `TerminalMousePlugin` has been added.
    EmitBevy,
    /// Run after all input messages are emitted.
    Post,
}

/// Any crossterm event.
#[derive(Message, Deref, Clone, PartialEq, Eq, Hash, Debug)]
pub struct CrosstermMessage(pub event::Event);

/// A key event.
#[derive(Message, Deref, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct KeyMessage(pub event::KeyEvent);

/// A mouse event.
#[derive(Message, Deref, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct MouseMessage(pub event::MouseEvent);

/// The terminal gained or lost focus. Requires focus reporting, which `TerminalKeysPlugin`,
/// `TerminalMousePlugin` and [`CrosstermContext::enable_focus_reporting`] enable.
#[derive(Message, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FocusMessage {
    Gained,
    Lost,
}

/// The terminal was resized.
#[derive(Message, Deref, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ResizeMessage(pub Size);

/// Text was pasted into the terminal.
#[derive(Message, Deref, Clone, PartialEq, Eq, Hash, Debug)]
pub struct PasteMessage(pub String);

/// Turning on a session's [`TerminalMode`] failed (into a full pipe, say); it is retried each
/// update. Written once per mode per active session, in `PreStartup` or [`InputSet::Pre`]; quiet
/// with no active session, for paste on Windows, and for a Kitty probe that fails, cannot be
/// written or finds no support (a failed push after a positive probe is reported). A paste failure
/// in the plugin's `PreStartup` is that system's error instead, and no context is installed.
#[derive(Message, Debug)]
pub struct TerminalModeFailed {
    /// The mode that did not turn on.
    pub mode: TerminalMode,
    /// Its first write error in the session.
    pub error: io::Error,
}

/// The most reports one update reads, however fast the terminal sends (an unbracketed paste, a stuck
/// key, a mouse storm); it bounds their count, not one report's size. Reports crossterm has already
/// read wait, in order, for the next update; bytes still in the kernel wait for crossterm's next
/// wake-up, which only new input brings. Crossterm 0.29 reads up to 1024 bytes per wake-up, so one
/// read can always exceed this; it is still far more than a person sends in one frame, at about a
/// microsecond per small report in release builds.
const MAX_REPORTS_PER_UPDATE: usize = 512;

/// Reads pending crossterm events, at most [`MAX_REPORTS_PER_UPDATE`], and sends them as Bevy
/// messages. A batch ends after a focus change, so input on either side of it is handled on
/// separate frames.
fn crossterm_event_system(
    mut messages: MessageWriter<CrosstermMessage>,
    mut keys: MessageWriter<KeyMessage>,
    mut mouse: MessageWriter<MouseMessage>,
    mut focus: MessageWriter<FocusMessage>,
    mut paste: MessageWriter<PasteMessage>,
    mut resize: MessageWriter<ResizeMessage>,
) -> Result {
    for _ in 0..MAX_REPORTS_PER_UPDATE {
        if !event::poll(Duration::ZERO)? {
            break;
        }
        let event = event::read()?;
        match event {
            Key(event) => {
                keys.write(KeyMessage(event));
            }
            event::Event::FocusLost => {
                focus.write(FocusMessage::Lost);
            }
            event::Event::FocusGained => {
                focus.write(FocusMessage::Gained);
            }
            event::Event::Mouse(event) => {
                mouse.write(MouseMessage(event));
            }
            event::Event::Paste(ref s) => {
                paste.write(PasteMessage(s.clone()));
            }
            event::Event::Resize(columns, rows) => {
                resize.write(ResizeMessage(Size::new(columns, rows)));
            }
        }
        let focus_boundary = matches!(event, event::Event::FocusLost | event::Event::FocusGained);
        messages.write(CrosstermMessage(event));
        if focus_boundary {
            break;
        }
    }
    Ok(())
}

fn control_c_interrupt_system(
    mut key_messages: MessageReader<KeyMessage>,
    mut exit: MessageWriter<AppExit>,
) {
    for message in key_messages.read() {
        if message.kind == KeyEventKind::Press
            && message.modifiers == KeyModifiers::CONTROL
            && message.code == KeyCode::Char('c')
        {
            exit.write_default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default, Resource)]
    struct InputOrder(Vec<InputSet>);

    #[test]
    fn input_sets_run_in_order_during_pre_update() {
        let order = [
            InputSet::Pre,
            InputSet::EmitCrossterm,
            InputSet::EmitBevy,
            InputSet::Post,
        ];
        let mut app = App::new();
        configure_input_sets(&mut app);
        app.init_resource::<InputOrder>();
        // Added last set first, so the order comes from the sets and not from insertion.
        for set in order.iter().rev().cloned() {
            let ran = set.clone();
            let record = move |mut order: ResMut<InputOrder>| order.0.push(ran.clone());
            app.add_systems(PreUpdate, record.in_set(set));
        }
        app.update();
        assert_eq!(app.world().resource::<InputOrder>().0, order);
    }
}
