use bevy::{app::PluginGroupBuilder, prelude::*};

use crate::RatatuiContext;

/// What each backend's context supplies; [`RatatuiContext`] picks the one in use.
pub(crate) trait Backend: Sized {
    /// Adds the backend's members of [`RatatuiPlugins`].
    fn add_plugins(group: PluginGroupBuilder) -> PluginGroupBuilder;
    /// Creates the context that [`ContextPlugin`] inserts.
    fn create(plugin: &ContextPlugin) -> Result<Self>;
    /// Adds the backend's other [`ContextPlugin`] systems.
    fn build(_app: &mut App) {}
}

/// This crate's plugins: [`ContextPlugin`] and the backend's event or window plugins. Configure
/// them as any Bevy group, e.g. `RatatuiPlugins.set(ContextPlugin { enable_mouse_capture: true,
/// ..default() })`. Every member compiled into a build is in the group, so naming one never
/// panics:
///
/// | Features | Context | Enabled | Disabled |
/// |---|---|---|---|
/// | `crossterm` | `CrosstermContext` | `EventPlugin`, `ContextPlugin` | `TranslationPlugin` |
/// | `windowed` | `WindowedContext` | `WindowedPlugin`, `ContextPlugin` | |
/// | both | `WindowedContext` | `WindowedPlugin`, `ContextPlugin` | `EventPlugin`, `TranslationPlugin` |
///
/// `.set` replaces a member's settings and keeps it enabled or disabled; only `.enable` turns a
/// disabled member on. An enabled terminal member never touches the terminal without a
/// `CrosstermContext`, but still handles messages the app writes.
///
/// ```rust
/// use bevy::prelude::*;
/// use bevy_ratatui::RatatuiPlugins;
///
/// App::new().add_plugins(RatatuiPlugins);
/// ```
pub struct RatatuiPlugins;

impl PluginGroup for RatatuiPlugins {
    fn build(self) -> PluginGroupBuilder {
        RatatuiContext::add_plugins(PluginGroupBuilder::start::<Self>())
            .add(ContextPlugin::default())
    }
}

/// The `PreStartup` set in which [`ContextPlugin`] creates the [`RatatuiContext`].
///
/// The context is inserted with `Commands`, so after successful setup and `PreStartup`'s final
/// deferred flush it is available from `Startup` on. With `auto_insert_apply_deferred` off, a
/// `PreStartup` reader `.after(ContextSystems)` needs an [`ApplyDeferred`] after setup.
///
/// One already in the world when this set runs is kept: insert it with `App::insert_resource`
/// after adding the plugins, or from a system `.before(ContextSystems)` (with `Commands`, followed
/// by an [`ApplyDeferred`] if `auto_insert_apply_deferred` is off). Initial `OnEnter` systems run
/// before `PreStartup`, so they need a context inserted before `App::run`.
///
/// In windowed builds, `TerminalRenderConfig` exists only if `WindowedPlugin` was added before the
/// context was inserted, and `TerminalTexture` only if `Assets<Image>` also existed then (as with
/// `DefaultPlugins`, or `AssetPlugin` plus `init_asset::<Image>()`).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ContextSystems;

/// Creates the [`RatatuiContext`] in [`ContextSystems`] unless one exists, and in terminal builds
/// removes it, ending the session, in [`bevy::app::OnAppExitSystems`]: following Bevy's
/// convention, write [`AppExit`] before that set. The flags apply only to a context it creates, in
/// terminal builds; in windowed builds it logs a warning when it creates the context with flags
/// that differ from the defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextPlugin {
    /// Enable the Kitty keyboard protocol if the terminal supports it.
    pub enable_kitty_protocol: bool,
    /// Capture the mouse.
    pub enable_mouse_capture: bool,
}

impl Default for ContextPlugin {
    fn default() -> Self {
        Self {
            enable_kitty_protocol: true,
            enable_mouse_capture: false,
        }
    }
}

impl Plugin for ContextPlugin {
    fn build(&self, app: &mut App) {
        let plugin = *self;
        app.add_systems(
            PreStartup,
            (move |mut commands: Commands| -> Result {
                commands.insert_resource(RatatuiContext::create(&plugin)?);
                Ok(())
            })
            .run_if(not(resource_exists::<RatatuiContext>))
            .in_set(ContextSystems),
        );
        RatatuiContext::build(app);
    }
}
