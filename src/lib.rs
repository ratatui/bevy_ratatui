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
//! # Input
//!
//! Both backends feed Bevy's own input types: `ButtonInput<KeyCode>`, `ButtonInput<Key>`,
//! `KeyboardInput`, `ButtonInput<MouseButton>`, `MouseButtonInput` and `MouseWheel`. They also
//! feed [`MouseCell`], the terminal cell under the mouse (in a terminal, it exists only while the
//! mouse is captured). So one input system, read in `Update`, serves both backends. A window gets
//! this from Bevy. In a terminal, `TerminalPlugins` forwards it with its `TranslationPlugin`,
//! which is on by default. To keep only the raw crossterm messages of the `event` module, opt out
//! with `TerminalPlugins.build().disable::<TranslationPlugin>()`. Plugin order does not matter.
//! See the `translation` module for how terminal reports map to Bevy input.
//!
//! Messages carry transitions: count presses from `KeyboardInput` or `MouseButtonInput` with
//! `ButtonState::Pressed`. `ButtonInput` is the state after this update, so a press and release
//! in one update set `just_pressed` but never `pressed`. No button or wheel message carries a
//! cell; read [`MouseCell`] for where the mouse is now.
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

/// The terminal cell under the mouse, or `None` when it is over no cell, updated in `PreUpdate`.
///
/// In a window, `WindowedPlugin` samples it in `WindowedSystems` from the pointer and the last
/// completed UI layout. It is `None` while the terminal view is hidden, transparent, not drawn,
/// or off its camera, and when the pointer is outside the visible terminal. Occlusion by other UI
/// nodes is not checked, and the view is assumed to keep its default image box and orientation.
///
/// In a terminal, the resource exists only while the session captures the mouse:
/// `TranslationPlugin` inserts it in `PreUpdate` once it sees capture on (from the first update,
/// not during startup) and removes it when capture ends or the context is removed. So
/// `Res<MouseCell>` without capture fails with Bevy's missing-resource error; read
/// `Option<Res<MouseCell>>` where capture is optional. It holds the cell of the last mouse report
/// and is cleared on focus loss and when a new session replaces the context. Terminals do not
/// report the mouse leaving, so the cell can be stale.
///
/// The cell is reconciled with the session at the start of each update, in `PreUpdate`: enabling
/// capture or ending the session mid-frame shows from the next update, and an `App` kept after
/// [`AppExit`](bevy::app::AppExit) may still hold the cell. With no context ever, as when the app
/// writes `MouseMessage`s itself, the plugin leaves `MouseCell` to the app.
///
/// A window click whose press and release land in one frame is only `just_pressed` in
/// `ButtonInput<MouseButton>`, so act on `pressed || just_pressed` to see it, as the mouse example
/// paints.
#[derive(bevy::prelude::Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseCell(pub Option<ratatui::layout::Position>);
