use bevy::{ecs::system::SystemParam, prelude::*};
use ratatui::{CompletedFrame, Frame};

/// Draw with either group's concrete context, without owning a second session.
///
/// It borrows every compiled context type mutably, present or not, so a system that takes it
/// cannot also take `Res` or `ResMut` of `CrosstermContext` or `WindowedContext`. For more than
/// [`draw`](Self::draw), use the concrete context instead.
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
    /// With the terminal backend, a suspended context draws nothing and returns `Ok(None)`, without
    /// calling `render`. One whose session a panic hook ended returns an error, also without
    /// calling `render`; if the hook ends it while `render` runs (another thread panics and the
    /// app catches it), nothing of the frame is written and `draw` returns an error.
    pub fn draw(&mut self, render: impl FnOnce(&mut Frame)) -> Result<Option<CompletedFrame<'_>>> {
        #[cfg(all(feature = "crossterm", feature = "windowed"))]
        if self.terminal.is_some() && self.windowed.is_some() {
            return Err("multiple Ratatui contexts: use one backend per app".into());
        }
        #[cfg(feature = "crossterm")]
        if let Some(ctx) = &mut self.terminal {
            return Ok(ctx.draw(render)?);
        }
        #[cfg(feature = "windowed")]
        if let Some(ctx) = &mut self.windowed {
            return Ok(Some(ctx.draw(render)?));
        }
        Err("no Ratatui context".into())
    }
}

/// How many backend context plugins the app has, counted as each (a unique plugin) builds.
#[derive(Resource, Default)]
struct ContextPlugins(u8);

/// What a context plugin's setup system checks before creating its context `Own`.
#[derive(SystemParam)]
struct Setup<'w, Own: Resource> {
    plugins: Res<'w, ContextPlugins>,
    own: Option<Res<'w, Own>>,
    #[cfg(feature = "crossterm")]
    terminal: Option<Res<'w, crate::CrosstermContext>>,
    #[cfg(feature = "windowed")]
    windowed: Option<Res<'w, crate::WindowedContext>>,
}

impl<Own: Resource> Setup<'_, Own> {
    /// Whether to create `Own` (not if supplied); an error with another backend's plugin or context.
    fn create(&self) -> Result<bool> {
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

/// Counts a context plugin as it builds, and creates its context `Own` with `init` in
/// [`ContextSystems`] if [`Setup::create`] says to.
pub(crate) fn add_context<Own: Resource>(app: &mut App, init: fn() -> Result<Own>) {
    app.world_mut().get_resource_or_init::<ContextPlugins>().0 += 1;
    app.add_systems(
        PreStartup,
        (move |mut commands: Commands, setup: Setup<Own>| -> Result {
            if setup.create()? {
                commands.insert_resource(init()?);
            }
            Ok(())
        })
        .in_set(ContextSystems),
    );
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
