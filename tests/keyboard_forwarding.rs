#![cfg(feature = "crossterm")]

use bevy_ratatui::{TerminalKeysPlugin, event::KeyMessage, translation::ReleaseKey};

mod support;
use support::*;

#[test]
fn key_forwarding_is_on_in_the_group_and_the_mouse_is_not() {
    let group = bevy_ratatui::TerminalPlugins.build();
    assert!(group.enabled::<TerminalKeysPlugin>());
    assert!(group.enabled::<bevy_ratatui::event::EventPlugin>());
    assert!(!group.contains::<bevy_ratatui::TerminalMousePlugin>());
}

/// A suspended app is not polled, but a key it writes itself on a later update is forwarded.
#[test]
fn a_suspended_apps_own_keys_are_forwarded() {
    let mut app = app();
    app.insert_resource(bevy_ratatui::CrosstermContext::default());
    step(&mut app, &[]);
    step(&mut app, &[key('a', Press)]);
    assert!(physical(&app).pressed(KeyCode::KeyA));
}

#[test]
fn native_modifier_release_strips_flags_and_later_chords_still_emulate() {
    let mut app = app();
    let ctrl = |kind| event(C::Modifier(LeftControl), M::CONTROL, kind);
    let chord = |c, kind| event(C::Char(c), M::CONTROL, kind);
    assert_eq!(
        edges(&step(&mut app, &[ctrl(Press)])),
        [(KeyCode::ControlLeft, Pressed)]
    );
    // A held real modifier from a press-only terminal can use a timer.
    app.insert_resource(ReleaseKey::OnNextKey);
    assert_eq!(
        edges(&step(&mut app, &[chord('a', Press)])),
        [(KeyCode::KeyA, Pressed)]
    );
    assert_eq!(
        edges(&step(&mut app, &[ctrl(Release)])),
        [(KeyCode::ControlLeft, Released)]
    );
    assert!(physical(&app).pressed(KeyCode::KeyA));
    step(&mut app, &[key('a', Release)]);
    assert_empty(&app);
    let b = step(&mut app, &[chord('b', Press), chord('b', Release)]);
    assert_eq!(
        edges(&b),
        [(KeyCode::ControlLeft, Pressed), (KeyCode::KeyB, Pressed)]
    );
    step(&mut app, &[]);
    assert_empty(&app);
}

#[test]
fn orphan_repeat_starts_a_hold_and_repeat_release_has_no_extra_frame() {
    let mut app = app();
    // A native repeat with no hold (after focus loss or a resume, say) is still a repeat.
    let first = step(&mut app, &[key('a', Repeat)]);
    assert!(first[0].repeat && physical(&app).pressed(KeyCode::KeyA));
    let next = step(
        &mut app,
        &[key('a', Repeat), key('a', Release), key('x', Release)],
    );
    assert_eq!(
        edges(&next),
        [(KeyCode::KeyA, Pressed), (KeyCode::KeyA, Released)]
    );
    assert!(next[0].repeat && !next[1].repeat);
    assert_empty(&app);
}

#[test]
fn frame_count_starts_again_on_each_legacy_repeat() {
    let mut app = app();
    app.insert_resource(ReleaseKey::FrameCount(2));
    step(&mut app, &[key('a', Press)]);
    step(&mut app, &[]);
    assert!(step(&mut app, &[key('a', Press)])[0].repeat);
    assert!(step(&mut app, &[]).is_empty());
    assert!(physical(&app).pressed(KeyCode::KeyA));
    assert_eq!(edges(&step(&mut app, &[])), [(KeyCode::KeyA, Released)]);
    assert_empty(&app);
}

#[test]
fn changing_a_running_timer_uses_real_time_when_virtual_time_is_paused() {
    let mut app = app();
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        10,
    )))
    .insert_resource(ReleaseKey::OnNextKey);
    app.world_mut().resource_mut::<Time<Virtual>>().pause();
    step(&mut app, &[key('b', Press)]);
    step(&mut app, &[]);
    step(&mut app, &[]);
    assert!(physical(&app).pressed(KeyCode::KeyB));
    app.insert_resource(ReleaseKey::Duration(Duration::from_millis(30)));
    assert_eq!(edges(&step(&mut app, &[])), [(KeyCode::KeyB, Released)]);
    assert_eq!(
        app.world().resource::<Time<Virtual>>().elapsed(),
        Duration::ZERO
    );
}

#[test]
fn a_chord_keeps_its_held_native_modifier_alive() {
    let mut app = app();
    step(
        &mut app,
        &[event(C::Modifier(LeftControl), M::CONTROL, Press)],
    );
    let chord = step(&mut app, &[event(C::Char('a'), M::CONTROL, Press)]);
    assert_eq!(edges(&chord), [(KeyCode::KeyA, Pressed)]);
    assert!(physical(&app).all_pressed([KeyCode::ControlLeft, KeyCode::KeyA]));
    let up = step(&mut app, &[]);
    assert_eq!(
        edges(&up),
        [(KeyCode::ControlLeft, Released), (KeyCode::KeyA, Released)]
    );
    assert_empty(&app);
}

