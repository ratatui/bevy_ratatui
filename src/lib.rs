#![cfg_attr(docsrs, feature(doc_cfg))]
//! Plugins for building terminal applications with [Bevy] and [Ratatui].
//!
//! # Example
//!
//! With the default `crossterm` backend (the `windowed` one needs `DefaultPlugins` instead):
//!
//! ```rust,no_run
//! use std::time::Duration;
//!
//! use bevy::{app::ScheduleRunnerPlugin, prelude::*};
//! use bevy_ratatui::{RatatuiContext, RatatuiPlugins};
//!
//! fn main() {
//!     let frame_time = Duration::from_secs_f32(1. / 60.);
//!     App::new()
//!         .add_plugins((
//!             MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(frame_time)),
//!             RatatuiPlugins,
//!         ))
//!         .add_systems(Update, draw_system)
//!         .run();
//! }
//!
//! fn draw_system(mut context: ResMut<RatatuiContext>) -> Result {
//!     context.draw(|frame| frame.render_widget("hello world, Ctrl+C quits", frame.area()))?;
//!     Ok(())
//! }
//! ```
//!
//! See the [examples] directory for more.
//!
//! # Drawing a frame
//!
//! Call [`draw`](ratatui::Terminal::draw) on the context once per frame, from one system in `Update`
//! (or, in windowed builds, in `PostUpdate` before `TerminalSystems::Sync`). A second `draw` in the
//! same frame starts from a cleared buffer and replaces the first. To compose a frame from several
//! systems, render into [`current_buffer_mut`](ratatui::Terminal::current_buffer_mut) and present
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
pub use crossterm_context::{crossterm, event, translation};
#[cfg(feature = "windowed")]
pub use windowed_context::windowed;

/// The terminal context resource: `WindowedContext` when the `windowed` feature is enabled
/// anywhere in the build, and `CrosstermContext` otherwise.
#[cfg(not(feature = "windowed"))]
#[cfg_attr(docsrs, doc(auto_cfg = false))]
#[doc(inline)]
pub use crossterm_context::context::CrosstermContext as RatatuiContext;
pub use ratatui_plugin::{ContextSystems, RatatuiPlugins};
/// The terminal context resource: `WindowedContext` when the `windowed` feature is enabled
/// anywhere in the build, and `CrosstermContext` otherwise.
#[cfg(feature = "windowed")]
#[cfg_attr(docsrs, doc(auto_cfg = false))]
#[doc(inline)]
pub use windowed_context::context::WindowedContext as RatatuiContext;

pub mod context {
    #[cfg(feature = "crossterm")]
    pub use super::crossterm_context::context::CrosstermContext;
    pub use super::ratatui_plugin::{ContextPlugin, ContextSystems};
    #[cfg(feature = "windowed")]
    pub use super::windowed_context::context::WindowedContext;
}
