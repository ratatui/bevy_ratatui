pub mod context;
pub mod plugin;

use crate::{WindowedContext, ratatui_plugin::*};
use bevy::{app::PluginGroupBuilder, prelude::*};

/// Install the window renderer and its context.
pub struct WindowedPlugins;

impl PluginGroup for WindowedPlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(plugin::WindowedPlugin)
            .add(WindowedContextPlugin)
    }
}

/// Create the windowed context in [`crate::ContextSystems`] unless the app supplied one. With the
/// terminal backend's plugin or context also in the app, setup fails without creating one.
pub struct WindowedContextPlugin;

impl Plugin for WindowedContextPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut().get_resource_or_init::<ContextPlugins>().0 += 1;
        app.add_systems(
            PreStartup,
            (|mut commands: Commands, setup: Setup<WindowedContext>| -> Result {
                if setup.create()? {
                    commands.insert_resource(WindowedContext::init()?);
                }
                Ok(())
            })
            .in_set(crate::ContextSystems),
        );
    }
}

/// The windowed backend: the plugin, the backend the context draws into, and the renderer's
/// configuration and inspection types.
///
/// See [`WindowedPlugin`](windowed::WindowedPlugin) for when to draw. The context also carries
/// the renderer's components: configure it through its
/// [`TerminalRenderConfig`](windowed::TerminalRenderConfig) in `Startup` or later, and read what
/// was drawn from its [`TerminalTexture`](windowed::TerminalTexture):
///
/// ```no_run
/// use bevy::prelude::*;
/// use bevy_ratatui::{WindowedContext, WindowedPlugins, windowed::*};
///
/// fn larger_text(mut config: Single<&mut TerminalRenderConfig, With<WindowedContext>>) {
///     config.sizing = TerminalSizing::font(24.0);
/// }
///
/// App::new()
///     .add_plugins((DefaultPlugins, WindowedPlugins))
///     .add_systems(Startup, larger_text);
/// ```
pub mod windowed {
    pub use super::plugin::{WindowedPlugin, WindowedSystems};
    /// The backend the windowed context draws into.
    pub use bevy_terminal_ratatui::RatatuiBackend;
    /// Renderer configuration and inspection types for the windowed terminal.
    pub use bevy_terminal_ratatui::prelude::{
        BlinkConfig, CellGeometry, CursorConfig, CursorStyle, FontFaces, FontHinting, FontSource,
        GridSize, RasterConfig, TerminalFailure, TerminalGeometry, TerminalRenderConfig,
        TerminalSizing, TerminalStats, TerminalStatus, TerminalSystems, TerminalTexture,
        TerminalTheme,
    };
    /// The grid the backend draws into, as [`RatatuiBackend::grid`] returns it, and its cells.
    pub use bevy_terminal_ratatui::prelude::{
        CellOccupancy, CellPosition, StyleFlags, TerminalCell, TerminalColor, TerminalGrid,
        TerminalStyle,
    };
}
