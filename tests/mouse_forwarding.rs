#![cfg(feature = "crossterm")]

use bevy::{
    ecs::schedule::{LogLevel, ScheduleBuildSettings, ScheduleLabel},
    input::{
        ButtonState::{self, Pressed, Released},
        InputPlugin,
        keyboard::KeyboardInput,
        mouse::{AccumulatedMouseScroll, MouseButton, MouseButtonInput, MouseScrollUnit},
    },
    prelude::*,
};
use bevy_ratatui::{
    MouseCell, TerminalContextPlugin, TerminalMousePlugin, TerminalPlugins,
    crossterm::event::{
        KeyCode, KeyModifiers,
        MouseButton::{Left as L, Middle as M, Right as R},
        MouseEvent,
        MouseEventKind::{self, *},
    },
    event::{FocusMessage, KeyMessage, MouseMessage},
};
use ratatui::layout::Position;

/// The terminal group with mouse input, less the session, which needs a real terminal.
fn terminal() -> (bevy::app::PluginGroupBuilder, TerminalMousePlugin) {
    let group = TerminalPlugins.build().disable::<TerminalContextPlugin>();
    (group, TerminalMousePlugin)
}

fn finished(mut app: App) -> App {
    app.finish();
    app.cleanup();
    app
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(terminal());
    finished(app)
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

/// Writes a key and a mouse press as one poll and returns the windows their Bevy input names.
fn windows(app: &mut App) -> (Vec<Entity>, Vec<Entity>) {
    let world = app.world();
    let keys = world
        .get_resource::<Messages<KeyboardInput>>()
        .map(|keys| keys.get_cursor_current());
    let mut buttons = world
        .resource::<Messages<MouseButtonInput>>()
        .get_cursor_current();
    if app.world().contains_resource::<Messages<KeyMessage>>() {
        app.world_mut()
            .write_message(KeyMessage(KeyCode::Char('a').into()));
    }
    poll(app, &[(Down(L), 1, 1)]);
    let world = app.world();
    let keys = keys.map_or(vec![], |mut keys| {
        keys.read(world.resource()).map(|m| m.window).collect()
    });
    let buttons = buttons.read(world.resource()).map(|m| m.window).collect();
    (keys, buttons)
}

#[test]
fn only_the_mouse_plugin_gives_a_cell_and_mouse_input_and_it_works_alone() {
    // Without it: no cell, and no Bevy mouse input, even with key forwarding on.
    let mut keys_only = App::new();
    keys_only.add_plugins(TerminalPlugins.build().disable::<TerminalContextPlugin>());
    let mut keys_only = finished(keys_only);
    let (keys, buttons) = windows(&mut keys_only);
    assert!(keys.len() == 1 && buttons.is_empty());
    assert!(!held(&keys_only).contains(&MouseButton::Left));
    assert!(!keys_only.world().contains_resource::<MouseCell>());

    // The cell exists as soon as the plugin builds, so `Startup` systems can read it.
    let mut alone = App::new();
    alone.add_plugins(TerminalMousePlugin);
    assert!(alone.world().contains_resource::<MouseCell>());
    alone.add_systems(Startup, |cell: Res<MouseCell>| assert_eq!(cell.0, None));
    // Alone, with no key forwarding, it still forwards the mouse, and adds no `TimePlugin`.
    let mut alone = finished(alone);
    assert!(!alone.is_plugin_added::<bevy::time::TimePlugin>());
    let (keys, buttons) = windows(&mut alone);
    assert!(keys.is_empty() && buttons.len() == 1);
    assert_eq!(
        (held(&alone), cell(&alone)),
        (vec![MouseButton::Left], Some((1, 1)))
    );

    // Both plugins name one window, the placeholder.
    let (keys, buttons) = windows(&mut app());
    assert!(keys == [Entity::PLACEHOLDER] && keys == buttons);
}

#[test]
fn plugin_order_does_not_matter() {
    /// Whether the app, built and finished, forwards a key and a mouse press.
    fn forwards(app: App) -> bool {
        let mut app = finished(app);
        let (keys, buttons) = windows(&mut app);
        keys.len() == 1 && buttons.len() == 1
    }
    let mut first = App::new();
    first.add_plugins((terminal(), MinimalPlugins));
    assert!(forwards(first));
    let mut last = App::new();
    last.add_plugins((MinimalPlugins, terminal()));
    assert!(forwards(last));
    // An `InputPlugin` the app adds itself, even afterwards, is not added again.
    let mut input = App::new();
    input.add_plugins((terminal(), MinimalPlugins, InputPlugin));
    assert!(forwards(input));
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
fn a_burst_over_the_cap_is_forwarded_at_once() {
    let taps = |n| -> Vec<_> {
        (0..17)
            .flat_map(|x| [(Down(L), x, 0), (Up(L), x, 0)])
            .take(n)
            .collect()
    };
    // Exactly the cap of 32 still stages after the first press, and the tail follows...
    let mut capped = app();
    assert_eq!(poll(&mut capped, &taps(32)), [(MouseButton::Left, Pressed)]);
    let next = [(MouseButton::Left, Released), (MouseButton::Left, Pressed)];
    assert_eq!(poll(&mut capped, &[]), next);
    // ...until all 32 reports arrive, none dropped, ending released.
    let mut forwarded = 3;
    for _ in 0..32 {
        let seen = poll(&mut capped, &[]);
        if seen.is_empty() {
            break;
        }
        forwarded += seen.len();
    }
    assert_eq!((forwarded, held(&capped)), (32, vec![]));
    // ...and one report over it forwards everything.
    let mut app = app();
    assert_eq!(poll(&mut app, &taps(33)).len(), 33);
    let expected = (vec![MouseButton::Left], Some((16, 0)));
    assert_eq!((held(&app), cell(&app)), expected);
}

#[test]
fn a_burst_shows_its_press_on_the_press_cell_then_the_final_cell() {
    let mut app = app();
    let mut burst = vec![(Down(L), 2, 2)];
    burst.extend((3..36).map(|x| (Drag(L), x, 2)));
    burst.push((Up(L), 35, 2));
    // Over the cap: everything at once, every report applied, in this update.
    let seen = poll(&mut app, &burst);
    assert_eq!(
        seen,
        [(MouseButton::Left, Pressed), (MouseButton::Left, Released)]
    );
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(buttons.just_pressed(MouseButton::Left));
    assert_eq!(cell(&app), Some((2, 2)));
    // The final cell follows, with nothing replayed.
    assert_eq!(poll(&mut app, &[]), []);
    assert_eq!(cell(&app), Some((35, 2)));
    // A later update's own reports win over a burst's pending final cell.
    poll(&mut app, &burst);
    assert_eq!(poll(&mut app, &[(Moved, 7, 7)]), []);
    assert_eq!(cell(&app), Some((7, 7)));
    // And the pending cell is spent: an idle update keeps the newer one.
    assert_eq!(poll(&mut app, &[]), []);
    assert_eq!(cell(&app), Some((7, 7)));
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

    // A release naming a button not held ends the one held button, as a legacy X10/RXVT release
    // does, which names none and arrives as `Up(Left)`...
    assert_eq!(
        poll(&mut app, &[(Up(L), 1, 1)]),
        [(MouseButton::Right, Released)]
    );
    poll(&mut app, &[(Down(R), 1, 1)]);
    assert_eq!(
        poll(&mut app, &[(Up(M), 1, 1)]),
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
    // Time stands still, so a focus message left unread stays queued for the next update.
    let still = bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::ZERO);
    app.insert_resource(still);
    poll(&mut app, &[(Down(M), 5, 5)]);
    // A release and a second click are staged.
    let clicks = [
        (Down(L), 3, 3),
        (Up(L), 3, 3),
        (Down(L), 4, 4),
        (Up(L), 4, 4),
    ];
    assert_eq!(poll(&mut app, &clicks), [(MouseButton::Left, Pressed)]);

    app.world_mut().write_message(FocusMessage::Lost);
    // A drag of the held button releases nothing, so only the loss releases Middle.
    let seen = poll(&mut app, &[(Drag(M), 7, 7)]);
    let expected = [
        (MouseButton::Left, Released),
        (MouseButton::Left, Pressed),
        (MouseButton::Left, Released),
        (MouseButton::Middle, Released),
    ];
    assert_eq!(seen, expected);
    // The loss's update still shows its last press's cell; the cleared cell follows.
    assert_eq!((held(&app), cell(&app)), (vec![], Some((4, 4))));

    // Nothing staged before the loss is replayed after it.
    assert_eq!(poll(&mut app, &[]), []);
    assert_eq!(cell(&app), None);

    // Input after the loss is not swallowed by a focus message left unread.
    assert_eq!(
        poll(&mut app, &[(Down(L), 3, 3)]),
        [(MouseButton::Left, Pressed)]
    );
    assert_eq!(cell(&app), Some((3, 3)));

    // A loss counts though a gain follows it in the update: with no press in that update, the held
    // button is released and the cell cleared at once. Every focus message is read: a loss left
    // unread would release the next update's fresh press.
    for focus in [FocusMessage::Lost, FocusMessage::Lost, FocusMessage::Gained] {
        app.world_mut().write_message(focus);
    }
    assert_eq!(poll(&mut app, &[]), [(MouseButton::Left, Released)]);
    assert_eq!((held(&app), cell(&app)), (vec![], None));
    let pressed = poll(&mut app, &[(Down(L), 4, 4)]);
    assert_eq!(
        (pressed, held(&app)),
        (vec![(MouseButton::Left, Pressed)], vec![MouseButton::Left])
    );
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
