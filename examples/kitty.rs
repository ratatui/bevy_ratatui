//! Raw crossterm key messages, which report the Kitty keyboard protocol's press, repeat and
//! release kinds. Forwarding to Bevy's input is disabled, as an app that reads only these would.

use bevy::{
    app::{AppExit, ScheduleRunnerPlugin},
    prelude::*,
};
use bevy_ratatui::{
    CrosstermContext, TerminalKeysPlugin, TerminalMode, TerminalPlugins, event::KeyMessage,
};
use ratatui::crossterm::event::KeyEventKind;
use ratatui::text::Text;

fn main() -> Result<()> {
    color_eyre::install()?;

    let wait_duration = std::time::Duration::from_secs_f64(1. / 60.); // 60 FPS
    App::new()
        .add_plugins((
            MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(wait_duration)),
            // Raw crossterm messages only: no forwarding to Bevy's input.
            TerminalPlugins.build().disable::<TerminalKeysPlugin>(),
        ))
        .add_systems(Update, (keyboard_input_system, draw_scene_system).chain())
        .run();

    Ok(())
}

#[derive(Resource, Deref, DerefMut)]
struct LastKeypress(pub KeyMessage);

fn draw_scene_system(
    mut context: ResMut<CrosstermContext>,
    last_keypress: Option<Res<LastKeypress>>,
) -> Result {
    let kitty_enabled = context.mode_enabled(TerminalMode::Kitty);
    context.draw(|frame| {
        let mut text = Text::raw(if kitty_enabled {
            "Kitty protocol enabled!"
        } else {
            "Kitty protocol not supported in this terminal."
        });

        text.push_line("Press any key. Press 'q' to Quit.");

        if let Some(key_press) = last_keypress {
            let code_string = format!("{:?}", key_press.code);
            let kind_string = match key_press.kind {
                KeyEventKind::Press => "pressed",
                KeyEventKind::Repeat => "repeated",
                KeyEventKind::Release => "released",
            };
            text.push_line("");
            text.push_line(format!("{code_string} key was {kind_string}!"));
        }

        frame.render_widget(text.centered(), frame.area())
    })?;
    Ok(())
}

fn keyboard_input_system(
    mut messages: MessageReader<KeyMessage>,
    mut exit: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    use ratatui::crossterm::event::KeyCode;
    for message in messages.read() {
        match message.code {
            KeyCode::Char('q') | KeyCode::Esc => {
                exit.write_default();
            }
            _ => {
                commands.insert_resource(LastKeypress(*message));
            }
        }
    }
}
