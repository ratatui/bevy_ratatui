//! Forwards terminal keys and mouse reports to Bevy's input and [`MouseCell`]. [`TranslationPlugin`]
//! is on in [`TerminalPlugins`](crate::TerminalPlugins); opt out with
//! `TerminalPlugins.build().disable::<TranslationPlugin>()`, which also drops [`MouseCell`] and
//! focus reporting, but not the raw messages in [`event`](crate::event) or Ctrl+C handling.
//!
//! Physical and logical [`ButtonInput`](bevy::input::ButtonInput) are ready in [`InputSet::Post`]
//! and `Update` on the frame the terminal reports a press;
//! [`KeyboardInput`](bevy::input::keyboard::KeyboardInput) carries each transition and repeat.
//!
//! A tap received in one poll normally spans two updates, so state-based readers see the key down;
//! focus loss and bursts of more than 32 pending keys skip that deferral. Focus loss releases
//! every held key. Of several focus messages in one update only the last counts, so a loss
//! followed by a gain neither flushes nor releases. A live terminal delivers at most one focus
//! change per poll batch, so this matters only for focus messages the app writes itself. In
//! `PostStartup` the plugin requests focus reporting, including on a context the app inserted, and
//! seeds capabilities, so Kitty enabled on the context during `Startup` is seen.
//!
//! Terminals without key releases report a held key only as autorepeat presses: under
//! [`ReleaseKey::Immediate`] it toggles between repeats, so use a [`ReleaseKey::Duration`] longer
//! than the repeat delay for a sustained hold. Crossterm carries no scan codes, so physical
//! positions are inferred from a US layout and shifted symbols on other layouts may map to the
//! wrong [`KeyCode`].
//!
//! # Mouse
//!
//! Mouse reports need [`enable_mouse_capture`](crate::TerminalContextPlugin::enable_mouse_capture),
//! and [`MouseCell`] exists only while the session captures the mouse. Each press, release and
//! wheel step is written once, in report order, as
//! [`MouseButtonInput`](bevy::input::mouse::MouseButtonInput) and
//! [`MouseWheel`](bevy::input::mouse::MouseWheel) (one `MouseScrollUnit::Line` per step, with
//! winit's signs), and [`MouseCell`] follows the reported cell. Like a key tap, a click or drag
//! read in one poll spans two updates: the press update has the button `pressed` and
//! [`MouseCell`] on the press's cell, and the release, motion and any later reports come in the
//! next. Focus loss releases held buttons and clears [`MouseCell`].
//!
//! Where the terminal leaves the button unknown, recovery is best effort: a drag of a button not
//! held presses it, a press of a held button (its release was missed) releases it first so
//! `MouseButtonInput` stays paired, and plain motion releases every button. A release naming a
//! button that is not held releases the one held button, and none when several are held. This
//! covers a legacy X10/RXVT release, which names no button and parses as `Up(Left)`; that
//! encoding is used only without SGR (1006) mode, which crossterm enables.
//!
//! Key and mouse messages name the entity of the `PrimaryWindow` when there is one (only builds
//! with the `windowed` feature can see it), else a stand-in entity the plugin spawns.

mod keyboard_translation;
mod mapping;
mod mouse_translation;

use crate::{
    MouseCell,
    context::CrosstermContext,
    event::{FocusMessage, InputSet, KeyMessage, MouseMessage},
};
use bevy::{
    ecs::system::SystemParam,
    input::{InputPlugin, InputSystems},
    prelude::*,
    time::TimePlugin,
};
use std::time::Duration;

// Beyond this many queued events, publish the whole burst in wire order. This
// bounds latency and storage at the cost of per-tap visibility for large pastes.
const MAX_PENDING: usize = 32;

/// Translates terminal keyboard and mouse input into Bevy input and [`MouseCell`] during
/// `PreUpdate`. Plugin order does not matter: `InputPlugin` and `TimePlugin` are added in
/// [`Plugin::finish`] if no other plugin added them, so an app that calls [`App::update`] itself
/// must call [`App::finish`] first, as Bevy requires.
///
/// Migration: because they are added in `finish`, their resources (such as
/// `ButtonInput<KeyCode>` or `Time`) do not exist while plugins build. A plugin that needs them
/// during its own `build` must have the app add `InputPlugin` or `TimePlugin` explicitly before it.
pub struct TranslationPlugin;

