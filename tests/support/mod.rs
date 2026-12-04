//! Key forwarding helpers, shared with the forwarder's unit tests, which include this by path.

pub use bevy::{
    input::{
        ButtonState::{self, Pressed, Released},
        keyboard::{Key, KeyboardInput},
    },
    prelude::*,
    time::TimeUpdateStrategy,
};
pub use ratatui::crossterm::event::{
    KeyCode as C, KeyEvent,
    KeyEventKind::{self, Press, Release, Repeat},
    KeyModifiers as M, MediaKeyCode,
    ModifierKeyCode::*,
};
pub use std::time::Duration;

// Each includer imports both, from the crate (unit tests) or `bevy_ratatui` (integration tests).
use super::{KeyMessage, TerminalKeysPlugin};

pub fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TerminalKeysPlugin);
    app.finish();
    app
}

pub fn event(code: C, modifiers: M, kind: KeyEventKind) -> KeyEvent {
    KeyEvent::new_with_kind(code, modifiers, kind)
}

pub fn key(c: char, kind: KeyEventKind) -> KeyEvent {
    event(C::Char(c), M::empty(), kind)
}

pub fn logical(c: char) -> Key {
    Key::Character(c.encode_utf8(&mut [0; 4]).into())
}

pub fn step(app: &mut App, events: &[KeyEvent]) -> Vec<KeyboardInput> {
    let mut cursor = app
        .world()
        .resource::<Messages<KeyboardInput>>()
        .get_cursor_current();
    for &e in events {
        app.world_mut().write_message(KeyMessage(e));
    }
    app.update();
    cursor.read(app.world().resource()).cloned().collect()
}

pub fn edges(messages: &[KeyboardInput]) -> Vec<(KeyCode, ButtonState)> {
    messages.iter().map(|e| (e.key_code, e.state)).collect()
}

pub fn physical(app: &App) -> &ButtonInput<KeyCode> {
    app.world().resource()
}

pub fn logical_keys(app: &App) -> &ButtonInput<Key> {
    app.world().resource()
}

pub fn assert_empty(app: &App) {
    assert_eq!(physical(app).get_pressed().count(), 0);
    assert_eq!(logical_keys(app).get_pressed().count(), 0);
}
