//! Dual-mode mouse input: [`MouseCell`] is the terminal cell under the pointer on both backends.
//!
//! Read `MouseCell` together with Bevy's `ButtonInput<MouseButton>` and `AccumulatedMouseScroll`
//! so the same input system runs in a terminal and in a window with zero `#[cfg]` branches.
//!
//! `MouseCell` is where the pointer was last seen, not where a button went down. The brush
//! below therefore samples it once per frame while a button is held: a click that is over
//! within one frame may paint nothing, and a fast drag skips cells. For the cell of each click,
//! a terminal app reads `MouseMessage`, which carries the position of every report.
//!
//! Run in a terminal:
//! ```sh
//! cargo run --example mouse
//! ```
//! Or in a window:
//! ```sh
//! cargo run --no-default-features --features windowed --example mouse
//! ```
//!
//! - Move the mouse: the cell under it is highlighted and named in the title
//! - Hold the left button and move: paint cells; hold the right button: erase them
//! - Mouse wheel / trackpad: adjust the scroll counter
//! - `C`: clear, `Q` / `Esc`: quit

use std::collections::HashSet;
#[cfg(not(feature = "windowed"))]
use std::time::Duration;

#[cfg(not(feature = "windowed"))]
use bevy::app::ScheduleRunnerPlugin;
use bevy::{
    app::AppExit,
    input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine},
    prelude::*,
};
use bevy_ratatui::{MouseCell, RatatuiContext, RatatuiPlugins, context::ContextPlugin};
use ratatui::{
    layout::Position,
    style::{Color, Style},
    widgets::Block,
};

#[derive(Resource, Default)]
struct Canvas {
    cells: HashSet<Position>,
    scroll: f32,
}

fn main() -> AppExit {
    let mut app = App::new();

    #[cfg(not(feature = "windowed"))]
    app.add_plugins(
        MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(Duration::from_secs_f32(
            1. / 60.,
        ))),
    );

    #[cfg(feature = "windowed")]
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: "bevy_ratatui · mouse".into(),
            ..default()
        }),
        ..default()
    }));

    app.add_plugins(RatatuiPlugins.set(ContextPlugin {
        enable_mouse_capture: true,
        ..default()
    }))
    .init_resource::<Canvas>()
    .add_systems(Update, (paint, draw).chain())
    .run()
}

fn paint(
    mouse_cell: Res<MouseCell>,
    buttons: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    keys: Res<ButtonInput<KeyCode>>,
    mut canvas: ResMut<Canvas>,
    mut exit: MessageWriter<AppExit>,
) {
    if keys.any_just_pressed([KeyCode::KeyQ, KeyCode::Escape]) {
        exit.write(AppExit::Success);
    }
    if keys.just_pressed(KeyCode::KeyC) {
        canvas.cells.clear();
        canvas.scroll = 0.0;
    }
    canvas.scroll += scroll.to_lines(&pixels_per_line).delta.y;
    let Some(cell) = **mouse_cell else {
        return;
    };
    if buttons.pressed(MouseButton::Left) {
        canvas.cells.insert(cell);
    } else if buttons.pressed(MouseButton::Right) {
        canvas.cells.remove(&cell);
    }
}

fn draw(
    mouse_cell: Res<MouseCell>,
    canvas: Res<Canvas>,
    mut context: ResMut<RatatuiContext>,
) -> Result {
    let title = match **mouse_cell {
        Some(cell) => format!(
            " column {}, row {} | scroll {:+.1} ",
            cell.x, cell.y, canvas.scroll
        ),
        None => format!(
            " move the mouse over the terminal | scroll {:+.1} ",
            canvas.scroll
        ),
    };
    context.draw(|frame| {
        // ASCII only: the default font has nothing else.
        let help = " hold left: paint | hold right: erase | wheel: scroll | C: clear | Q: quit ";
        let block = Block::bordered().title(title).title_bottom(help);
        frame.render_widget(block, frame.area());
        let buffer = frame.buffer_mut();
        for cell in &canvas.cells {
            if let Some(cell) = buffer.cell_mut(*cell) {
                cell.set_style(Style::new().bg(Color::LightCyan));
            }
        }
        if let Some(cell) = mouse_cell.and_then(|cell| buffer.cell_mut(cell)) {
            cell.set_style(Style::new().bg(Color::Yellow));
        }
    })?;
    Ok(())
}
