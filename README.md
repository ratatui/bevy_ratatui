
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
A window gets Bevy's input from Bevy, and `MouseCell` from `WindowedPlugin`. In
a terminal, `TerminalPlugins` forwards keys by default; add `TerminalMousePlugin`
for the mouse, which turns on mouse capture for every session and inserts
`MouseCell`. Plugin order does not matter (a loop that calls `App::update` by
hand calls `app.finish()` first). A session mode (bracketed paste, Kitty, mouse
capture or focus reporting) that fails to turn on is retried every update, and
its first failure in an active session is a
`bevy_ratatui::event::TerminalModeFailed` message, except: bracketed paste on
Windows is not attempted; a Kitty probe that fails, cannot be written or finds
no support is quiet (a failed push after a positive probe is reported); and a
paste failure as `TerminalContextPlugin` creates its session in `PreStartup` is
that system's error, with no context installed.

```rust,ignore
use bevy_ratatui::{MouseCell, RatatuiContext, TerminalMousePlugin, TerminalPlugins};

App::new()
    .add_plugins((MinimalPlugins, TerminalPlugins, TerminalMousePlugin))
    .add_systems(Update, (input, draw));

fn input(keys: Res<ButtonInput<KeyCode>>, mut exit: MessageWriter<AppExit>) {
    if keys.just_pressed(KeyCode::KeyQ) {
        exit.write_default();
    }
}

fn draw(cell: Res<MouseCell>, mut context: RatatuiContext) -> Result {
    let text = match cell.0 {
        Some(cell) => format!("mouse over column {}, row {}", cell.x, cell.y),
        None => "move the mouse over the terminal".into(),
    };
    context.draw(|frame| frame.render_widget(text, frame.area()))?;
    Ok(())
}
```

To count presses, read `KeyboardInput` or `MouseButtonInput` messages with
`ButtonState::Pressed`, and skip `KeyboardInput` with `repeat`. `!repeat`
filters the repeats a terminal reports or this crate recognizes: on terminals
without key releases, an autorepeat that arrives after an `Immediate` release
looks like a fresh press. `ButtonInput::pressed` stays
true while a button is held, and misses a press released within its frame
(`just_pressed` still sees it, so the [mouse](examples/mouse.rs) example paints
on `pressed || just_pressed`). A terminal wheel step is one
`MouseScrollUnit::Line` of ±1, while a window forwards winit's deltas, which may
be pixels.

**Held keys:** the Windows console always reports key releases. Terminals
without them (no Kitty protocol, for example xterm) report a held key only as
repeated presses. Under the default `ReleaseKey::Immediate`, such a key turns
off and on at each gap between repeats. For steady holds, insert a
`ReleaseKey::Duration` longer than the terminal's repeat delay, or use a
terminal with the Kitty protocol. Whether a key waits for its release report is
decided when it is pressed, from the session: a later repeat or release report
does not change it. Focus loss releases only the keys this crate pressed; Bevy
tracks no owner, so a key another producer also pressed is released with them.
Reports Bevy cannot represent (such as `F(0)` or `Null`) are not forwarded;
read them as raw `KeyMessage`s. Crossterm reports no scan codes, so releases
pair with presses by inferred US-layout position until it reports key identity
([#125](https://github.com/ratatui/bevy_ratatui/issues/125)).

To read only the raw crossterm messages in `bevy_ratatui::event`, opt out of
forwarding with `TerminalPlugins.build().disable::<TerminalKeysPlugin>()`
(`bevy_ratatui::TerminalKeysPlugin`; see [kitty](examples/kitty.rs)). The
[API docs][Docs] cover drawing, schedules and how terminal input maps to
Bevy's.

## examples

![Made with VHS](https://vhs.charm.sh/vhs-2g0S6RgGGQHseTCNItEQhg.gif)

- [hello_world](examples/hello_world.rs): the smallest app.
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
- [windowed_fonts](examples/windowed_fonts.rs) (in the repository only, not the
  published crate) and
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

Both backends turn on Ratatui's `scrolling-regions` feature, which extends its
`Backend` trait across the build: a custom `Backend` in the same build, in the
application or a third-party crate, must implement `scroll_region_up` and
`scroll_region_down`. The `scrolling-regions` feature of this crate is removed;
a dependency that still lists it must drop it.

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
