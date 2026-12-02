//! Forwards terminal input to Bevy's input types: keys with [`TranslationPlugin`], which is on in
//! [`TerminalPlugins`](crate::TerminalPlugins), and the mouse with the opt-in
//! [`TerminalMousePlugin`]. Opting out with `TerminalPlugins.build().disable::<TranslationPlugin>()`
//! keeps the raw messages in [`event`](crate::event) and Ctrl+C handling.
//!
//! Physical and logical [`ButtonInput`](bevy::input::ButtonInput) are ready in [`InputSet::Post`]
//! and `Update` on the frame the terminal reports a press;
//! [`KeyboardInput`](bevy::input::keyboard::KeyboardInput) carries each transition and repeat.
//!
//! A tap received in one poll normally spans two updates, so state-based readers see the key down;
//! focus loss and bursts of more than 32 pending keys skip that deferral. Focus loss releases
//! every held key and button; of several focus messages in one update only the last counts. Both
//! plugins turn on focus reporting for each session, including a context the app inserted. In
//! `PostStartup` [`TranslationPlugin`] seeds [`Detected`], so Kitty enabled during `Startup` is seen.
//!
//! Terminals without key releases report a held key only as autorepeat presses: under
//! [`ReleaseKey::Immediate`] it toggles between repeats, so use a [`ReleaseKey::Duration`] longer
//! than the repeat delay for a sustained hold. Crossterm carries no scan codes, so physical
//! positions are inferred from a US layout and shifted symbols on other layouts may map to the
//! wrong [`KeyCode`].
//!
//! # Mouse
//!
//! Each press, release and wheel step is written once, in report order, as
//! [`MouseButtonInput`](bevy::input::mouse::MouseButtonInput) and
//! [`MouseWheel`](bevy::input::mouse::MouseWheel) (one `MouseScrollUnit::Line` per step, with
//! winit's signs), and [`MouseCell`] follows the reported cell. Like a key tap, a click or drag
//! read in one poll spans two updates: the press update has the button `pressed` and
//! [`MouseCell`] on the press's cell, and the release, motion and later reports come in the next.
//!
//! Where the terminal leaves the button unknown, recovery is best effort: a drag of a button not
//! held presses it, a press of a held button (its release was missed) releases it first so
//! `MouseButtonInput` stays paired, and plain motion releases every button. A release naming a
//! button that is not held releases the one held button, and none when several are held. This
//! covers a legacy X10/RXVT release, which names no button and parses as `Up(Left)`.
//!
//! Key and mouse messages name the entity of the `PrimaryWindow` when there is one (only builds
//! with the `windowed` feature can see it), else a stand-in entity.
//!
//! # Plugin order
//!
//! Both plugins add `InputPlugin` and `TimePlugin` in [`Plugin::finish`] if absent, so plugin order
//! does not matter, but their resources do not exist while plugins build: a plugin that needs them
//! in its own `build` must have the app add them first. An app that calls [`App::update`] itself
//! must call [`App::finish`] first, as `App::run` does.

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

/// Translates terminal keys into Bevy keyboard input during `PreUpdate`.
pub struct TranslationPlugin;

impl Plugin for TranslationPlugin {
    fn build(&self, app: &mut App) {
        build_shared(app);
        app.add_message::<KeyMessage>()
            .init_resource::<ReleaseKey>()
            .init_resource::<Detected>()
            .add_systems(PostStartup, seed_detected)
            .add_systems(
                PreUpdate,
                keyboard_translation::forward_keys.in_set(InputSet::EmitBevy),
            );
    }

    fn finish(&self, app: &mut App) {
        finish_shared(app);
    }
}

/// Terminal mouse input as Bevy input, with or without [`TranslationPlugin`]. It inserts
/// [`MouseCell`] as it builds, captures the mouse for every session from its first update
/// (including one the app inserts, as on resuming from a suspend), and forwards [`MouseMessage`]s
/// in `PreUpdate`. When the session ends or another replaces it, held buttons are released,
/// staged reports dropped and [`MouseCell`] set to `None`. Without it, a terminal app gets no
/// mouse capture, Bevy mouse input or [`MouseCell`].
pub struct TerminalMousePlugin;

impl Plugin for TerminalMousePlugin {
    fn build(&self, app: &mut App) {
        build_shared(app);
        app.add_message::<MouseMessage>()
            .init_resource::<MouseCell>()
            .add_systems(
                PreUpdate,
                mouse_translation::forward_mouse.in_set(InputSet::EmitBevy),
            );
    }

    fn finish(&self, app: &mut App) {
        finish_shared(app);
    }
}

/// The stand-in window entity for terminal input when there is no `PrimaryWindow`.
#[derive(Resource)]
struct TerminalWindow(Entity);

/// What both plugins need, added by whichever builds first.
fn build_shared(app: &mut App) {
    if app.world().contains_resource::<TerminalWindow>() {
        return;
    }
    let window = app.world_mut().spawn_empty().id();
    app.insert_resource(TerminalWindow(window))
        .add_message::<FocusMessage>()
        .configure_sets(
            PreUpdate,
            (
                InputSet::EmitBevy.before(InputSystems),
                InputSet::Post.after(InputSystems),
            ),
        )
        .add_systems(PreUpdate, report_focus.in_set(InputSet::EmitBevy));
}

/// Adds the plugins both need here rather than in `build`, so the app may add them afterwards.
fn finish_shared(app: &mut App) {
    if !app.is_plugin_added::<InputPlugin>() {
        app.add_plugins(InputPlugin);
    }
    if !app.is_plugin_added::<TimePlugin>() {
        app.add_plugins(TimePlugin);
    }
}

/// Turns on focus reporting once for each new session. It is optional: terminals without it
/// simply never lose focus.
fn report_focus(context: Option<Res<CrosstermContext>>, mut seen: Local<Option<u64>>) {
    if let Some(context) = context
        && let Some(id) = context.active_id()
        && seen.replace(id) != Some(id)
    {
        let _ = context.enable_focus_reporting();
    }
}

fn seed_detected(context: Option<Res<CrosstermContext>>, mut detected: ResMut<Detected>) {
    if context.is_some_and(|context| context.kitty_enabled()) {
        detected.key_release = true;
    }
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
