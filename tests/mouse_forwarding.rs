#![cfg(feature = "crossterm")]

use bevy::{
    ecs::schedule::{LogLevel, ScheduleBuildSettings},
    input::{
        ButtonState,
        mouse::{AccumulatedMouseScroll, MouseButton, MouseButtonInput, MouseScrollUnit},
    },
    prelude::*,
};
use bevy_ratatui::{
    MouseCell,
    crossterm::event::{KeyModifiers, MouseButton as CtBtn, MouseEvent, MouseEventKind},
    event::{FocusMessage, MouseMessage},
    translation::TranslationPlugin,
};
use ratatui::layout::Position;

fn mouse_event(kind: MouseEventKind, column: u16, row: u16) -> MouseMessage {
    MouseMessage(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

/// An app recording every forwarded button transition in order.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TranslationPlugin)
        .init_resource::<Seen>()
        .add_systems(
            Update,
            |mut reader: MessageReader<MouseButtonInput>, mut seen: ResMut<Seen>| {
                seen.0.extend(reader.read().map(|ev| (ev.button, ev.state)));
            },
        );
    app
}

#[derive(Resource, Default)]
struct Seen(Vec<(MouseButton, ButtonState)>);

/// Sends the reports as one poll, updates once, and returns the transitions that update emitted.
fn poll(
    app: &mut App,
    reports: impl IntoIterator<Item = (MouseEventKind, u16, u16)>,
) -> Vec<(MouseButton, ButtonState)> {
    for (kind, column, row) in reports {
        app.world_mut()
            .write_message(mouse_event(kind, column, row));
    }
    app.update();
    std::mem::take(&mut app.world_mut().resource_mut::<Seen>().0)
}

fn held(app: &App) -> Vec<MouseButton> {
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    [MouseButton::Left, MouseButton::Right, MouseButton::Middle]
        .into_iter()
        .filter(|button| buttons.pressed(*button))
        .collect()
}

fn cell(app: &App) -> Option<Position> {
    app.world().resource::<MouseCell>().0
}

const PRESSED: ButtonState = ButtonState::Pressed;
const RELEASED: ButtonState = ButtonState::Released;

#[test]
fn two_taps_and_motion_in_one_poll_are_four_ordered_transitions_with_no_replay() {
    use MouseEventKind::{Down, Moved, Up};

    let mut app = app();
    let seen = poll(
        &mut app,
        [
            (Down(CtBtn::Left), 4, 2),
            (Up(CtBtn::Left), 4, 2),
            (Down(CtBtn::Left), 6, 3),
            (Up(CtBtn::Left), 6, 3),
            (Moved, 9, 7),
        ],
    );
    assert_eq!(
        seen,
        [
            (MouseButton::Left, PRESSED),
            (MouseButton::Left, RELEASED),
            (MouseButton::Left, PRESSED),
            (MouseButton::Left, RELEASED),
        ]
    );
    // Both taps are over: the state is the terminal's latest, and the two taps share one edge.
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(buttons.just_pressed(MouseButton::Left) && buttons.just_released(MouseButton::Left));
    assert_eq!(held(&app), []);
    assert_eq!(cell(&app), Some(Position::new(9, 7)));

    // An idle update replays nothing.
    assert_eq!(poll(&mut app, []), []);
    assert_eq!(held(&app), []);
    assert_eq!(cell(&app), Some(Position::new(9, 7)));
}

#[test]
fn drag_recovers_a_press_after_the_observed_release_and_plain_motion_ends_it() {
    use MouseEventKind::{Down, Drag, Moved, Up};

    let mut app = app();
    let seen = poll(
        &mut app,
        [
            (Down(CtBtn::Left), 2, 2),
            (Up(CtBtn::Left), 2, 2),
            (Drag(CtBtn::Left), 3, 2),
            (Drag(CtBtn::Left), 4, 2),
        ],
    );
    assert_eq!(
        seen,
        [
            (MouseButton::Left, PRESSED),
            (MouseButton::Left, RELEASED),
            (MouseButton::Left, PRESSED),
        ]
    );
    assert_eq!(held(&app), [MouseButton::Left]);

    // Plain motion is only reported with no button down (e.g. released outside the terminal).
    assert_eq!(
        poll(&mut app, [(Moved, 5, 2)]),
        [(MouseButton::Left, RELEASED)]
    );
    assert_eq!(held(&app), []);
}

#[test]
fn a_release_ends_only_the_button_it_can_identify() {
    use MouseEventKind::{Down, Up};

    // An identified release leaves the rest of a chord down.
    let mut app = app();
    poll(
        &mut app,
        [
            (Down(CtBtn::Left), 1, 1),
            (Down(CtBtn::Right), 1, 1),
            (Down(CtBtn::Middle), 1, 1),
        ],
    );
    assert_eq!(
        poll(&mut app, [(Up(CtBtn::Left), 1, 1)]),
        [(MouseButton::Left, RELEASED)]
    );
    assert_eq!(
        poll(&mut app, [(Up(CtBtn::Middle), 1, 1)]),
        [(MouseButton::Middle, RELEASED)]
    );
    assert_eq!(held(&app), [MouseButton::Right]);

    // A legacy release arrives as `Up(Left)`: it ends the one held button.
    assert_eq!(
        poll(&mut app, [(Up(CtBtn::Left), 1, 1)]),
        [(MouseButton::Right, RELEASED)]
    );

    // With several candidates it ends none.
    poll(
        &mut app,
        [(Down(CtBtn::Right), 1, 1), (Down(CtBtn::Middle), 1, 1)],
    );
    assert_eq!(poll(&mut app, [(Up(CtBtn::Left), 1, 1)]), []);
    assert_eq!(held(&app), [MouseButton::Right, MouseButton::Middle]);
}

#[test]
fn missed_releases_are_made_up_by_the_next_press_or_plain_motion() {
    use MouseEventKind::{Down, Moved};

    let mut app = app();
    poll(
        &mut app,
        [(Down(CtBtn::Right), 1, 1), (Down(CtBtn::Middle), 1, 1)],
    );
    // A press of a button believed down releases it first, so presses and releases pair up.
    assert_eq!(
        poll(&mut app, [(Down(CtBtn::Right), 1, 1)]),
        [
            (MouseButton::Right, RELEASED),
            (MouseButton::Right, PRESSED)
        ]
    );
    assert_eq!(held(&app), [MouseButton::Right, MouseButton::Middle]);

    // One plain motion releases each stale hold once; the wire gives those releases no order.
    let seen = poll(&mut app, [(Moved, 2, 1)]);
    assert_eq!(seen.len(), 2);
    for button in [MouseButton::Right, MouseButton::Middle] {
        assert!(seen.contains(&(button, RELEASED)), "{button:?}: {seen:?}");
    }
    assert_eq!(held(&app), []);
}

#[test]
fn focus_loss_releases_buttons_and_clears_the_cell_once() {
    let mut app = app();
    poll(&mut app, [(MouseEventKind::Down(CtBtn::Middle), 5, 5)]);
    assert_eq!(cell(&app), Some(Position::new(5, 5)));

    // Synthetic: a real poll ends at each focus change. Three in one update test draining.
    for focus in [FocusMessage::Lost, FocusMessage::Gained, FocusMessage::Lost] {
        app.world_mut().write_message(focus);
    }
    assert_eq!(poll(&mut app, []), [(MouseButton::Middle, RELEASED)]);
    assert_eq!(held(&app), []);
    assert_eq!(cell(&app), None);

    // Input after the loss is not swallowed by a focus message left unread.
    assert_eq!(
        poll(&mut app, [(MouseEventKind::Down(CtBtn::Left), 3, 3)]),
        [(MouseButton::Left, PRESSED)]
    );
    assert_eq!(held(&app), [MouseButton::Left]);
    assert_eq!(cell(&app), Some(Position::new(3, 3)));
}

#[test]
fn wheel_steps_accumulate_as_signed_lines_and_an_unchanged_cell_is_not_marked_changed() {
    let mut app = app();
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::ScrollUp, 1, 1));
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::ScrollUp, 1, 1));
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::ScrollRight, 1, 1));
    app.update();
    let scroll = app.world().resource::<AccumulatedMouseScroll>();
    assert_eq!(scroll.unit, MouseScrollUnit::Line);
    assert_eq!(scroll.delta, Vec2::new(-1.0, 2.0));
    assert_eq!(
        app.world().resource::<MouseCell>().0,
        Some(Position::new(1, 1))
    );

    let last_changed = app.world().resource_ref::<MouseCell>().last_changed();
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Moved, 1, 1));
    app.update();
    assert_eq!(
        app.world().resource_ref::<MouseCell>().last_changed(),
        last_changed
    );
}

#[test]
fn translation_schedules_without_ambiguities_at_error_level() {
    let mut app = app();
    let settings = ScheduleBuildSettings {
        ambiguity_detection: LogLevel::Error,
        ..default()
    };
    app.edit_schedule(PreUpdate, |s| {
        s.set_build_settings(settings.clone());
    });
    app.edit_schedule(Update, |s| {
        s.set_build_settings(settings.clone());
    });
    app.update();
}
