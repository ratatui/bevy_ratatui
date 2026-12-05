# Migrating from 0.13 to the next release

This guide takes an app from bevy_ratatui 0.13.0 to the next release, one
change at a time, most common first. Each `before` is 0.13 code; each `after`
compiles against this release (the snippets are checked as doctests).

## Plugin setup: one group per backend

`RatatuiPlugins` is gone. The app picks its backend by adding that backend's
plugin group: `TerminalPlugins` (feature `crossterm`) with `MinimalPlugins`, or
`WindowedPlugins` (feature `windowed`) with `DefaultPlugins`. Cargo features now
only decide what compiles, so one binary with both features can choose at
runtime. `ContextPlugin` became `TerminalContextPlugin` and
`WindowedContextPlugin`, members of those groups.

```rust,ignore
// before
app.add_plugins((MinimalPlugins, RatatuiPlugins::default()));
app.add_plugins((MinimalPlugins, RatatuiPlugins { enable_kitty_protocol: false, ..default() }));
// windowed: the `windowed` feature switched RatatuiPlugins for the whole build
app.add_plugins((DefaultPlugins, RatatuiPlugins::default()));
```

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::{TerminalContextPlugin, TerminalPlugins, WindowedPlugins};

let mut app = App::new();
// after
app.add_plugins((MinimalPlugins, TerminalPlugins));
app.add_plugins((
    MinimalPlugins,
    TerminalPlugins.set(TerminalContextPlugin { enable_kitty_protocol: false }),
));
app.add_plugins((DefaultPlugins, WindowedPlugins));

// with both features, choose at runtime
if std::env::args_os().any(|a| a == "--windowed") {
    app.add_plugins((DefaultPlugins, WindowedPlugins));
} else {
    app.add_plugins((MinimalPlugins, TerminalPlugins));
}
```

An app gets exactly one backend: with both groups' context plugins, or one
group plus the other backend's context inserted by hand, setup returns an error
before any terminal session starts.

## Drawing: `RatatuiContext` is a system parameter

`RatatuiContext` is no longer a resource. It is a `SystemParam` that draws
through whichever context the app installed, so one draw system serves either
backend. Its `draw` returns Bevy's `Result`. For the rest of the `Terminal` API
(`size`, `current_buffer_mut`, `backend`, ...), and anything else that named
the resource (`Res<..>`, `init`, `resource_exists`, `remove_resource`), use the
concrete resource, `CrosstermContext` or `WindowedContext`. A system that takes
`RatatuiContext` cannot also take either concrete context.

```rust,ignore
// before
fn draw(mut context: ResMut<RatatuiContext>) -> Result {
    context.draw(|frame| frame.render_widget("hello", frame.area()))?;
    Ok(())
}
fn size(context: Res<RatatuiContext>) { let _ = context.size(); }
let inner = &context.0; // the tuple field
```

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::{CrosstermContext, RatatuiContext};

// after
fn draw(mut context: RatatuiContext) -> Result {
    context.draw(|frame| frame.render_widget("hello", frame.area()))?;
    Ok(())
}
fn size(context: Res<CrosstermContext>) -> Result {
    let _area = context.size()?;
    Ok(())
}
```

`RatatuiContext::draw` returns an error when there is no context, when there
are two, or when the terminal session has ended. `CrosstermContext` now derefs
to `Terminal<bevy_ratatui::SessionBackend>`, not
`Terminal<CrosstermBackend<Stdout>>`; code generic over `B: Backend` is
unaffected. Once its session has ended, every backend call that writes or
queries the terminal returns an error and writes nothing.

## Cargo features

`keyboard` and `mouse` are folded into `crossterm`. `std`, `async_executor`,
`libm` and `critical-section` are removed. Building with neither `crossterm` nor
`windowed` is a compile error.

```toml
# before
bevy_ratatui = { version = "0.13", default-features = false, features = ["crossterm", "keyboard", "mouse", "std"] }
# after
bevy_ratatui = { version = "0.14", default-features = false, features = ["crossterm"] }
```

