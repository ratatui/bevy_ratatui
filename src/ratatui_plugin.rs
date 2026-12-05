use bevy::ecs::change_detection::Tick;
use bevy::ecs::system::{SystemAccess, SystemMeta, SystemParam, SystemParamValidationError};
use bevy::ecs::world::unsafe_world_cell::UnsafeWorldCell;
use bevy::prelude::*;
use ratatui::{CompletedFrame, Frame};

/// Draw with either group's concrete context, without owning a second session.
///
/// A system that takes it is skipped, as with Bevy's `Single`, while no context exists (before
/// setup, or while suspended), so it needs no run condition.
///
/// It borrows every compiled context type mutably, present or not, so a system that takes it
/// cannot also take `Res` or `ResMut` of `CrosstermContext` or `WindowedContext`. For more of the
/// `Terminal` API than [`draw`](Self::draw), use the concrete context instead.
pub struct RatatuiContext<'w>(Contexts<'w>);

/// `pub` only as `RatatuiContext`'s state; this module is private.
#[derive(SystemParam)]
pub struct Contexts<'w> {
    #[cfg(feature = "crossterm")]
    terminal: Option<ResMut<'w, crate::CrosstermContext>>,
    #[cfg(feature = "windowed")]
    windowed: Option<ResMut<'w, crate::WindowedContext>>,
}

// SAFETY: each method forwards to `Contexts`, whose derived impl declares the access its
// `get_param` uses; the only addition, the skip, reads the values `Contexts` returned.
unsafe impl SystemParam for RatatuiContext<'_> {
    type State = <Contexts<'static> as SystemParam>::State;
    type Item<'w, 's> = RatatuiContext<'w>;

    fn init_state(world: &mut World) -> Self::State {
        Contexts::init_state(world)
    }

    fn init_access(s: &Self::State, m: &mut SystemMeta, a: &mut SystemAccess, w: &mut World) {
        Contexts::init_access(s, m, a, w);
    }

    unsafe fn get_param<'w>(
        state: &mut Self::State,
        meta: &SystemMeta,
        world: UnsafeWorldCell<'w>,
        tick: Tick,
    ) -> Result<RatatuiContext<'w>, SystemParamValidationError> {
        // SAFETY: the caller upholds this for our access, which is exactly `Contexts`'s.
        let contexts = unsafe { Contexts::get_param(state, meta, world, tick) }?;
        #[rustfmt::skip]
        let any = [
            #[cfg(feature = "crossterm")] contexts.terminal.is_some(),
            #[cfg(feature = "windowed")] contexts.windowed.is_some(),
        ].contains(&true);
        match any {
            true => Ok(RatatuiContext(contexts)),
            false => Err(SystemParamValidationError::skipped::<Self>(
                "no Ratatui context",
            )),
        }
    }
}

impl RatatuiContext<'_> {
    /// Render one frame. Two backend contexts at once are an error. Errors are Bevy errors; for
    /// the backend's own error type, draw through the concrete context.
    ///
    /// With the terminal backend, the session must be active when `draw` starts. If a panic hook
    /// ends it while `render` runs (another thread panics and the app catches it), nothing of the
    /// frame is written and `draw` returns an error.
    pub fn draw(&mut self, render: impl FnOnce(&mut Frame)) -> Result<CompletedFrame<'_>> {
        #[cfg(all(feature = "crossterm", feature = "windowed"))]
        if self.0.terminal.is_some() && self.0.windowed.is_some() {
            return Err("multiple Ratatui contexts: use one backend per app".into());
        }
        #[cfg(feature = "crossterm")]
        if let Some(ctx) = &mut self.0.terminal {
            if ctx.active_id().is_none() {
                return Err("terminal session is not active".into());
            }
            return Ok(ctx.draw(render)?);
        }
        #[cfg(feature = "windowed")]
        if let Some(ctx) = &mut self.0.windowed {
            return Ok(ctx.draw(render)?);
        }
        Err("no Ratatui context".into())
    }
}

/// How many backend context plugins the app has, counted as each (a unique plugin) builds.
#[derive(Resource, Default)]
pub(crate) struct ContextPlugins(pub(crate) u8);

/// What a context plugin's setup system checks before creating its context `Own`.
#[derive(SystemParam)]
pub(crate) struct Setup<'w, Own: Resource> {
    plugins: Res<'w, ContextPlugins>,
    own: Option<Res<'w, Own>>,
    #[cfg(feature = "crossterm")]
    terminal: Option<Res<'w, crate::CrosstermContext>>,
    #[cfg(feature = "windowed")]
    windowed: Option<Res<'w, crate::WindowedContext>>,
}

impl<Own: Resource> Setup<'_, Own> {
    /// Whether to create `Own` (not if supplied); an error with another backend's plugin or context.
    pub(crate) fn create(&self) -> Result<bool> {
        #[rustfmt::skip]
        let contexts = [
            #[cfg(feature = "crossterm")] self.terminal.is_some(),
            #[cfg(feature = "windowed")] self.windowed.is_some(),
        ].into_iter().filter(|&c| c).count();
        if self.plugins.0 > 1 || contexts > usize::from(self.own.is_some()) {
            let n = format!("{} context plugins, {contexts} contexts", self.plugins.0);
            return Err(format!("both backends ({n}): add one backend's plugins per app").into());
        }
        Ok(self.own.is_none())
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
/// before `PreStartup`, so they need a context inserted before `App::run`. The other backend's
/// context in the world makes setup fail.
///
/// With the windowed backend, `TerminalRenderConfig` exists only if `WindowedPlugin` was added
/// before the context was inserted, and `TerminalTexture` only if `Assets<Image>` also existed
/// then (as with `DefaultPlugins`, or `AssetPlugin` plus `init_asset::<Image>()`).
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ContextSystems;
