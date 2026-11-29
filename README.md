
# bevy_ratatui

[![Crate Badge]][Crate]
[![Docs Badge]][Docs]
[![Downloads Badge]][Downloads]
[![License Badge]][License]

Set up a Ratatui application, using bevy to manage the update loop, handle
input events, draw to the buffer, etcetera.

## getting started

`cargo add bevy bevy_ratatui ratatui`

This is the terminal recipe; a windowed build (the `windowed` feature) adds
`DefaultPlugins` in place of `MinimalPlugins`.

```rust
use bevy::prelude::*;
use bevy::app::{AppExit, ScheduleRunnerPlugin};
use bevy_ratatui::{RatatuiContext, RatatuiPlugins};

fn main() {
    let frame_time = std::time::Duration::from_secs_f32(1. / 60.);

    App::new()
        .add_plugins((
            MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(frame_time)),
            RatatuiPlugins,
        ))
        .add_systems(Update, (input_system, draw_system).chain())
        .run();
}

fn draw_system(mut context: ResMut<RatatuiContext>) -> Result {
    context.draw(|frame| {
        let text = ratatui::text::Text::raw("hello world\npress 'q' to quit");
        frame.render_widget(text, frame.area());
    })?;

    Ok(())
}

fn input_system(keys: Res<ButtonInput<KeyCode>>, mut exit: MessageWriter<AppExit>) {
    if keys.any_just_pressed([KeyCode::KeyQ, KeyCode::Escape]) {
        exit.write_default();
    }
}
```

Both backends feed standard Bevy input (`ButtonInput`, `KeyboardInput`,
`MouseWheel`) and `MouseCell`, so `input_system` works in either. In a terminal,
`MouseCell` and mouse input need mouse capture, which is off by default:
`RatatuiPlugins.set(ContextPlugin { enable_mouse_capture: true, ..default() })`.

Messages (`KeyboardInput`, `MouseButtonInput`) carry translated transitions in
order; `ButtonInput` and `MouseCell` are snapshots of the state after them.
Mouse transitions are forwarded in the update that reads them. For keys, a
terminal without release reporting has its releases emulated, and a tap's
release can be deferred to a later update. Terminal apps that need the raw
report order read `CrosstermMessage` or `KeyMessage`.
`MouseCell` is the pointer's last known cell, not the cell of a click: a fast
click can be over before a system samples `pressed()`.

Raw crossterm events (`CrosstermMessage`, `KeyMessage`, `MouseMessage`,
`PasteMessage`) also remain available in `bevy_ratatui::event` for
terminal-only apps, with the position of every mouse report.

### migrating to 0.14

- `RatatuiPlugins` is a unit struct. Its flags moved to
  `bevy_ratatui::context::ContextPlugin`:
  `RatatuiPlugins.set(ContextPlugin { enable_mouse_capture: true, ..default() })`.
- Add `MinimalPlugins` or `DefaultPlugins` before `RatatuiPlugins`. Forwarding
  adds `InputPlugin` and `TimePlugin` only if they are absent, so adding them
  afterwards panics on a duplicate plugin.
- Terminal input forwarding is on by default. Replace
  `enable_input_forwarding: false` by disabling
  `bevy_ratatui::translation::TranslationPlugin`. That also removes `MouseCell`
  and focus reporting; raw messages and Ctrl+C handling stay. When
  `windowed` is enabled anywhere in the build the group has no
  `TranslationPlugin`, and `disable` panics on an absent plugin, so check
  first:

  ```rust
  use bevy::prelude::*;
  use bevy_ratatui::{RatatuiPlugins, translation::TranslationPlugin};

  let group = RatatuiPlugins.build();
  let group = if group.contains::<TranslationPlugin>() {
      group.disable::<TranslationPlugin>()
  } else {
      group
  };
  ```

  The `translation` module needs the `crossterm` feature; in a build without
  it, put the snippet behind your own `cfg`.
- Remove the `keyboard` and `mouse` Cargo features, which no longer exist.
- `windowed::WindowedCursor` is now `bevy_ratatui::MouseCell`.

## demo

![Made with VHS](https://vhs.charm.sh/vhs-2g0S6RgGGQHseTCNItEQhg.gif)

See the [demo example](examples/demo.rs) for the code and more information.
For splitting the terminal into regions with Ratatui layouts, see the
[layout example](examples/layout.rs), and the
[layout stress test](examples/layout_test.rs) for nested layouts, every
constraint and flex mode, and every widget. For a larger multi-file game
example, see the [snake example](examples/snake/README.md). For several
systems drawing one frame, see the [multi_draw example](examples/multi_draw.rs).

## features

- `windowed`: Render your ratatui application in a window instead of the
  terminal buffer. Reference the `demo` example for how to set up a Bevy
  project to handle either mode, [mouse](examples/mouse.rs) for dual-mode
  mouse input (`MouseCell`), [windowed_fonts](examples/windowed_fonts.rs) for
  custom font assets and sizing on `TerminalRenderConfig`, or
  [windowed_system_fonts](examples/windowed_system_fonts.rs) with
  `bevy/system_font_discovery` for OS font discovery. Rendered on the GPU via
  [bevy_terminal](https://github.com/gold-silver-copper/bevy_terminal); enables
  the Bevy features the windowed backend needs (windowing, rendering, text with
  `default_font`, and `bevy_ui`) and a set of platform defaults (X11 and
  Wayland, WebGL2, multithreading). The default font has a single face, so bold
  and italic text render as regular until you set bold and italic faces on
  `TerminalRenderConfig`.

  The context is a `Terminal<RatatuiBackend>` (it was soft_ratatui's
  `SoftBackend`, whose pixmap methods are gone), which is a breaking change for
  code naming the backend. The grid starts at 80×24 and follows the primary
  window. Configure the terminal through the `TerminalRenderConfig` component
  on the context, in `Startup` or later; see `bevy_ratatui::windowed`. Draw in
  `Update` (or in `PostUpdate` before `TerminalSystems::Sync`, when
  `bevy_terminal` reads the grid); drawing in `Last` shows one frame late.

  Because Cargo features are additive and unified across the dependency graph,
  enabling `bevy_ratatui/windowed` anywhere in a build switches
  `RatatuiContext` and `RatatuiPlugins` to the windowed backend for the entire
  build, and `ContextPlugin` then ignores its terminal session flags
  (`enable_kitty_protocol`, `enable_mouse_capture`).
  Libraries should leave enabling `windowed` to the application.
- `scrolling-regions`: Enable Ratatui's scrolling regions for every backend.
  Use this rather than `ratatui/scrolling-regions`, which leaves the windowed
  backend without the methods Ratatui then requires.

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
