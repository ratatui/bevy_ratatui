#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]
// These lints deny the listed panicking constructs in library code (not every possible panic);
// `dbg_macro` and the print lints are here because stray output corrupts the terminal (deliberate
// writes to `stderr()` stay allowed), and `mem_forget` because a forgotten terminal leaks its cell
// buffers on every stale drop. `unused_must_use` keeps an ignored `Result` visible, and
// `allow_attributes_without_reason` makes every local `#[allow]` say why; any of them needs
// review. The crate root covers only this library: examples, integration and doc tests are other
// crates, and `cfg(test)` builds (unit tests) are exempt from the denies, not from `forbid`.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::dbg_macro,
        clippy::mem_forget,
        unused_must_use,
        clippy::string_slice,
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::exit,
        clippy::panic_in_result_fn,
        clippy::fallible_impl_from,
        clippy::allow_attributes_without_reason
    )
)]
//! Plugins for building terminal applications with [Bevy] and [Ratatui].
//!
//! Features make backends available; the app selects exactly one plugin group. Use
//! `TerminalPlugins` for crossterm or `WindowedPlugins` for a Bevy window.
//! `RatatuiContext` is a drawing system parameter, not a resource. Use a concrete
//! `CrosstermContext` (its session, suspended and resumed in place) or `WindowedContext` (the
//! full `Terminal` API) resource for more.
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
//! systems, render into the buffer that `CrosstermContext::frame_buffer` lends and present it
//! once with `CrosstermContext::present_buffer` (with a `WindowedContext`, `Terminal`'s
//! `current_buffer_mut` and `apply_buffer_with_cursor`), as the [multi_draw example] does.
//!
//! # Input
//!
//! Both backends feed Bevy's own input types, so one input system in `Update` serves either:
//! `ButtonInput<KeyCode>`, `ButtonInput<Key>`, `KeyboardInput`, `ButtonInput<MouseButton>`,
//! `MouseButtonInput`, `MouseWheel`, and [`MouseCell`], the terminal cell under the mouse. A window
//! gets Bevy's input from Bevy, and [`MouseCell`] from `WindowedPlugin`. In a terminal,
//! `TerminalPlugins` forwards keys (opt out with `.build().disable::<TerminalKeysPlugin>()` to keep
//! only the raw messages of the `event` module), and the opt-in `TerminalMousePlugin` captures and
//! forwards the mouse. A terminal wheel step is ±1 `Line`, while a window forwards winit's deltas.
//! Plugin order does not matter; a loop that calls `App::update` itself calls `App::finish` first.
//! See the `translation` module for how terminal reports map to Bevy input.
//!
//! Messages carry transitions: count presses from `KeyboardInput` or `MouseButtonInput` with
//! `ButtonState::Pressed`, and filter `!repeat` to skip the repeats a terminal reports or this
//! crate recognizes. `ButtonInput` is the state after this update, so a press and release in one
//! update set `just_pressed` but never `pressed`.
//!
//! On terminals without key releases (no Kitty protocol, for example xterm), a held key turns off
//! and on at each repeat gap under the default `ReleaseKey::Immediate`, and an autorepeat after
//! that release is a new press: for steady holds, use a `ReleaseKey::Duration` longer than the
//! repeat delay, or the Kitty protocol. Whether a key waits for its release is fixed at its press.
//! Without scan codes, releases pair with presses by inferred US-layout position (issue #125).
//!
//! [Bevy]: https://bevyengine.org
//! [Ratatui]: https://ratatui.rs
//! [examples]: https://github.com/ratatui/bevy_ratatui/tree/main/examples
//! [multi_draw example]: https://github.com/ratatui/bevy_ratatui/blob/main/examples/multi_draw.rs

#[cfg(not(any(feature = "crossterm", feature = "windowed")))]
compile_error!(
    "bevy_ratatui requires at least one backend feature: enable `crossterm` or `windowed`."
);

// Compiles the migration guide's `after` snippets as doctests; they use both backends.
#[cfg(all(doctest, feature = "crossterm", feature = "windowed"))]
#[doc = include_str!("../MIGRATION.md")]
struct MigrationGuide;

#[cfg(feature = "crossterm")]
mod crossterm_context;
mod ratatui_plugin;
#[cfg(feature = "windowed")]
mod windowed_context;

#[cfg(feature = "crossterm")]
pub use crossterm_context::{
    TerminalContextPlugin, TerminalPlugins,
    context::{CrosstermContext, TerminalMode},
    crossterm, event,
    translation::{
        self, keyboard_translation::TerminalKeysPlugin, mouse_translation::TerminalMousePlugin,
    },
};
pub use ratatui_plugin::{ContextSystems, RatatuiContext};
#[cfg(feature = "windowed")]
pub use windowed_context::{
    WindowedContextPlugin, WindowedPlugins, context::WindowedContext, windowed,
};

/// The terminal cell under the mouse, or `None` when it is over no cell, updated in `PreUpdate`.
/// It is sampled once per update, not per click: a button message carries no cell.
///
/// In a window, `WindowedPlugin` inserts it and samples it in `WindowedSystems` from the pointer
/// and the last completed UI layout. It is `None` while the terminal view is hidden, transparent,
/// not drawn, or off its camera, and when the pointer is outside the visible terminal. Occlusion by
/// other UI nodes is not checked, and the view is assumed to keep its default image box and
/// orientation.
///
/// In a terminal, only `TerminalMousePlugin` inserts it, as it builds: without that plugin,
/// `Res<MouseCell>` fails with Bevy's missing-resource error. It holds the cell of the last mouse
/// report, and is set to `None` on focus loss and when the session ends or another replaces it.
/// Terminals do not report the mouse leaving, so the cell can be stale. In the update a terminal
/// `Down` report is `just_pressed`, it is that report's cell (the last one's, if a burst or a focus
/// loss's update holds several); after such an update, the final cell (`None` after focus loss)
/// follows an update later.
///
/// A window click whose press and release land in one frame is only `just_pressed` in
/// `ButtonInput<MouseButton>`, so act on `pressed || just_pressed` to see it.
#[derive(bevy::prelude::Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseCell(pub Option<ratatui::layout::Position>);
