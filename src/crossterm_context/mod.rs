pub mod context;
pub mod event;
pub mod translation;

pub use ratatui::crossterm;

use bevy::{app::PluginGroupBuilder, prelude::*};

use crate::{
    context::{ContextPlugin, CrosstermContext},
    event::EventPlugin,
    ratatui_plugin::Backend,
    translation::TranslationPlugin,
};

impl Backend for CrosstermContext {
    fn add_plugins(group: PluginGroupBuilder) -> PluginGroupBuilder {
        group
            .add(EventPlugin::default())
            .add(TranslationPlugin)
            .disable::<TranslationPlugin>()
    }

    fn create(plugin: &ContextPlugin) -> Result<Self> {
        let context = Self::init()?;
        if plugin.enable_kitty_protocol {
            let _ = context.enable_kitty_protocol();
        }
        if plugin.enable_mouse_capture {
            context.enable_mouse_capture()?;
        }
        Ok(context)
    }

    fn build(app: &mut App) {
        app.add_systems(
            Last,
            (|mut commands: Commands| commands.remove_resource::<Self>())
                .run_if(on_message::<AppExit>)
                .in_set(bevy::app::OnAppExitSystems),
        );
    }
}
