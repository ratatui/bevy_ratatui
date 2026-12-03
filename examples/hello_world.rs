use bevy::{app::AppExit, prelude::*};
use bevy_ratatui::{CrosstermContext, TerminalPlugins};
use ratatui::text::Text;

fn main() -> Result<()> {
    color_eyre::install()?;

    App::new()
        .add_plugins((
            MinimalPlugins.set(bevy::app::ScheduleRunnerPlugin::run_loop(
                std::time::Duration::from_secs_f32(1. / 60.),
            )),
            TerminalPlugins,
        ))
        .add_systems(Update, (input_system, draw_system).chain())
        .run();

    Ok(())
}

fn draw_system(mut context: ResMut<CrosstermContext>) -> Result {
    context.draw(|frame| {
        let text = Text::raw("hello world\npress 'q' to quit");
        frame.render_widget(text, frame.area());
    })?;

    Ok(())
}

fn input_system(keys: Res<ButtonInput<KeyCode>>, mut exit: MessageWriter<AppExit>) {
    if keys.just_pressed(KeyCode::KeyQ) {
        exit.write_default();
    }
}