With `windowed`, drop `keyboard`/`mouse`; if you build Bevy without its default
features and want its keyboard or mouse input, or `async_executor`, enable
`bevy/keyboard`, `bevy/mouse` or `bevy/async_executor` on your own `bevy`
dependency.

Both backends now turn on Ratatui's `scrolling-regions` feature, which adds
`scroll_region_up` and `scroll_region_down` to Ratatui's `Backend` trait for the
whole build. A custom `Backend` in the same build, yours or a dependency's, must
implement them.

## Imports: modules flattened, lifecycle plugins removed

The `context`, `cleanup`, `error`, `kitty` and `mouse` modules are gone, and so
is the `TerminalContext` trait. Contexts and plugins live at the crate root.
`CleanupPlugin`, `ErrorPlugin`, `KittyPlugin` and `MousePlugin` have no
replacement to add: the session restores the terminal itself, once and in
order, when the context drops, on `AppExit` and from a panic hook that
`CrosstermContext::init` installs (also under `panic = "abort"`).

```rust,ignore
// before
use bevy_ratatui::context::{CrosstermContext, TerminalContext};
use bevy_ratatui::kitty::KittyEnabled;
use bevy_ratatui::mouse::MouseEnabled;
use bevy_ratatui::error::ErrorPlugin;
```

```rust,no_run
// after
use bevy_ratatui::{ContextSystems, CrosstermContext, TerminalContextPlugin, TerminalMode};
use bevy_ratatui::{WindowedContext, WindowedContextPlugin};
```

## Keyboard: forwarded to Bevy input by default

`TerminalPlugins` includes `TerminalKeysPlugin` (formerly
`translation::TranslationPlugin`), on by default, so `ButtonInput<KeyCode>`,
`ButtonInput<Key>` and `KeyboardInput` work in a terminal in the same frame the
key arrives. The raw `KeyMessage`s are still sent. To keep only them, disable
the plugin.

```rust,ignore
// before: forwarding was opt-in
app.add_plugins(RatatuiPlugins { enable_input_forwarding: true, ..default() });
// raw messages only
app.add_plugins(RatatuiPlugins::default());
```

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::{TerminalKeysPlugin, TerminalPlugins};

let mut app = App::new();
// after
app.add_plugins((MinimalPlugins, TerminalPlugins));
// raw messages only
app.add_plugins((MinimalPlugins, TerminalPlugins.build().disable::<TerminalKeysPlugin>()));
```

`EmulationPolicy`, `Capability`, `Detected` and `Emulate` are removed, and so is
`InputSet::CheckEmulation`; order against `InputSet::EmitBevy` or
`InputSet::Post` instead. Only `ReleaseKey` is left to configure, and its
default changed from a one-second `Duration` to `Immediate`.

```rust,ignore
// before
use bevy_ratatui::translation::{Capability, Detected, EmulationPolicy};
app.insert_resource(EmulationPolicy::Manual(Capability::KEY_RELEASE));
fn sys(detected: Res<Detected>) { if detected.contains(Capability::KEY_RELEASE) { /* .. */ } }
```

```rust,no_run
use std::time::Duration;
use bevy::prelude::*;
use bevy_ratatui::translation::ReleaseKey;

