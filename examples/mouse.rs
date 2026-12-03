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
        mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel},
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
    /// The paint color is the first.
    colors: [Color; 4],
    clicks: usize,
    /// Wheel lines not yet applied.
    scroll: f32,
}

fn main() -> AppExit {
    let mut app = App::new();

    let windowed = cfg!(feature = "windowed")
        && (!cfg!(feature = "crossterm") || std::env::args_os().any(|arg| arg == "--windowed"));
    #[cfg(feature = "crossterm")]
    if !windowed {
        use bevy::app::ScheduleRunnerPlugin;
        use bevy_ratatui::{TerminalMousePlugin, TerminalPlugins};
        let frame = std::time::Duration::from_secs_f32(1. / 60.);
        app.add_plugins((
            MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(frame)),
            TerminalPlugins,
            // Captures the mouse and forwards it to Bevy's mouse input and `MouseCell`.
            TerminalMousePlugin,
        ));
    }
    #[cfg(feature = "windowed")]
    if windowed {
        app.add_plugins((DefaultPlugins, bevy_ratatui::WindowedPlugins));
    }

    app.insert_resource(Canvas {
        colors: COLORS,
        ..default()
    })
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
        .filter(|click| click.button == MouseButton::Left && click.state == ButtonState::Pressed)
        .count();
    // Each vertical line changes the color. A terminal step is one line; a window may send a
    // touchpad's pixels, which add up to lines.
    for step in wheel.read() {
        canvas.scroll += match step.unit {
            MouseScrollUnit::Line => step.y,
            MouseScrollUnit::Pixel => step.y / 20.0,
        };
    }
    // Whole lines turn the colors and the fraction is kept; a non-finite delta is dropped.
    if !canvas.scroll.is_finite() {
        canvas.scroll = 0.0;
    }
    let lines = canvas.scroll.trunc();
    canvas.scroll -= lines;
    let len = canvas.colors.len();
    canvas
        .colors
        .rotate_left(lines.rem_euclid(len as f32) as usize % len);
    // `None` while the mouse is over no cell.
    let Some(cell) = cell.0 else {
        return;
    };
    // `just_pressed` too: a window click within one frame is never `pressed`.
    let down = |button| buttons.pressed(button) || buttons.just_pressed(button);
    if down(MouseButton::Left) {
        let color = canvas.colors[0];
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
