//! A complete terminal game: `cargo run --example snake`. See the README beside this file.
//!
//! [`TerminalPlugins`] forwards keys to Bevy's input, [`PreUpdate`] translates them into game commands
//! ([`controls`]), chained [`Update`] systems mutate resources ([`game_loop`]), and
//! [`PostUpdate`] draws the result ([`terminal`]).

#![warn(rustdoc::broken_intra_doc_links)]

pub mod controls;
pub mod game;
pub mod game_loop;
pub mod geometry;
pub mod hud;
pub mod playfield;
pub mod snake;
pub mod snake_rendering;
pub mod terminal;
pub mod terminal_cells;

use std::time::Duration;

use bevy::{app::ScheduleRunnerPlugin, prelude::*};
use bevy_ratatui::{TerminalPlugins, event::InputSet};
use controls::{GameCommand, translate_keyboard_input};
use game::Game;
use game_loop::{GameTiming, advance_game, apply_game_commands, sync_playfield};
use playfield::Playfield;
use terminal::draw_terminal;

/// The app renders at 60 FPS; [`game_loop::GameTiming`] steps the game at its own cadence.
fn main() -> Result<()> {
    color_eyre::install()?;

    let translate_input = translate_keyboard_input.in_set(InputSet::Post);

    App::new()
        .add_plugins((
            MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(Duration::from_secs_f32(
                1. / 60.,
            ))),
            TerminalPlugins,
        ))
        .init_resource::<Game>()
        .init_resource::<GameTiming>()
        .init_resource::<Playfield>()
        .add_message::<GameCommand>()
        .add_systems(PreUpdate, translate_input)
        .add_systems(
            Update,
            (sync_playfield, apply_game_commands, advance_game).chain(),
        )
        .add_systems(PostUpdate, draw_terminal)
        .run();

    Ok(())
}
