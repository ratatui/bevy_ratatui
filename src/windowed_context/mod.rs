pub mod context;
pub mod plugin;

use bevy::{app::PluginGroupBuilder, prelude::*};

use crate::{context::ContextPlugin, ratatui_plugin::Backend};
use context::WindowedContext;

impl Backend for WindowedContext {
    /// Also adds the terminal plugins of a build with the `crossterm` feature, disabled, so the
    /// group can be configured the same way in every build.
    fn add_plugins(group: PluginGroupBuilder) -> PluginGroupBuilder {
        #[cfg(feature = "crossterm")]
        let group = crate::crossterm_context::add_disabled(group);
        group.add(plugin::WindowedPlugin)
    }

    fn create(plugin: &ContextPlugin) -> Result<Self> {
        if *plugin != ContextPlugin::default() {
            warn!("ContextPlugin's terminal options have no effect with the windowed backend");
        }
        Self::init()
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
/// use bevy_ratatui::{RatatuiContext, RatatuiPlugins, windowed::*};
///
/// fn larger_text(mut config: Single<&mut TerminalRenderConfig, With<RatatuiContext>>) {
///     config.sizing = TerminalSizing::font(24.0);
/// }
///
/// App::new()
///     .add_plugins((DefaultPlugins, RatatuiPlugins))
///     .add_systems(Startup, larger_text);
/// ```
pub mod windowed {
    pub use super::plugin::{WindowedCursor, WindowedPlugin, WindowedSystems};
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
