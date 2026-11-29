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

/// Adds every terminal member of [`RatatuiPlugins`](crate::RatatuiPlugins), disabled: each
/// backend enables the ones it runs, so a new member is off wherever nobody enables it. Add new
/// terminal members here, not in `add_plugins`.
pub(crate) fn add_disabled(group: PluginGroupBuilder) -> PluginGroupBuilder {
    group
        .add(EventPlugin::default())
        .disable::<EventPlugin>()
        .add(TranslationPlugin)
        .disable::<TranslationPlugin>()
}

impl Backend for CrosstermContext {
    fn add_plugins(group: PluginGroupBuilder) -> PluginGroupBuilder {
        add_disabled(group).enable::<EventPlugin>()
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
