pub mod context;
pub mod event;
pub mod translation;

pub use ratatui::crossterm;

use bevy::{app::PluginGroupBuilder, prelude::*};

use crate::{
    CrosstermContext, TerminalKeysPlugin, TerminalMode,
    event::{EventPlugin, InputSet, TerminalModeFailed, configure_input_sets},
    ratatui_plugin::add_context,
};

/// Install the terminal backend, forwarding keys to Bevy's keyboard input, in any order with
/// `MinimalPlugins`. Opt out of forwarding with `.build().disable::<TerminalKeysPlugin>()`. Mouse
/// input is opt-in: add [`TerminalMousePlugin`](crate::TerminalMousePlugin) too.
pub struct TerminalPlugins;

impl PluginGroup for TerminalPlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(EventPlugin::default())
            .add(TerminalKeysPlugin)
            .add(TerminalContextPlugin::default())
    }
}

/// Create the terminal context, its session started, in [`ContextSystems`](crate::ContextSystems)
/// unless one exists, and end its session in [`bevy::app::OnAppExitSystems`], keeping the context:
/// following Bevy's convention, write [`AppExit`] before that set. A context the app supplies is
/// kept as it is, suspended or not.
///
/// Every session gets bracketed paste where supported, so a paste arrives as one `PasteMessage`,
/// not as key input (nor as Bevy `KeyboardInput` when forwarding), and the Kitty protocol if
/// enabled, in [`InputSet::Pre`] of its first update, before it is polled; a failed write is
/// retried each update. A mode's first failure in an active session is a
/// [`TerminalModeFailed`] message, except paste on Windows (not tried) and a Kitty probe that
/// would block (retried) or finds no support. A probe that fails (no reply in time, say) is
/// reported once and not repeated, as it can wait for 2 seconds.
/// Turning off `enable_kitty_protocol` keeps paste: omit this plugin to opt out of both. Mouse
/// capture belongs to [`TerminalMousePlugin`](crate::TerminalMousePlugin). With the windowed
/// backend's plugin or context also in the app, setup fails without creating a context (it cannot
/// end a session the app already started with [`CrosstermContext::init`](crate::CrosstermContext::init)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalContextPlugin {
    /// Enable the Kitty keyboard protocol if the terminal supports it.
    pub enable_kitty_protocol: bool,
}

impl Default for TerminalContextPlugin {
    fn default() -> Self {
        Self {
            enable_kitty_protocol: true,
        }
    }
}

impl Plugin for TerminalContextPlugin {
    fn build(&self, app: &mut App) {
        let kitty = self.enable_kitty_protocol.then_some(TerminalMode::Kitty);
        want(app, [TerminalMode::Paste].into_iter().chain(kitty));
        add_context(app, CrosstermContext::init);
        app.add_systems(
            Last,
            // Dropping its session ends it, as dropping the context would. The message condition
            // comes first, so exits are read even with no context.
            (|mut context: ResMut<CrosstermContext>| *context = CrosstermContext::default())
                .run_if(on_message::<AppExit>.and_then(resource_exists::<CrosstermContext>))
                .in_set(bevy::app::OnAppExitSystems),
        );
    }
}

/// The modes every session gets from the plugins in use.
#[derive(Resource, Default)]
struct SessionModes(Vec<TerminalMode>);

/// Turns `modes` on for every session in [`InputSet::Pre`], before it is polled or forwarded;
/// each plugin that needs them calls it as it builds.
pub(crate) fn want(app: &mut App, modes: impl IntoIterator<Item = TerminalMode>) {
    if !app.world().contains_resource::<SessionModes>() {
        configure_input_sets(app);
        app.add_message::<TerminalModeFailed>()
            .add_systems(PreUpdate, apply_modes.in_set(InputSet::Pre));
    }
    app.world_mut()
        .get_resource_or_init::<SessionModes>()
        .0
        .extend(modes);
}

/// Applies the modes to the session until they turn on, reporting each mode's first failure in it.
fn apply_modes(
    context: If<Res<CrosstermContext>>,
    modes: Res<SessionModes>,
    mut failed: MessageWriter<TerminalModeFailed>,
) {
    failed.write_batch(context.apply(&modes.0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RatatuiContext;

    /// A suspended context the app supplies stays suspended, and present, from `Startup` on.
    #[test]
    fn a_supplied_suspended_context_is_kept_as_it_is() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TerminalPlugins))
            .insert_resource(CrosstermContext::default())
            .add_systems(Startup, |context: Res<CrosstermContext>| {
                assert!(!context.is_active(), "started a supplied context");
            })
            .add_systems(Update, |mut context: RatatuiContext| -> Result {
                assert!(
                    context
                        .draw(|_| panic!("rendered"))
                        .is_ok_and(|f| f.is_none())
                );
                Ok(())
            });
        app.finish();
        app.update();
        assert!(!app.world().resource::<CrosstermContext>().is_active());
    }

    /// An exit with no context left completes, and still consumes the exit so a context inserted
    /// afterwards is not torn down by it.
    #[test]
    fn an_exit_without_a_context_completes() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TerminalPlugins))
            .insert_resource(CrosstermContext::default());
        app.finish();
        app.update();
        app.world_mut().remove_resource::<CrosstermContext>();
        app.world_mut().write_message(AppExit::Success);
        app.update();
        assert_eq!(app.should_exit(), Some(AppExit::Success));
        // Reinserting a context and rerunning `Last` without another exit must not touch it.
        app.world_mut().insert_resource(CrosstermContext::default());
        let inserted = app
            .world()
            .get_resource_change_ticks::<CrosstermContext>()
            .unwrap()
            .changed;
        app.world_mut().increment_change_tick();
        app.world_mut().run_schedule(Last);
        let after = app
            .world()
            .get_resource_change_ticks::<CrosstermContext>()
            .unwrap()
            .changed;
        assert_eq!(after, inserted, "the old exit was not consumed");
    }
}
