use bevy::{ecs::system::SystemParam, prelude::*};
use ratatui::{CompletedFrame, Frame};

/// Draw with either group's concrete context, without owning a second session.
///
/// It borrows every compiled context type mutably, present or not, so a system that takes it
/// cannot also take `Res` or `ResMut` of `CrosstermContext` or `WindowedContext`. For more of the
/// `Terminal` API than [`draw`](Self::draw), use the concrete context instead.
#[derive(SystemParam)]
pub struct RatatuiContext<'w> {
    #[cfg(feature = "crossterm")]
    terminal: Option<ResMut<'w, crate::CrosstermContext>>,
    #[cfg(feature = "windowed")]
    windowed: Option<ResMut<'w, crate::WindowedContext>>,
}

impl RatatuiContext<'_> {
    /// Render one frame. Exactly one backend context must exist. Errors are Bevy errors; for the
    /// backend's own error type, draw through the concrete context.
    ///
    /// With the terminal backend, the session must be active when `draw` starts. If a panic hook
    /// ends it while `render` runs (another thread panics and the app catches it), nothing of the
    /// frame is written and `draw` returns an error.
    pub fn draw(&mut self, render: impl FnOnce(&mut Frame)) -> Result<CompletedFrame<'_>> {
        #[cfg(all(feature = "crossterm", feature = "windowed"))]
        if self.terminal.is_some() && self.windowed.is_some() {
            return Err("multiple Ratatui contexts: use one backend per app".into());
        }
        #[cfg(feature = "crossterm")]
        if let Some(ctx) = &mut self.terminal {
            if ctx.active_id().is_none() {
                return Err("terminal session is not active".into());
            }
            return Ok(ctx.draw(render)?);
        }
        #[cfg(feature = "windowed")]
        if let Some(ctx) = &mut self.windowed {
            return Ok(ctx.draw(render)?);
        }
        Err("no Ratatui context".into())
    }
}

/// How many backend context plugins the app has, counted as each (a unique plugin) builds.
#[derive(Resource, Default)]
pub(crate) struct ContextPlugins(pub(crate) u8);

impl ContextPlugins {
    /// The setup systems' first step, so both backends fail before either context exists.
    pub(crate) fn check(&self) -> Result {
        const BOTH: &str = "both TerminalContextPlugin and WindowedContextPlugin are added: \
                            add one backend's plugins per app";
        if self.0 > 1 {
            return Err(BOTH.into());
        }
        Ok(())
    }
}

/// The `PreStartup` set in which the selected plugin creates its context.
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
/// With the windowed backend, `TerminalRenderConfig` exists only if `WindowedPlugin` was added
/// before the context was inserted, and `TerminalTexture` only if `Assets<Image>` also existed
/// then (as with `DefaultPlugins`, or `AssetPlugin` plus `init_asset::<Image>()`).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ContextSystems;
