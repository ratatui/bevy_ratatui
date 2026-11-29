//! Terminal events, read from crossterm and sent as Bevy messages.
use std::time::Duration;

use bevy::{app::AppExit, prelude::*};
use ratatui::crossterm::event::{self, Event::Key, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::Size;

/// Reads terminal events in `PreUpdate` and sends each as a [`CrosstermMessage`] and as the
/// message for its kind.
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
            .add_message::<CrosstermMessage>();

        configure_input_sets(app);
        app.add_systems(
            PreUpdate,
            crossterm_event_system.in_set(InputSet::EmitCrossterm),
        );

        if self.control_c_interrupt {
            app.add_systems(PreUpdate, control_c_interrupt_system.in_set(InputSet::Post));
        }
    }
}

fn configure_input_sets(app: &mut App) {
    app.configure_sets(
        PreUpdate,
        (
            InputSet::Pre,
            InputSet::EmitCrossterm,
            InputSet::EmitBevy,
            InputSet::Post,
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
    /// Emit the bevy messages if `TranslationPlugin` has been added.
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

/// The terminal gained or lost focus. Requires focus reporting, which `TranslationPlugin` and
/// [`CrosstermContext::enable_focus_reporting`](crate::context::CrosstermContext::enable_focus_reporting)
/// enable.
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

/// Reads pending crossterm events and sends them as Bevy messages. A batch ends after a focus
/// change, so input on either side of it is handled on separate frames.
pub fn crossterm_event_system(
    mut messages: MessageWriter<CrosstermMessage>,
    mut keys: MessageWriter<KeyMessage>,
    mut mouse: MessageWriter<MouseMessage>,
    mut focus: MessageWriter<FocusMessage>,
    mut paste: MessageWriter<PasteMessage>,
    mut resize: MessageWriter<ResizeMessage>,
) -> Result {
    while event::poll(Duration::ZERO)? {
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
        let mut app = App::new();
        configure_input_sets(&mut app);
        app.init_resource::<InputOrder>()
            .add_systems(PreUpdate, record_pre.in_set(InputSet::Pre))
            .add_systems(PreUpdate, record_crossterm.in_set(InputSet::EmitCrossterm))
            .add_systems(PreUpdate, record_bevy.in_set(InputSet::EmitBevy))
            .add_systems(PreUpdate, record_post.in_set(InputSet::Post));

        app.update();

        assert_eq!(
            app.world().resource::<InputOrder>().0,
            [
                InputSet::Pre,
                InputSet::EmitCrossterm,
                InputSet::EmitBevy,
                InputSet::Post,
            ]
        );
    }

    fn record_pre(mut order: ResMut<InputOrder>) {
        order.0.push(InputSet::Pre);
    }

    fn record_crossterm(mut order: ResMut<InputOrder>) {
        order.0.push(InputSet::EmitCrossterm);
    }

    fn record_bevy(mut order: ResMut<InputOrder>) {
        order.0.push(InputSet::EmitBevy);
    }

    fn record_post(mut order: ResMut<InputOrder>) {
        order.0.push(InputSet::Post);
    }
}
