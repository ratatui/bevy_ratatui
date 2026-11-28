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

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TranslationPlugin);
    app
}

#[test]
fn same_batch_click_stays_pressed_for_one_frame_at_clicked_cell() {
    let mut app = app();
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Down(CtBtn::Left), 4, 2));
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Up(CtBtn::Left), 4, 2));
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Moved, 9, 7));
    app.update();

    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(buttons.just_pressed(MouseButton::Left));
    assert!(buttons.pressed(MouseButton::Left));
    assert_eq!(
        app.world().resource::<MouseCell>().0,
        Some(Position::new(4, 2))
    );

    app.update();
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(buttons.just_released(MouseButton::Left));
    assert!(!buttons.pressed(MouseButton::Left));
    assert_eq!(
        app.world().resource::<MouseCell>().0,
        Some(Position::new(9, 7))
    );
}

#[test]
fn x10_up_left_releases_held_right_or_middle_button() {
    let mut app = app();
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Down(CtBtn::Right), 3, 1));
    app.update();
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Right)
    );

    // Legacy X10 release arrives as `Up(Left)`.
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Up(CtBtn::Left), 3, 1));
    app.update();
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(!buttons.pressed(MouseButton::Right));
    assert!(buttons.just_released(MouseButton::Right));
}

#[test]
fn drag_cancels_a_same_batch_release() {
    use MouseEventKind::{Down, Drag, Up};

    let mut app = app();
    for kind in [Down(CtBtn::Left), Up(CtBtn::Left), Drag(CtBtn::Left)] {
        app.world_mut().write_message(mouse_event(kind, 2, 2));
    }
    app.update();
    app.update(); // A deferred release would fire on this idle frame.
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(buttons.pressed(MouseButton::Left));
    assert!(!buttons.just_released(MouseButton::Left));
}

#[test]
fn drag_recovers_pressed_state_and_plain_move_clears_stray_hold() {
    let mut app = app();
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Drag(CtBtn::Left), 2, 2));
    app.update();
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left)
    );

    // Plain `Moved` implies no button is held (e.g. released outside the terminal).
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Moved, 3, 2));
    app.update();
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(!buttons.pressed(MouseButton::Left));
    assert!(buttons.just_released(MouseButton::Left));
}

#[test]
fn focus_loss_releases_held_mouse_buttons_and_clears_cell() {
    let mut app = app();
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Down(CtBtn::Middle), 5, 5));
    app.update();
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Middle)
    );
    assert_eq!(
        app.world().resource::<MouseCell>().0,
        Some(Position::new(5, 5))
    );

    app.world_mut().write_message(FocusMessage::Lost);
    app.update();
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(!buttons.pressed(MouseButton::Middle));
    assert!(buttons.just_released(MouseButton::Middle));
    assert_eq!(app.world().resource::<MouseCell>().0, None);
}

#[test]
fn wheel_signs_match_winit_line_convention_and_cell_is_change_detected() {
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

#[test]
fn rapid_repress_flushes_prior_release_and_never_rewinds_cell() {
    #[derive(Resource, Default)]
    struct Seen(Vec<ButtonState>);

    let mut app = app();
    app.init_resource::<Seen>().add_systems(
        Update,
        |mut reader: MessageReader<MouseButtonInput>, mut seen: ResMut<Seen>| {
            for ev in reader.read() {
                seen.0.push(ev.state);
            }
        },
    );

    // Same-batch tap + trailing Moved + fresh Down must emit Pressed->Released->Pressed and keep
    // MouseCell at (12, 5) on the next idle frame instead of rewinding to (9, 7).
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Down(CtBtn::Left), 4, 2));
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Up(CtBtn::Left), 4, 2));
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Moved, 9, 7));
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Down(CtBtn::Left), 12, 5));
    app.update();

    assert_eq!(
        app.world().resource::<Seen>().0,
        [
            ButtonState::Pressed,
            ButtonState::Released,
            ButtonState::Pressed
        ]
    );
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left)
    );
    assert_eq!(
        app.world().resource::<MouseCell>().0,
        Some(Position::new(12, 5))
    );

    app.update();
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left)
    );
    assert_eq!(
        app.world().resource::<MouseCell>().0,
        Some(Position::new(12, 5))
    );
}

#[test]
fn moved_stages_same_frame_press_and_releases_older_stray_hold() {
    let mut app = app();
    // Frame 1: Right held, never released.
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Down(CtBtn::Right), 1, 1));
    app.update();
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Right)
    );

    // Frame 2: Left pressed and followed by plain `Moved` (no Up for either button).
    // Older Right must release immediately; same-frame Left stays pressed at (2, 2) for 1 frame
    // and releases at (5, 5) on Frame 3.
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Down(CtBtn::Left), 2, 2));
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Moved, 5, 5));
    app.update();
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(!buttons.pressed(MouseButton::Right));
    assert!(buttons.just_released(MouseButton::Right));
    assert!(buttons.pressed(MouseButton::Left));
    assert_eq!(
        app.world().resource::<MouseCell>().0,
        Some(Position::new(2, 2))
    );

    app.update();
    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
    assert!(!buttons.pressed(MouseButton::Left));
    assert!(buttons.just_released(MouseButton::Left));
    assert_eq!(
        app.world().resource::<MouseCell>().0,
        Some(Position::new(5, 5))
    );
}

#[test]
fn multiple_focus_lost_messages_drain_in_one_frame() {
    let mut app = app();
    app.world_mut().write_message(FocusMessage::Lost);
    app.world_mut().write_message(FocusMessage::Gained);
    app.world_mut().write_message(FocusMessage::Lost);
    app.update();

    // Next frame's mouse click must not be wiped out by an undrained second `FocusMessage::Lost`.
    app.world_mut()
        .write_message(mouse_event(MouseEventKind::Down(CtBtn::Left), 3, 3));
    app.update();
    assert!(
        app.world()
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left)
    );
    assert_eq!(
        app.world().resource::<MouseCell>().0,
        Some(Position::new(3, 3))
    );
}
