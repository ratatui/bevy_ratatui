pub mod context;
pub mod event;
pub mod translation;

pub use ratatui::crossterm;

use bevy::{app::PluginGroupBuilder, prelude::*};

use crate::{ContextSystems, CrosstermContext, event::EventPlugin, translation::TranslationPlugin};

/// Install the terminal backend, forwarding its input to Bevy's input types and
/// [`MouseCell`](crate::MouseCell). Add it after `MinimalPlugins` (and any `InputPlugin` or
/// `TimePlugin`): before them it panics as a duplicate plugin, since [`TranslationPlugin`] adds
/// those when absent. Opt out of forwarding with `.build().disable::<TranslationPlugin>()`.
pub struct TerminalPlugins;

impl PluginGroup for TerminalPlugins {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(EventPlugin::default())
            .add(TranslationPlugin)
            .add(TerminalContextPlugin::default())
    }
}

/// Create the terminal session in [`ContextSystems`] unless one exists, and end it in
/// [`bevy::app::OnAppExitSystems`]: following Bevy's convention, write [`AppExit`] before that set.
/// Bracketed paste is enabled where supported, so a paste arrives as one `PasteMessage`, not as
/// key input (nor as Bevy `KeyboardInput` when forwarding). This and the flags apply only to a
/// context this plugin creates, not to one the app inserted first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalContextPlugin {
    /// Enable the Kitty keyboard protocol if the terminal supports it.
    pub enable_kitty_protocol: bool,
    /// Capture the mouse.
    pub enable_mouse_capture: bool,
}

impl Default for TerminalContextPlugin {
    fn default() -> Self {
        Self {
            enable_kitty_protocol: true,
            enable_mouse_capture: false,
        }
    }
}

impl Plugin for TerminalContextPlugin {
    fn build(&self, app: &mut App) {
        let settings = *self;
        app.add_systems(
            PreStartup,
            (move |mut commands: Commands| -> Result {
                let context = CrosstermContext::init()?;
                if let Err(err) = context.enable_bracketed_paste()
                    && err.kind() != std::io::ErrorKind::Unsupported
                {
                    return Err(err.into());
                }
                if settings.enable_kitty_protocol {
                    let _ = context.enable_kitty_protocol();
                }
                if settings.enable_mouse_capture {
                    context.enable_mouse_capture()?;
                }
                commands.insert_resource(context);
                Ok(())
            })
            .run_if(not(resource_exists::<CrosstermContext>))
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
