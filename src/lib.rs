#![cfg_attr(docsrs, feature(doc_cfg))]
//! Plugins for building terminal applications with [Bevy] and [Ratatui].
//!
//! Features make backends available; the app selects exactly one plugin group. Use
//! `TerminalPlugins` for crossterm or `WindowedPlugins` for a Bevy window.
//! `RatatuiContext` is a drawing system parameter, not a resource. Use a concrete
//! `CrosstermContext` or `WindowedContext` resource for the full `Terminal` API.
//!
//! # Example
//!
//! With the default `crossterm` backend (the `windowed` one needs `DefaultPlugins` instead):
//!
//! ```rust,no_run
//! # #[cfg(feature="crossterm")]
//! # mod example {
//! use std::time::Duration;
//!
//! use bevy::{app::ScheduleRunnerPlugin, prelude::*};
//! use bevy_ratatui::{RatatuiContext, TerminalPlugins};
//!
//! fn main() {
//!     let frame_time = Duration::from_secs_f32(1. / 60.);
//!     App::new()
//!         .add_plugins((
//!             MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(frame_time)),
//!             TerminalPlugins,
//!         ))
//!         .add_systems(Update, draw_system)
//!         .run();
//! }
//!
//! fn draw_system(mut context: RatatuiContext) -> Result {
//!     context.draw(|frame| frame.render_widget("hello world, Ctrl+C quits", frame.area()))?;
//!     Ok(())
//! }
//! # }
//! ```
//!
//! See the [examples] directory for more.
//!
//! # Drawing a frame
//!
//! Call [`RatatuiContext::draw`] once per frame, from one system in `Update`
//! (or, in windowed builds, in `PostUpdate` before `TerminalSystems::Sync`). A second `draw` in the
//! same frame starts from a cleared buffer and replaces the first. To compose a frame from several
//! systems, use the concrete context to render into [`current_buffer_mut`](ratatui::Terminal::current_buffer_mut) and present
//! it once with [`apply_buffer_with_cursor`](ratatui::Terminal::apply_buffer_with_cursor), as the
//! [multi_draw example] does.
//!
//! # Input forwarding
//!
//! Terminal input can be forwarded to Bevy's input system; see the `translation` module.
//!
//! [Bevy]: https://bevyengine.org
//! [Ratatui]: https://ratatui.rs
//! [examples]: https://github.com/ratatui/bevy_ratatui/tree/main/examples
//! [multi_draw example]: https://github.com/ratatui/bevy_ratatui/blob/main/examples/multi_draw.rs

#[cfg(not(any(feature = "crossterm", feature = "windowed")))]
compile_error!(
    "bevy_ratatui requires at least one backend feature: enable `crossterm` or `windowed`."
);

#[cfg(feature = "crossterm")]
mod crossterm_context;
mod ratatui_plugin;
#[cfg(feature = "windowed")]
mod windowed_context;

#[cfg(feature = "crossterm")]
pub use crossterm_context::{
    TerminalContextPlugin, TerminalPlugins, context::CrosstermContext, crossterm, event,
    translation,
};
pub use ratatui_plugin::{ContextSystems, RatatuiContext};
#[cfg(feature = "windowed")]
pub use windowed_context::{
    WindowedContextPlugin, WindowedPlugins, context::WindowedContext, windowed,
};
pub mod context {
    pub use crate::ContextSystems;
    #[cfg(feature = "crossterm")]
    pub use crate::{CrosstermContext, TerminalContextPlugin};
    #[cfg(feature = "windowed")]
    pub use crate::{WindowedContext, WindowedContextPlugin};
}
