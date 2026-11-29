use bevy::{app::PluginGroupBuilder, prelude::*};

use crate::RatatuiContext;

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

/// Creates the [`RatatuiContext`] in [`ContextSystems`] unless one exists, and in terminal builds
/// removes it on [`AppExit`]. The flags apply only to a context it creates, and only in terminal
/// (non-`windowed`) builds.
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
            (move |mut commands: Commands, existing: Option<Res<RatatuiContext>>| -> Result {
                if existing.is_some() {
                    return Ok(());
                }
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
            .in_set(ContextSystems),
        );

        #[cfg(not(feature = "windowed"))]
        app.add_systems(
            Last,
            (|mut commands: Commands| commands.remove_resource::<RatatuiContext>())
                .run_if(on_message::<AppExit>),
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::schedule::{LogLevel, ScheduleBuildSettings};

    use super::*;

    #[derive(Default, Resource)]
    struct Order(Vec<&'static str>);

    fn record(label: &'static str) -> impl FnMut(ResMut<Order>) {
        move |mut order| order.0.push(label)
    }

    #[test]
    fn context_plugin_schedules_in_pre_startup_without_ambiguities() {
        let mut app = App::new();
        app.add_plugins(ContextPlugin::default())
            // Keep the test headless: never open a real terminal.
            .configure_sets(PreStartup, ContextSystems.run_if(|| false));

        let settings = ScheduleBuildSettings {
            ambiguity_detection: LogLevel::Error,
            ..default()
        };
        app.edit_schedule(PreStartup, |s| {
            s.set_build_settings(settings.clone());
        });
        app.edit_schedule(Startup, |s| {
            s.set_build_settings(settings.clone());
        });

        app.init_resource::<Order>()
            .add_systems(
                PreStartup,
                (
                    record("after").after(ContextSystems),
                    record("before").before(ContextSystems),
                    || {},
                ),
            )
            .add_systems(Startup, (record("startup"), || {}));

        app.update();

        assert!(app.world().get_resource::<RatatuiContext>().is_none());
        assert_eq!(
            app.world().resource::<Order>().0,
            ["before", "after", "startup"]
        );
    }
}
