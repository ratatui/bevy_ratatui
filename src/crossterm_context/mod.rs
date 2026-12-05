pub mod context;
pub mod event;
pub mod translation;

pub use ratatui::crossterm;

use bevy::{app::PluginGroupBuilder, prelude::*};

use crate::{
    ContextSystems, CrosstermContext, TerminalKeysPlugin, TerminalMode,
    event::{EventPlugin, InputSet, TerminalModeFailed, configure_input_sets},
    ratatui_plugin::{ContextPlugins, Setup},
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

/// Create the terminal session in [`ContextSystems`] unless one exists, and end it in
/// [`bevy::app::OnAppExitSystems`]: following Bevy's convention, write [`AppExit`] before that set.
///
/// Every session gets bracketed paste where supported, so a paste arrives as one `PasteMessage`,
/// not as key input (nor as Bevy `KeyboardInput` when forwarding), and the Kitty protocol if
/// enabled: a session this plugin creates as it starts, and one the app inserts (on resuming from a
/// suspend, say) in [`InputSet::Pre`] of its first update, before it is polled; a failed write is
/// retried each update. A paste failure as this plugin creates its session is that system's error,
/// and no context is installed; otherwise a mode's first failure in an active session is a
/// [`TerminalModeFailed`] message, except paste on Windows (not tried) and a Kitty probe that
/// fails, cannot be written or finds no support (a failed push after a positive probe is reported).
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
        let modes: Vec<_> = [TerminalMode::Paste].into_iter().chain(kitty).collect();
        want(app, &modes);
        app.world_mut().get_resource_or_init::<ContextPlugins>().0 += 1;
        app.add_systems(
            PreStartup,
            (move |mut commands: Commands,
                   setup: Setup<CrosstermContext>,
                   mut out: MessageWriter<TerminalModeFailed>|
                  -> Result {
                if setup.create()? {
                    let context = CrosstermContext::init()?;
                    for failed in context.apply(&modes) {
                        // Paste is required; Kitty, optional, is retried each update.
                        if failed.mode == TerminalMode::Paste {
                            return Err(failed.error.into());
                        }
                        out.write(failed);
                    }
                    commands.insert_resource(context);
                }
                Ok(())
            })
            .in_set(ContextSystems),
        );
        app.add_systems(
            Last,
            (|mut commands: Commands| commands.remove_resource::<CrosstermContext>())
                .run_if(on_message::<AppExit>)
                .in_set(bevy::app::OnAppExitSystems),
        );
    }
}

/// The modes every session gets from the plugins in use.
#[derive(Resource, Default)]
struct SessionModes(Vec<TerminalMode>);

/// Turns `modes` on for every session in [`InputSet::Pre`], before it is polled or forwarded;
/// each plugin that needs them calls it as it builds.
pub(crate) fn want(app: &mut App, modes: &[TerminalMode]) {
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
    context: Option<Res<CrosstermContext>>,
    modes: Res<SessionModes>,
    mut failed: MessageWriter<TerminalModeFailed>,
) {
    if let Some(context) = context {
        failed.write_batch(context.apply(&modes.0));
    }
}