let mut app = App::new();
// after: steady holds on terminals without key releases
app.insert_resource(ReleaseKey::Duration(Duration::from_millis(500)));
```

Behaviour you can notice without a compile error:

- **Key holds.** Whether a key waits for its release report is decided when it
  is pressed: it waits if the session reports releases (Kitty on, or the
  Windows console), otherwise `ReleaseKey` releases it. No later report changes
  that. Under the new default, a key held on a terminal without releases (for
  example xterm) turns off and on at each gap between repeats; use a
  `ReleaseKey::Duration` longer than the repeat delay for steady holds.
- **Focus loss** releases every key this crate holds (focus reporting is now on
  for each session), and so does the end of a session.
- Reports Bevy cannot represent (`F(0)`, `Null`, ...) are not forwarded; read
  them as `KeyMessage`. `KeyboardInput::window` is `Entity::PLACEHOLDER`; no
  stand-in window entity is spawned.

## Mouse: `TerminalMousePlugin`

`enable_mouse_capture` and `MousePlugin` are replaced by `TerminalMousePlugin`.
It turns on mouse capture for every session and forwards reports as Bevy's
`MouseButtonInput`, `MouseWheel` and `ButtonInput<MouseButton>`, plus
`MouseCell`, the cell under the mouse. `MouseMessage` is still sent. A windowed
app gets the same Bevy input from Bevy, and `MouseCell` from `WindowedPlugin`.

```rust,ignore
// before
app.add_plugins(RatatuiPlugins { enable_mouse_capture: true, ..default() });
fn click(mut messages: MessageReader<MouseMessage>) {
    for m in messages.read() {
        if let MouseEventKind::Down(_) = m.kind { /* m.column, m.row */ }
    }
}
```

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::{MouseCell, TerminalMousePlugin, TerminalPlugins};

let mut app = App::new();
// after
app.add_plugins((MinimalPlugins, TerminalPlugins, TerminalMousePlugin));
fn click(buttons: Res<ButtonInput<MouseButton>>, cell: Res<MouseCell>) {
    if buttons.just_pressed(MouseButton::Left)
        && let Some(position) = cell.0
    {
        let _ = (position.x, position.y);
    }
}
```

Mouse capture begins with the session's first update, so a `Startup` system
sees it off.

## Terminal modes: `mode_enabled` and `enable_mode`

The `KittyEnabled` and `MouseEnabled` resources are replaced by a query on the
context, and the per-mode enables by one method taking a `TerminalMode`
(`Paste`, `Kitty`, `Mouse`, `Focus`).

```rust,ignore
// before
fn sys(kitty: Option<Res<KittyEnabled>>, mouse: Option<Res<MouseEnabled>>) {
    let on = kitty.is_some();
}
```

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::{CrosstermContext, TerminalMode};

// after
fn sys(context: Res<CrosstermContext>) -> Result {
    let _kitty = context.mode_enabled(TerminalMode::Kitty);
    let _mouse = context.mode_enabled(TerminalMode::Mouse);
    // Ok(false) only for Kitty, when the terminal lacks it
    let _pushed: bool = context.enable_mode(TerminalMode::Kitty)?;
    Ok(())
}
```

The plugins turn the modes they need on for every session, including one the
app inserts: bracketed paste and Kitty (`TerminalContextPlugin`), focus
reporting (`TerminalKeysPlugin` or `TerminalMousePlugin`) and mouse capture
(`TerminalMousePlugin`). A mode that fails to turn on is retried every update,
and its first failure in a session is a `TerminalModeFailed` message.

Bracketed paste is new and on by default: a paste arrives as one `PasteMessage`
instead of a stream of `KeyMessage`s (and Bevy key input). Windows consoles
cannot report pastes, so it is not turned on there.

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::event::{PasteMessage, TerminalModeFailed};

fn paste(mut pastes: MessageReader<PasteMessage>, mut failed: MessageReader<TerminalModeFailed>) {
    for text in pastes.read() {
        let _: &str = &text.0;
    }
    for f in failed.read() {
        let _ = (f.mode, &f.error);
    }
}
```

## Suspend and resume: remove the context

`RatatuiContext::restore()` is gone. A `CrosstermContext` is the terminal
session: while it exists the terminal is in raw mode on the alternate screen,
and dropping it restores the terminal. To hand the terminal to another program,
remove the context, and insert a fresh `init()` once the removal has been
applied (in a later system or frame; `init` refuses while a session is active).
Do both in `Update`. Input is not read while there is no context, so the child
program gets the keys.

```rust,ignore
// before
fn edit(mut commands: Commands) -> Result {
    RatatuiContext::restore()?;
    std::process::Command::new("vi").status()?;
    commands.insert_resource(RatatuiContext::init()?);
    Ok(())
}
```

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::CrosstermContext;

#[derive(Resource)]
struct Editing;

// after: one frame suspends ...
fn suspend(mut commands: Commands) {
    commands.remove_resource::<CrosstermContext>(); // the drop restores the terminal
    commands.insert_resource(Editing);
}

