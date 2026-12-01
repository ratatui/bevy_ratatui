//! Mouse input with Bevy's input types, the same in a terminal or a window: `MouseCell` is the
//! terminal cell under the mouse, read with `ButtonInput<MouseButton>`, `MouseButtonInput` and
//! `MouseWheel`. With both features, pass `--windowed` to open a window instead of the terminal.
//!
//! - Move the mouse: the cell under it is highlighted and named in the title
//! - Left button (hold to drag): paint cells; right button: erase them
//! - Wheel: change the paint color
//! - `C`: clear, `Q` / `Esc`: quit

use std::collections::HashMap;

use bevy::{
    app::AppExit,
    input::{
        ButtonState,
        mouse::{MouseButtonInput, MouseWheel},
    },
    prelude::*,
};
use bevy_ratatui::{MouseCell, RatatuiContext};
use ratatui::{
    layout::Position,
    style::{Color, Style},
    widgets::Block,
};

const COLORS: [Color; 4] = [
    Color::LightCyan,
    Color::LightGreen,
    Color::LightMagenta,
    Color::LightRed,
];

#[derive(Resource, Default)]
struct Canvas {
    cells: HashMap<Position, Color>,
    color: usize,
    clicks: usize,
}

fn main() -> AppExit {
    let mut app = App::new();

    let windowed = cfg!(feature = "windowed")
        && (!cfg!(feature = "crossterm") || std::env::args_os().any(|arg| arg == "--windowed"));
    #[cfg(feature = "crossterm")]
    if !windowed {
        use bevy::app::ScheduleRunnerPlugin;
        use bevy_ratatui::{TerminalContextPlugin, TerminalPlugins};
        let frame = std::time::Duration::from_secs_f32(1. / 60.);
        app.add_plugins((
            MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(frame)),
            // Terminals report the mouse only while it is captured.
            TerminalPlugins.set(TerminalContextPlugin {
                enable_mouse_capture: true,
                ..default()
            }),
        ));
    }
    #[cfg(feature = "windowed")]
    if windowed {
        app.add_plugins((DefaultPlugins, bevy_ratatui::WindowedPlugins));
    }

    app.init_resource::<Canvas>()
        .add_systems(Update, (input, draw).chain())
        .run()
}

fn input(
    cell: Res<MouseCell>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut clicks: MessageReader<MouseButtonInput>,
    mut wheel: MessageReader<MouseWheel>,
    keys: Res<ButtonInput<KeyCode>>,
    mut canvas: ResMut<Canvas>,
    mut exit: MessageWriter<AppExit>,
) {
    if keys.any_just_pressed([KeyCode::KeyQ, KeyCode::Escape]) {
        exit.write_default();
    }
    if keys.just_pressed(KeyCode::KeyC) {
        canvas.cells.clear();
    }
    // Messages count every click, even two in one frame.
    canvas.clicks += clicks
        .read()
        .filter(|click| click.state == ButtonState::Pressed)
        .count();
    // Only vertical steps change the color.
    for step in wheel.read().filter(|step| step.y != 0.0) {
        let steps = if step.y > 0.0 { 1 } else { COLORS.len() - 1 };
        canvas.color = (canvas.color + steps) % COLORS.len();
    }
    // `None` while the mouse is over no cell.
    let Some(cell) = cell.0 else {
        return;
    };
    // `just_pressed` too: a window click within one frame is never `pressed`.
    let down = |button| buttons.pressed(button) || buttons.just_pressed(button);
    if down(MouseButton::Left) {
        let color = COLORS[canvas.color % COLORS.len()];
        canvas.cells.insert(cell, color);
    } else if down(MouseButton::Right) {
        canvas.cells.remove(&cell);
    }
}

fn draw(cell: Res<MouseCell>, canvas: Res<Canvas>, mut context: RatatuiContext) -> Result {
    let title = match cell.0 {
        Some(cell) => format!(
            " column {}, row {} | {} clicks ",
            cell.x, cell.y, canvas.clicks
        ),
        None => " move the mouse over the terminal ".to_owned(),
    };
    context.draw(|frame| {
        // ASCII only: the windowed backend's default font has nothing else.
        let help = " left: paint | right: erase | wheel: color | C: clear | Q: quit ";
        let block = Block::bordered().title(title).title_bottom(help);
        frame.render_widget(block, frame.area());
        let buffer = frame.buffer_mut();
        // Cells outside the frame, after it shrank, are skipped.
        for (position, color) in &canvas.cells {
            if let Some(cell) = buffer.cell_mut(*position) {
                cell.set_style(Style::new().bg(*color));
            }
        }
        if let Some(cell) = cell.0.and_then(|cell| buffer.cell_mut(cell)) {
            cell.set_style(Style::new().bg(Color::Yellow));
        }
    })?;
    Ok(())
}
