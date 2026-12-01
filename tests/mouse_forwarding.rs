#![cfg(feature = "crossterm")]

use bevy::{
    ecs::schedule::{LogLevel, ScheduleBuildSettings, ScheduleLabel},
    input::{
        ButtonState::{self, Pressed, Released},
        keyboard::KeyboardInput,
        mouse::{AccumulatedMouseScroll, MouseButton, MouseButtonInput, MouseScrollUnit},
    },
    prelude::*,
};
use bevy_ratatui::{
    MouseCell, TerminalContextPlugin, TerminalPlugins,
    crossterm::event::{
        KeyModifiers,
        MouseButton::{Left as L, Middle as M, Right as R},
        MouseEvent,
        MouseEventKind::{self, *},
    },
    event::{FocusMessage, MouseMessage},
    translation::TranslationPlugin,
};
use ratatui::layout::Position;

/// The terminal group as an app gets it, less the session, which needs a real terminal.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TerminalPlugins.build().disable::<TerminalContextPlugin>());
    app
}

/// Sends the reports as one poll, updates once, and returns the button transitions written.
fn poll(app: &mut App, reports: &[(MouseEventKind, u16, u16)]) -> Vec<(MouseButton, ButtonState)> {
    let mut cursor = app
        .world()
        .resource::<Messages<MouseButtonInput>>()
        .get_cursor_current();
    for &(kind, column, row) in reports {
        app.world_mut().write_message(MouseMessage(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }));
    }
    app.update();
    cursor
        .read(app.world().resource())
        .map(|m| (m.button, m.state))
        .collect()
}

fn held(app: &App) -> Vec<MouseButton> {
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    [MouseButton::Left, MouseButton::Right, MouseButton::Middle]
        .into_iter()
        .filter(|button| buttons.pressed(*button))
        .collect()
}

fn cell(app: &App) -> Option<(u16, u16)> {
    app.world().resource::<MouseCell>().0.map(|p| (p.x, p.y))
}

#[test]
fn forwarding_is_on_in_the_group_and_can_be_disabled() {
    let mut app = app();
    poll(&mut app, &[(Moved, 3, 4)]);
    assert_eq!(cell(&app), Some((3, 4)));

    let mut raw = App::new();
    raw.add_plugins(
        TerminalPlugins
            .build()
            .disable::<TerminalContextPlugin>()
            .disable::<TranslationPlugin>(),
    );
    raw.update();
    assert!(!raw.world().contains_resource::<MouseCell>());
    assert!(!raw.world().contains_resource::<Messages<KeyboardInput>>());
}

#[test]
fn a_click_is_pressed_for_an_update_on_its_cell_and_nothing_is_replayed() {
    let mut app = app();
    let reports = [
        (Down(L), 4, 2),
        (Up(L), 4, 2),
        (Down(L), 6, 3),
        (Up(L), 6, 3),
    ];
    let mut reports = reports.to_vec();
    reports.push((Moved, 9, 7));

    assert_eq!(poll(&mut app, &reports), [(MouseButton::Left, Pressed)]);
    assert_eq!(
        (held(&app), cell(&app)),
        (vec![MouseButton::Left], Some((4, 2)))
    );

    let seen = poll(&mut app, &[]);
    assert_eq!(
        seen,
        [(MouseButton::Left, Released), (MouseButton::Left, Pressed)]
    );
    assert_eq!(
        (held(&app), cell(&app)),
        (vec![MouseButton::Left], Some((6, 3)))
    );

    assert_eq!(poll(&mut app, &[]), [(MouseButton::Left, Released)]);
    assert_eq!((held(&app), cell(&app)), (vec![], Some((9, 7))));

    // Each report was forwarded once: an idle update writes nothing.
    assert_eq!(poll(&mut app, &[]), []);
    assert_eq!(cell(&app), Some((9, 7)));
}

#[test]
fn a_fast_drag_is_pressed_for_an_update_on_its_own_cell() {
    let mut app = app();
    let reports = [(Down(L), 4, 2), (Drag(L), 5, 2), (Up(L), 5, 2)];
    assert_eq!(poll(&mut app, &reports), [(MouseButton::Left, Pressed)]);
    assert_eq!(
        (held(&app), cell(&app)),
        (vec![MouseButton::Left], Some((4, 2)))
    );
    assert_eq!(poll(&mut app, &[]), [(MouseButton::Left, Released)]);
    assert_eq!((held(&app), cell(&app)), (vec![], Some((5, 2))));
    assert_eq!(poll(&mut app, &[]), []);
}

#[test]
fn a_burst_is_forwarded_at_once() {
    let mut app = app();
    let taps: Vec<_> = (0..17)
        .flat_map(|x| [(Down(L), x, 0), (Up(L), x, 0)])
        .take(33)
        .collect();
    // One report over the cap of 32.
    assert_eq!(poll(&mut app, &taps).len(), 33);
    let expected = (vec![MouseButton::Left], Some((16, 0)));
    assert_eq!((held(&app), cell(&app)), expected);
}

