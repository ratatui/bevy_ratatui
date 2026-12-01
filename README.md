
# bevy_ratatui

[![Crate Badge]][Crate]
[![Docs Badge]][Docs]
[![Downloads Badge]][Downloads]
[![License Badge]][License]

Set up a Ratatui application, using bevy to manage the update loop, handle
input events, draw to the buffer, etcetera.

## getting started

`cargo add bevy_ratatui ratatui`

```rust
use bevy::prelude::*;
use bevy::app::ScheduleRunnerPlugin;
use bevy_ratatui::{RatatuiContext, TerminalPlugins};

fn main() {
    let frame_time = std::time::Duration::from_secs_f32(1. / 60.);

    App::new()
        .add_plugins((
            MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(frame_time)),
            TerminalPlugins,
        ))
        .add_systems(Update, draw_system)
        .run();
}

fn draw_system(mut context: RatatuiContext) -> Result {
    context.draw(|frame| {
        let text = ratatui::text::Text::raw("hello world");
        frame.render_widget(text, frame.area());
    })?;

    Ok(())
}
```

## input

Read input with Bevy's own types in either backend: `ButtonInput<KeyCode>`,
`KeyboardInput`, `ButtonInput<MouseButton>`, `MouseButtonInput` and
`MouseWheel`, plus `bevy_ratatui::MouseCell`, the terminal cell under the mouse.
A window gets these from Bevy; in a terminal, `TerminalPlugins` forwards them
from crossterm by default, whatever the plugin order (a loop that calls
`App::update` by hand calls `app.finish()` first). Mouse reports need
`TerminalContextPlugin { enable_mouse_capture: true, .. }`, and in a terminal
`MouseCell` exists only while the mouse is captured: `Res<MouseCell>` without
capture fails with Bevy's missing-resource error, so read
`Option<Res<MouseCell>>` where capture is optional. The cell is reconciled at
the start of each update (`PreUpdate`): enabling capture or ending the session
mid-frame shows from the next update, and an `App` kept after exit may still
hold the cell.

```rust
use bevy::prelude::*;
use bevy_ratatui::MouseCell;

fn input(
    keys: Res<ButtonInput<KeyCode>>,
    cell: Option<Res<MouseCell>>,
    mut exit: MessageWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::KeyQ) {
        exit.write_default();
    }
    if let Some(cell) = cell.and_then(|cell| cell.0) {
        println!("mouse over column {}, row {}", cell.x, cell.y);
    }
}
```

To count key presses, read `KeyboardInput` messages with
`ButtonState::Pressed`: `ButtonInput::pressed` stays true while a key is held,
and misses a press released within its frame (`just_pressed` still sees it, so
the [mouse](examples/mouse.rs) example paints on `pressed || just_pressed`).

To read only the raw crossterm messages in `bevy_ratatui::event`, opt out of
forwarding with `TerminalPlugins.build().disable::<TranslationPlugin>()` (see
[kitty](examples/kitty.rs)). The [API docs][Docs] cover drawing, schedules and
how terminal input maps to Bevy's.

## examples

![Made with VHS](https://vhs.charm.sh/vhs-2g0S6RgGGQHseTCNItEQhg.gif)

- [demo](examples/demo.rs): a counter with input and states, in a terminal or a
  window.
- [layout](examples/layout.rs): Ratatui layouts in Bevy systems.
- [multi_draw](examples/multi_draw.rs): several systems drawing one frame.
- [mouse](examples/mouse.rs): painting with the mouse, in a terminal or a
  window.
- [bevy_keys](examples/bevy_keys.rs): the keyboard input forwarded from a
  terminal.
- [kitty](examples/kitty.rs): raw crossterm key messages and the Kitty keyboard
  protocol.
- [snake](examples/snake/README.md): a larger multi-file game.
- [windowed_fonts](examples/windowed_fonts.rs) and
  [windowed_system_fonts](examples/windowed_system_fonts.rs): fonts and sizing
  in the windowed backend.

## features

- `crossterm` (default): the terminal backend, with Bevy's keyboard and mouse
  input types.
- `windowed`: render in a window instead of the terminal, on the GPU via
  [bevy_terminal](https://github.com/gold-silver-copper/bevy_terminal). It
  enables the Bevy windowing, rendering, text and UI features it needs.
  Configure it through `bevy_ratatui::windowed`.

  Features only compile backends. Add `TerminalPlugins` with `MinimalPlugins` or
  `WindowedPlugins` with `DefaultPlugins`. Try `cargo run --example demo --features windowed -- --windowed`, then omit `--windowed` to run the same binary in a terminal.
- `scrolling-regions`: Ratatui's scrolling regions for every backend. Use this
  rather than `ratatui/scrolling-regions`, which leaves the windowed backend
  without the methods Ratatui then requires.

## see also

### integrates with

- [bevy](https://github.com/bevyengine/bevy): A refreshingly simple data-driven
  game engine built in Rust.
- [ratatui](https://github.com/ratatui/ratatui): A Rust crate for cooking up
  terminal user interfaces (TUIs).

### more tools

- [egui_ratatui](https://github.com/gold-silver-copper/egui_ratatui): A ratatui
  backend that is also an egui widget. Deploy on web with WASM or ship natively
  with bevy, macroquad, or eframe. Demo at
  <https://gold-silver-copper.github.io/>.
- [bevy_ratatui_camera](https://github.com/cxreiff/bevy_ratatui_camera): Print
  a bevy scene to the terminal. Provides a ratatui widget that converts a bevy
  camera's rendered image to text and draws it to the terminal with ratatui.

### alternatives

- [widgetui](https://github.com/TheEmeraldBee/widgetui): A wrapper for ratatui
  that reduces boilerplate and handles the update loop. Uses an approach
  similar to bevy systems.
- [bevyterm](https://github.com/Mimea005/bevyterm): A bevy crossterm
  integration that uses bevy systems to set up a terminal application.

## compatibility

| bevy | bevy_ratatui             |
|------|--------------------------|
| 0.20 | 0.13.0–0.14.0 (upcoming) |
| 0.19 | 0.11.2–0.12.0            |
| 0.18 | 0.11.0–0.11.1            |
| 0.17 | 0.10                     |
| 0.16 | 0.9                      |
| 0.15 | 0.7                      |
| 0.14 | 0.6                      |
| 0.13 | 0.5                      |

## license

Copyright (c) Josh McKinney
Copyright (c) Cooper Jax Reiff

This project is licensed under either of

- Apache License, Version 2.0
   ([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license
   ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.

The fonts under [assets/fonts](assets/fonts) are used by the examples only, are
not part of the published crate, and keep their own licenses, which sit beside
them.

## contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

[Crate]: https://crates.io/crates/bevy_ratatui
[Crate Badge]: https://img.shields.io/crates/v/bevy_ratatui
[Docs]: https://docs.rs/bevy_ratatui
[Docs Badge]: https://img.shields.io/badge/docs-bevy_ratatui-886666
[Downloads]: https://crates.io/crates/bevy_ratatui
[Downloads Badge]: https://img.shields.io/crates/d/bevy_ratatui.svg
[License]: ./LICENSE-MIT
[License Badge]: https://img.shields.io/crates/l/bevy_ratatui