#[test]
fn a_native_modifier_press_refreshes_other_held_native_modifiers() {
    let mut app = app();
    step(
        &mut app,
        &[event(C::Modifier(RightControl), M::CONTROL, Press)],
    );
    let shift = event(C::Modifier(LeftShift), M::CONTROL | M::SHIFT, Press);
    assert_eq!(
        edges(&step(&mut app, &[shift])),
        [(KeyCode::ShiftLeft, Pressed)]
    );
    assert!(physical(&app).all_pressed([KeyCode::ControlRight, KeyCode::ShiftLeft]));
    step(&mut app, &[]);
    assert_empty(&app);
}

#[test]
fn timer_expiry_does_not_overtake_a_queued_repeat() {
    let mut app = app();
    step(&mut app, &[key('a', Press)]);
    let shift = |kind| event(C::Modifier(LeftShift), M::SHIFT, kind);
    let down = step(&mut app, &[shift(Press), shift(Release), key('a', Repeat)]);
    assert_eq!(edges(&down), [(KeyCode::ShiftLeft, Pressed)]);
    assert!(physical(&app).pressed(KeyCode::KeyA));
    let next = step(&mut app, &[]);
    assert_eq!(
        edges(&next),
        [(KeyCode::ShiftLeft, Released), (KeyCode::KeyA, Pressed)]
    );
    assert!(next[1].repeat);
}

#[test]
fn on_next_key_supersedes_unused_standalone_modifier() {
    let mut app = app();
    app.insert_resource(ReleaseKey::OnNextKey);
    step(
        &mut app,
        &[event(C::Modifier(RightControl), M::CONTROL, Press)],
    );
    // A chord using Control keeps RightControl alive.
    let chord = step(&mut app, &[event(C::Char('a'), M::CONTROL, Press)]);
    assert_eq!(edges(&chord), [(KeyCode::KeyA, Pressed)]);
    assert!(physical(&app).all_pressed([KeyCode::ControlRight, KeyCode::KeyA]));
    // An unmodified key supersedes both KeyA and unused RightControl.
    let plain = step(&mut app, &[key('b', Press)]);
    assert_eq!(
        edges(&plain),
        [
            (KeyCode::ControlRight, Released),
            (KeyCode::KeyA, Released),
            (KeyCode::KeyB, Pressed),
        ]
    );
    assert!(!physical(&app).pressed(KeyCode::ControlRight));
    assert!(physical(&app).pressed(KeyCode::KeyB));
}

#[test]
fn reports_cannot_select_native_lifetime() {
    for reports in [
        &[key('a', Press), key('a', Repeat)][..],
        &[key('a', Repeat)],
        &[key('x', Release), key('a', Press)],
    ] {
        let mut app = app();
        let mut out: Vec<_> = reports.iter().flat_map(|&r| step(&mut app, &[r])).collect();
        out.extend(step(&mut app, &[]));
        let ups = out.iter().filter(|e| e.state == Released);
        assert!(ups.map(|e| e.key_code).eq([KeyCode::KeyA]), "{reports:?}");
        assert_empty(&app);
    }
}

#[test]
fn fully_unmapped_reports_have_no_keyboard_effect() {
    let unmapped: Vec<_> = [C::F(0), C::F(36), C::F(37), C::Null]
        .into_iter()
        .chain([C::Modifier(IsoLevel5Shift), C::Media(MediaKeyCode::Reverse)])
        .flat_map(|code| [Press, Repeat, Release].map(|kind| event(code, M::CONTROL, kind)))
        .collect();
    let mut held = app();
    held.insert_resource(ReleaseKey::OnNextKey);
    step(&mut held, &[key('a', Press)]);
    let mut raw = held
        .world()
        .resource::<Messages<KeyMessage>>()
        .get_cursor_current();
    assert!(step(&mut held, &unmapped).is_empty());
    assert!(physical(&held).get_pressed().eq([&KeyCode::KeyA]));
    assert!(logical_keys(&held).get_pressed().eq([&logical('a')]));
    assert!(raw.read(held.world().resource()).map(|m| m.0).eq(unmapped));
    // A rejected chord does not keep a timed modifier alive: only its timer's release follows.
    let mut timed = app();
    let ctrl = event(C::Modifier(RightControl), M::CONTROL, Press);
    step(&mut timed, &[ctrl]);
    let up = step(&mut timed, &[event(C::F(0), M::CONTROL, Press)]);
    assert_eq!(edges(&up), [(KeyCode::ControlRight, Released)]);
    assert_empty(&timed);
    // Nor do they make a burst: a tap among 32 of them is still down for one update.
    let mut tap = app();
    let f0 = std::iter::repeat_n(event(C::F(0), M::empty(), Press), 32);
    let burst: Vec<_> = [key('a', Press), key('a', Release)]
        .into_iter()
        .chain(f0)
        .collect();
    step(&mut tap, &burst);
    assert!(physical(&tap).pressed(KeyCode::KeyA) && logical_keys(&tap).pressed(logical('a')));
    step(&mut tap, &[]);
    assert_empty(&tap);
}
