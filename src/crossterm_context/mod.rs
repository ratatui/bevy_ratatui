pub mod context;
pub mod event;
pub mod translation;

pub use ratatui::crossterm;

use std::io;

use bevy::{app::PluginGroupBuilder, prelude::*};

use crate::{
    ContextSystems, CrosstermContext, TerminalKeysPlugin,
    event::{EventPlugin, InputSet},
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
/// retried each update. Turning off `enable_kitty_protocol` keeps paste: omit this plugin to opt
/// out of both. Mouse capture belongs to [`TerminalMousePlugin`](crate::TerminalMousePlugin).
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
        app.insert_resource(SessionModes {
            kitty: self.enable_kitty_protocol,
            applied: None,
        });
        app.add_systems(
            PreStartup,
            (|mut commands: Commands, mut modes: ResMut<SessionModes>| -> Result {
                let context = CrosstermContext::init()?;
                modes.apply(&context)?;
                commands.insert_resource(context);
                Ok(())
            })
            .run_if(not(resource_exists::<CrosstermContext>))
            .in_set(ContextSystems),
        );
        app.add_systems(
            PreUpdate,
            // A failure is retried on the next update, as mouse capture is.
            (|context: Option<Res<CrosstermContext>>, mut modes: ResMut<SessionModes>| {
                if let Some(context) = context {
                    let _ = modes.apply(&context);
                }
            })
            .in_set(InputSet::Pre)
            .before(InputSet::EmitCrossterm)
            .before(InputSet::EmitBevy),
        );
        app.add_systems(
            Last,
            (|mut commands: Commands| commands.remove_resource::<CrosstermContext>())
                .run_if(on_message::<AppExit>)
                .in_set(bevy::app::OnAppExitSystems),
        );
    }
}

/// The modes of [`TerminalContextPlugin`], and the last session they were applied to.
#[derive(Resource)]
struct SessionModes {
    kitty: bool,
    applied: Option<u64>,
}

impl SessionModes {
    /// Applies the modes to each active session until they succeed; the session turns them off at
    /// teardown. Tries both, and returns paste's error: Kitty is optional, and a failed probe counts
    /// as no Kitty.
    fn apply(&mut self, context: &CrosstermContext) -> io::Result<()> {
        let session = context.active_id();
        if session.is_none() || session == self.applied {
            return Ok(());
        }
        let paste = match context.enable_bracketed_paste() {
            Err(err) if err.kind() != io::ErrorKind::Unsupported => Err(err),
            _ => Ok(()),
        };
        let kitty = !self.kitty || context.enable_kitty_protocol().is_ok();
        if paste.is_ok() && kitty {
            self.applied = session;
        }
        paste
    }
}
