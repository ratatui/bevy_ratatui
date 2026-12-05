//! Terminal events, read from crossterm and sent as Bevy messages.
use std::{io, time::Duration};

use bevy::{app::AppExit, input::InputSystems, prelude::*};
use ratatui::crossterm::event::{self, Event::Key, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::Size;

use super::context::{SessionId, while_active};
use crate::{CrosstermContext, TerminalMode};

/// Reads terminal events in `PreUpdate`, only while a [`CrosstermContext`]'s session is active
/// (checked at each report), and sends each as a [`CrosstermMessage`] and as the message for its kind.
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
            crossterm_event_system.in_set(InputSet::EmitCrossterm),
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
/// `TerminalMousePlugin` and [`CrosstermContext::enable_mode`]`(TerminalMode::Focus)` turn on.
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

/// Turning on a session's [`TerminalMode`] failed (into a full pipe, say); a failed write is
/// retried each update, a failed Kitty probe (no reply in time, say) is not repeated. Written once
/// per mode per active session, in [`InputSet::Pre`] (the plugin's first session included); quiet
/// with no active session, for paste on Windows, and for a Kitty probe that would block (retried)
/// or finds no support.
#[derive(Message, Debug)]
pub struct TerminalModeFailed {
    /// The mode that did not turn on.
    pub mode: TerminalMode,
    /// Its first error in the session.
    pub error: io::Error,
}

/// The most reports one update reads, however fast the terminal sends (an unbracketed paste, a stuck
/// key, a mouse storm); it bounds their count, not one report's size. Reports crossterm has already
/// read wait, in order, for the next update; on Unix, bytes still in the kernel may wait for
/// crossterm's next wake-up, which only new input brings. It is far more than a person sends in one frame, at about
/// a microsecond per small report in release builds.
const MAX_REPORTS_PER_UPDATE: usize = 512;

/// Passes `emit` the reports `next` has ready, at most [`MAX_REPORTS_PER_UPDATE`], ending after a
/// focus change so input on either side of it is handled on separate frames.
fn read_batch(
    mut next: impl FnMut() -> io::Result<Option<event::Event>>,
    mut emit: impl FnMut(event::Event),
) -> io::Result<()> {
    for _ in 0..MAX_REPORTS_PER_UPDATE {
        let Some(event) = next()? else { break };
        let focus_boundary = matches!(event, event::Event::FocusLost | event::Event::FocusGained);
        emit(event);
        if focus_boundary {
            break;
        }
    }
    Ok(())
}

/// Reads with `read` while session `id` is active, checked under stdout's lock at each report, so
/// a panic hook that ends it mid-batch ends the batch.
fn reports<T>(
    id: SessionId,
    mut read: impl FnMut() -> io::Result<Option<T>>,
) -> impl FnMut() -> io::Result<Option<T>> {
    move || while_active(id, &mut read).unwrap_or(Ok(None))
}

/// Sends the crossterm events of one [`read_batch`] as Bevy messages.
fn crossterm_event_system(
    context: Option<Res<CrosstermContext>>,
    mut messages: MessageWriter<CrosstermMessage>,
    mut keys: MessageWriter<KeyMessage>,
    mut mouse: MessageWriter<MouseMessage>,
    mut focus: MessageWriter<FocusMessage>,
    mut paste: MessageWriter<PasteMessage>,
    mut resize: MessageWriter<ResizeMessage>,
) -> Result {
    let Some(id) = context.and_then(|c| c.active_id()) else {
        return Ok(());
    };
    let next = reports(id, || {
        event::poll(Duration::ZERO)?.then(event::read).transpose()
    });
    read_batch(next, |event| {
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
        messages.write(CrosstermMessage(event));
    })?;
    Ok(())
}

fn control_c_interrupt_system(
    mut key_messages: MessageReader<KeyMessage>,
    mut exit: MessageWriter<AppExit>,
) {
    let presses = key_messages.read().filter(|message| {
        message.kind == KeyEventKind::Press
            && message.modifiers == KeyModifiers::CONTROL
            && message.code == KeyCode::Char('c')
    });
    exit.write_batch(presses.map(|_| AppExit::Success));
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

    #[test]
    fn a_batch_holds_at_most_512_reports_and_ends_after_a_focus_change() {
        let key = |n: u32| Key(KeyCode::Char(char::from_u32(0x4e00 + n).unwrap()).into());
        let keys: Vec<_> = (0..1025).map(key).collect();
        let mut ready: std::collections::VecDeque<_> = keys.iter().cloned().collect();
        let mut batch = || {
            let mut out = Vec::new();
            read_batch(|| Ok(ready.pop_front()), |event| out.push(event)).map(|()| out)
        };
        let batches = [batch().unwrap(), batch().unwrap(), batch().unwrap()];
        assert_eq!(batches.concat(), keys);
        assert_eq!(batches.map(|b| b.len()), [512, 512, 1]);

        let mut ready = std::collections::VecDeque::from([key(1), event::Event::FocusLost, key(2)]);
        let mut out = Vec::new();
        read_batch(|| Ok(ready.pop_front()), |event| out.push(event)).unwrap();
        assert_eq!(out, [key(1), event::Event::FocusLost]);
    }

    /// Each Ctrl+C press, whatever its key state, exits once with `AppExit::Success`; repeats,
    /// releases, uppercase `C` and extra modifiers do not.
    #[test]
    fn each_ctrl_c_press_exits_once() {
        let mut app = App::new();
        app.add_message::<KeyMessage>()
            .add_message::<AppExit>()
            .add_systems(Update, control_c_interrupt_system);
        let ctrl_c = event::KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        let shifted = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
        let events = [
            ctrl_c,
            event::KeyEvent::new(KeyCode::Char('c'), shifted),
            event::KeyEvent::new(KeyCode::Char('C'), KeyModifiers::CONTROL),
            event::KeyEvent {
                kind: KeyEventKind::Repeat,
                ..ctrl_c
            },
            event::KeyEvent {
                kind: KeyEventKind::Release,
                ..ctrl_c
            },
            event::KeyEvent {
                state: event::KeyEventState::CAPS_LOCK,
                ..ctrl_c
            },
        ];
        for key in events {
            app.world_mut().write_message(KeyMessage(key));
        }
        app.update();
        let exits: Vec<_> = app
            .world()
            .resource::<Messages<AppExit>>()
            .iter_current_update_messages()
            .cloned()
            .collect();
        assert_eq!(exits, [AppExit::Success, AppExit::Success]);
    }

    #[test]
    fn a_batch_reads_nothing_once_its_session_ends() {
        use crate::crossterm_context::context::tests::{fake_session, revoke};
        let id = fake_session();
        let mut reads = 0;
        let read = || {
            reads += 1;
            revoke(id); // A panic hook, between two reports.
            Ok(Some(Key(KeyCode::Char('x').into())))
        };
        read_batch(reports(id, read), drop).unwrap();
        assert_eq!(reads, 1, "read for an ended session");
    }
}
