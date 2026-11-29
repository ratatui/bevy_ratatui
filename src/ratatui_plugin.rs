use bevy::{app::PluginGroupBuilder, prelude::*};

#[cfg(not(feature = "windowed"))]
use bevy::{app::MainScheduleOrder, ecs::schedule::ScheduleLabel};

use crate::RatatuiContext;

#[cfg(not(feature = "windowed"))]
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct TerminalCleanup;

/// This crate's plugins: [`ContextPlugin`] and the selected backend's event or window plugins.
///
/// ```rust
/// use bevy::prelude::*;
/// use bevy_ratatui::RatatuiPlugins;
///
/// App::new().add_plugins(RatatuiPlugins::default());
/// ```
///
/// When the `windowed` feature is enabled anywhere in the build, the group adds only
/// `WindowedPlugin` and [`ContextPlugin`], and the three flags below have no effect.
pub struct RatatuiPlugins {
    /// Enable the Kitty keyboard protocol if the terminal supports it.
    pub enable_kitty_protocol: bool,
    /// Capture the mouse (requires the `mouse` feature).
    pub enable_mouse_capture: bool,
    /// Forward terminal input to Bevy's input system (requires the `keyboard` feature).
    pub enable_input_forwarding: bool,
}

impl Default for RatatuiPlugins {
    fn default() -> Self {
        Self {
            enable_kitty_protocol: true,
            enable_mouse_capture: false,
            enable_input_forwarding: false,
        }
    }
}

impl PluginGroup for RatatuiPlugins {
    fn build(self) -> PluginGroupBuilder {
        let builder = PluginGroupBuilder::start::<Self>();
        #[cfg(feature = "windowed")]
        let builder = builder.add(crate::windowed::WindowedPlugin);
        #[cfg(not(feature = "windowed"))]
        let builder = builder.add(crate::event::EventPlugin::default());
        #[cfg(all(feature = "keyboard", not(feature = "windowed")))]
        let builder = {
            let builder = builder.add(crate::translation::TranslationPlugin);
            if self.enable_input_forwarding {
                builder
            } else {
                builder.disable::<crate::translation::TranslationPlugin>()
            }
        };
        builder.add(ContextPlugin {
            enable_kitty_protocol: self.enable_kitty_protocol,
            enable_mouse_capture: self.enable_mouse_capture,
        })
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

/// Creates the [`RatatuiContext`] in [`ContextSystems`] unless one exists. In terminal builds,
/// it removes the context on [`AppExit`] after `Last` (or in `Last` without a main schedule
/// order). The flags apply only to terminal contexts this plugin creates.
pub struct ContextPlugin {
    /// Enable the Kitty keyboard protocol if the terminal supports it.
    pub enable_kitty_protocol: bool,
    /// Capture the mouse (requires the `mouse` feature).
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
        #[cfg(not(feature = "windowed"))]
        let kitty = self.enable_kitty_protocol;
        #[cfg(all(not(feature = "windowed"), feature = "mouse"))]
        let mouse = self.enable_mouse_capture;

        app.add_systems(
            PreStartup,
            (move |mut commands: Commands| -> Result {
                let context = RatatuiContext::init()?;
                #[cfg(not(feature = "windowed"))]
                if kitty {
                    let _ = context.enable_kitty_protocol();
                }
                #[cfg(all(not(feature = "windowed"), feature = "mouse"))]
                if mouse {
                    context.enable_mouse_capture()?;
                }
                commands.insert_resource(context);
                Ok(())
            })
            .run_if(not(resource_exists::<RatatuiContext>))
            .in_set(ContextSystems),
        );

        #[cfg(not(feature = "windowed"))]
        let cleanup = if let Some(mut order) =
            app.world_mut().get_resource_mut::<MainScheduleOrder>()
            && order.labels.contains(&Last.intern())
        {
            order.insert_after(Last, TerminalCleanup);
            TerminalCleanup.intern()
        } else {
            Last.intern()
        };
        #[cfg(not(feature = "windowed"))]
        app.insert_resource(crate::crossterm_context::event::ManagedTerminal)
            .add_systems(
                cleanup,
                (|mut commands: Commands| commands.remove_resource::<RatatuiContext>())
                    .run_if(on_message::<AppExit>),
            );
    }
}