#[test]
fn drag_recovers_a_press_and_plain_motion_ends_it() {
    let mut app = app();
    let reports = [
        (Down(L), 2, 2),
        (Up(L), 2, 2),
        (Drag(L), 3, 2),
        (Drag(L), 4, 2),
    ];
    assert_eq!(poll(&mut app, &reports), [(MouseButton::Left, Pressed)]);
    let seen = poll(&mut app, &[]);
    assert_eq!(
        seen,
        [(MouseButton::Left, Released), (MouseButton::Left, Pressed)]
    );
    assert_eq!(
        (held(&app), cell(&app)),
        (vec![MouseButton::Left], Some((4, 2)))
    );

    // Plain motion is only reported with no button down (e.g. released outside the terminal).
    assert_eq!(
        poll(&mut app, &[(Moved, 5, 2)]),
        [(MouseButton::Left, Released)]
    );
    assert_eq!(held(&app), []);
}

#[test]
fn a_release_ends_only_the_button_it_can_identify() {
    let mut app = app();
    poll(
        &mut app,
        &[(Down(L), 1, 1), (Down(R), 1, 1), (Down(M), 1, 1)],
    );
    // An identified release leaves the rest of a chord down.
    assert_eq!(
        poll(&mut app, &[(Up(L), 1, 1)]),
        [(MouseButton::Left, Released)]
    );
    assert_eq!(
        poll(&mut app, &[(Up(M), 1, 1)]),
        [(MouseButton::Middle, Released)]
    );
    assert_eq!(held(&app), [MouseButton::Right]);

    // A legacy X10/RXVT release arrives as `Up(Left)`: it ends the one held button...
    assert_eq!(
        poll(&mut app, &[(Up(L), 1, 1)]),
        [(MouseButton::Right, Released)]
    );
    // ...and none of several.
    poll(&mut app, &[(Down(R), 1, 1), (Down(M), 1, 1)]);
    assert_eq!(poll(&mut app, &[(Up(L), 1, 1)]), []);
    assert_eq!(held(&app), [MouseButton::Right, MouseButton::Middle]);
}

#[test]
fn a_press_of_a_held_button_releases_it_first() {
    let mut app = app();
    poll(&mut app, &[(Down(R), 1, 1), (Down(M), 1, 1)]);
    let seen = poll(&mut app, &[(Down(R), 1, 1)]);
    assert_eq!(
        seen,
        [
            (MouseButton::Right, Released),
            (MouseButton::Right, Pressed)
        ]
    );
    assert_eq!(held(&app), [MouseButton::Right, MouseButton::Middle]);

    let seen = poll(&mut app, &[(Moved, 2, 1)]);
    let released = [
        (MouseButton::Right, Released),
        (MouseButton::Middle, Released),
    ];
    assert_eq!(seen, released);
}

#[test]
fn focus_loss_forwards_staged_reports_then_releases_and_clears_the_cell() {
    let mut app = app();
    poll(&mut app, &[(Down(M), 5, 5)]);
    // A release and a second click are staged.
    let clicks = [
        (Down(L), 3, 3),
        (Up(L), 3, 3),
        (Down(L), 3, 3),
        (Up(L), 3, 3),
    ];
    assert_eq!(poll(&mut app, &clicks), [(MouseButton::Left, Pressed)]);

    // Synthetic: a real poll ends at each focus change. Three in one update test draining.
    for focus in [FocusMessage::Lost, FocusMessage::Gained, FocusMessage::Lost] {
        app.world_mut().write_message(focus);
    }
    // A drag of the held button releases nothing, so only the loss releases Middle.
    let seen = poll(&mut app, &[(Drag(M), 7, 7)]);
    let expected = [
        (MouseButton::Left, Released),
        (MouseButton::Left, Pressed),
        (MouseButton::Left, Released),
        (MouseButton::Middle, Released),
    ];
    assert_eq!(seen, expected);
    assert_eq!((held(&app), cell(&app)), (vec![], None));

    // Nothing staged before the loss is replayed after it.
    assert_eq!(poll(&mut app, &[]), []);
    assert_eq!(cell(&app), None);

    // Input after the loss is not swallowed by a focus message left unread.
    assert_eq!(
        poll(&mut app, &[(Down(L), 3, 3)]),
        [(MouseButton::Left, Pressed)]
    );
    assert_eq!(cell(&app), Some((3, 3)));
}

#[test]
fn wheel_steps_are_signed_lines_and_an_unchanged_cell_is_not_marked_changed() {
    let mut app = app();
    poll(
        &mut app,
        &[(ScrollUp, 1, 1), (ScrollUp, 1, 1), (ScrollRight, 1, 1)],
    );
    let scroll = app.world().resource::<AccumulatedMouseScroll>();
    assert_eq!(scroll.unit, MouseScrollUnit::Line);
    assert_eq!(scroll.delta, Vec2::new(-1.0, 2.0));
    poll(&mut app, &[(ScrollDown, 1, 1), (ScrollLeft, 1, 1)]);
    let scroll = app.world().resource::<AccumulatedMouseScroll>();
    assert_eq!(scroll.delta, Vec2::new(1.0, -1.0));
    assert_eq!(
        app.world().resource::<MouseCell>().0,
        Some(Position::new(1, 1))
    );

    let last_changed = app.world().resource_ref::<MouseCell>().last_changed();
    poll(&mut app, &[(Moved, 1, 1)]);
    let now = app.world().resource_ref::<MouseCell>().last_changed();
    assert_eq!(now, last_changed);
}

#[test]
fn translation_schedules_without_ambiguities() {
    let mut app = app();
    for label in [PreUpdate.intern(), Update.intern()] {
        app.edit_schedule(label, |s| {
            s.set_build_settings(ScheduleBuildSettings {
                ambiguity_detection: LogLevel::Error,
                ..default()
            });
        });
    }
    app.update();
}