// ... a later one runs the program and resumes; the plugins' modes are turned on again
fn resume(mut commands: Commands) -> Result {
    std::process::Command::new("vi").status()?;
    commands.insert_resource(CrosstermContext::init()?);
    commands.remove_resource::<Editing>();
    Ok(())
}

App::new().add_systems(Update, resume.run_if(resource_exists::<Editing>));
```

## When a session is refused or created

No code change, but an app can notice:

- **Stdout must be a terminal.** `CrosstermContext::init` (and so
  `TerminalPlugins`' setup) returns `stdout is not a terminal: run the app
  without redirecting stdout` when stdout is redirected, before touching the
  terminal. In 0.13, `app > out.txt` wrote escapes into the file.
- **The context exists from `Startup` on.** It is created in `PreStartup`, in
  the `ContextSystems` set, so `Startup` systems can use it. A context the app
  inserts before that set runs is kept instead of creating one.
- **Exit.** The context is removed in `Last`, in Bevy's `OnAppExitSystems`;
  write `AppExit` before that set.
- **At most 512 terminal reports per update.** A flood (an unbracketed paste, a
  mouse storm) no longer holds one frame forever; the rest arrive in the next
  updates, in order.
- **Windows console mode is restored exactly.** Ending a session sets the
  console input mode back to what it was, instead of turning on line input,
  echo and processed input.

## Apps that call `App::update` themselves

`TerminalKeysPlugin` and `TerminalMousePlugin` add `InputPlugin` (and the key
plugin `TimePlugin`) in `Plugin::finish` if absent, so plugin order does not
matter. A loop or test that calls `App::update` by hand must call `finish`
first, as `App::run` does.

```rust,ignore
// before
let mut app = App::new();
app.add_plugins((MinimalPlugins, RatatuiPlugins { enable_input_forwarding: true, ..default() }));
app.update();
```

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::TerminalPlugins;

// after
let mut app = App::new();
app.add_plugins((MinimalPlugins, TerminalPlugins));
app.finish();
app.update();
```

## Windowed backend: GPU rendering with `bevy_terminal`

`soft_ratatui` is replaced by `bevy_terminal_ratatui`, which draws the Ratatui
buffer on the GPU. `WindowedContext` derefs to
`Terminal<bevy_ratatui::windowed::RatatuiBackend>`, so code that named
`SoftBackend` or its pixmap methods no longer compiles. Fonts, sizing and the
cursor are set on the context's `TerminalRenderConfig` component, from
`Startup` on; what was drawn is read from its `TerminalTexture`.

```rust,ignore
// before
fn pixels(context: Res<RatatuiContext>) {
    let width = context.backend().get_pixmap_width();
}
```

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::{WindowedContext, windowed::{TerminalRenderConfig, TerminalSizing}};

// after
fn larger_text(mut config: Single<&mut TerminalRenderConfig, With<WindowedContext>>) {
    config.sizing = TerminalSizing::font(24.0);
}
```

Behaviour you can notice:

- **The grid fits the camera.** It starts at 80×24 (not 100×50) and every frame
  fills the viewport of the camera showing it (the whole window without a
  viewport), at the window's scale factor, instead of following
  `WindowResized`. A frame drawn at a grid that does not fit is never shown, so
  the first frames can be blank.
- **The camera.** The terminal is shown on Bevy UI's default camera, else the
  highest-order usable camera on the primary window, else a `Camera2d` the
  plugin spawns and despawns once the app has its own. It follows camera
  changes. In 0.13 the plugin always spawned a camera.
- **Fonts.** The default is Bevy's built-in font: ASCII and one face, so bold
  and italic look regular and other symbols need a font set on
  `TerminalRenderConfig` (box-drawing, block and braille are drawn without one).
- **Order.** Add `WindowedPlugin` (and `Assets<Image>`) before the context is
  inserted, as `WindowedPlugins` with `DefaultPlugins` does; otherwise the next
  `PreUpdate` returns an error. Draw in `Update`, or in `PostUpdate` before
  `TerminalSystems::Sync`.