/// The stand-in window entity for terminal input when there is no `PrimaryWindow`.
#[derive(Resource)]
struct TerminalWindow(Entity);

impl Plugin for TranslationPlugin {
    fn build(&self, app: &mut App) {
        let window = app.world_mut().spawn_empty().id();
        app.insert_resource(TerminalWindow(window))
            .add_message::<KeyMessage>()
            .add_message::<MouseMessage>()
            .add_message::<FocusMessage>()
            .init_resource::<ReleaseKey>()
            .init_resource::<Detected>()
            .add_systems(PostStartup, configure_session)
            .configure_sets(
                PreUpdate,
                (
                    InputSet::EmitBevy.before(InputSystems),
                    InputSet::Post.after(InputSystems),
                ),
            )
            .add_systems(
                PreUpdate,
                (
                    keyboard_translation::forward_keys,
                    (track_capture, mouse_translation::forward_mouse).chain(),
                )
                    .in_set(InputSet::EmitBevy),
            );
    }

    fn finish(&self, app: &mut App) {
        // Here rather than in `build`, so the app may add either plugin after this one.
        if !app.is_plugin_added::<InputPlugin>() {
            app.add_plugins(InputPlugin);
        }
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
    }
}

/// Keeps [`MouseCell`] present exactly while the context's session captures the mouse, and removes
/// it with the context. With no context ever, as when the app feeds [`MouseMessage`]s itself,
/// it leaves [`MouseCell`] to the app.
fn track_capture(
    mut commands: Commands,
    context: Option<Res<CrosstermContext>>,
    cell: Option<Res<MouseCell>>,
    mut had_context: Local<bool>,
) {
    let capture = context.as_ref().map(|context| context.mouse_enabled());
    match (capture, cell.is_some()) {
        (Some(true), false) => commands.init_resource::<MouseCell>(),
        (Some(false), true) => commands.remove_resource::<MouseCell>(),
        (None, true) if *had_context => commands.remove_resource::<MouseCell>(),
        _ => {}
    }
    *had_context = context.is_some();
}

/// The window entity terminal input names: the `PrimaryWindow` if there is one, else the stand-in.
#[derive(SystemParam)]
struct InputWindow<'w, 's> {
    stand_in: Res<'w, TerminalWindow>,
    #[cfg(feature = "windowed")]
    primary: Query<'w, 's, Entity, With<bevy::window::PrimaryWindow>>,
    #[cfg(not(feature = "windowed"))]
    primary: std::marker::PhantomData<&'s ()>,
}

impl InputWindow<'_, '_> {
    fn entity(&self) -> Entity {
        #[cfg(feature = "windowed")]
        if let Ok(primary) = self.primary.single() {
            return primary;
        }
        self.stand_in.0
    }
}

fn configure_session(context: Option<Res<CrosstermContext>>, mut detected: ResMut<Detected>) {
    if let Some(context) = context {
        if context.kitty_enabled() {
            detected.key_release = true;
        }
        // Focus reporting is optional; terminals without it simply never lose focus.
        let _ = context.enable_focus_reporting();
    }
}

/// Keyboard capabilities observed in this terminal session. Key releases are emulated with
/// [`ReleaseKey`] until the terminal reports one.
#[derive(Debug, Resource, Default, Clone, Copy, PartialEq, Eq)]
pub struct Detected {
    /// The terminal reports key releases and repeats.
    pub key_release: bool,
}

/// When to release a key on terminals without native releases. A different
/// key press supersedes the previous timer-managed non-modifier key.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReleaseKey {
    /// Release after this much real time since the last press or repeat.
    Duration(Duration),
    /// Release after this many frames, with a minimum of one.
    FrameCount(u32),
    /// Release on the next frame unless refreshed by another press or repeat.
    #[default]
    Immediate,
    /// Hold until the next key press or focus loss.
    OnNextKey,
}
