# Migrating from 0.13 to 0.14

This guide takes an app from bevy_ratatui 0.13.0 to 0.14.0, one change at a
time, most common first. Each `before` is 0.13 code; each `after` compiles
against 0.14 (the snippets are checked as doctests).

## Plugin setup: one group per backend

`RatatuiPlugins` is gone. The app picks its backend by adding that backend's
plugin group: `TerminalPlugins` (feature `crossterm`) with `MinimalPlugins`, or
`WindowedPlugins` (feature `windowed`) with `DefaultPlugins`. Cargo features now
only decide what compiles, so one binary with both features can choose at
runtime. `ContextPlugin` became `TerminalContextPlugin` and
`WindowedContextPlugin`, members of those groups.

```rust,ignore
// before: one of
app.add_plugins((MinimalPlugins, RatatuiPlugins::default()));
app.add_plugins((MinimalPlugins, RatatuiPlugins { enable_kitty_protocol: false, ..default() }));
// windowed: the `windowed` feature switched RatatuiPlugins for the whole build
app.add_plugins((DefaultPlugins, RatatuiPlugins::default()));
```

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::{TerminalContextPlugin, TerminalPlugins, WindowedPlugins};

// after: one of, each on its own App (adding a plugin twice panics)
App::new().add_plugins((MinimalPlugins, TerminalPlugins));
App::new().add_plugins((
    MinimalPlugins,
    TerminalPlugins.set(TerminalContextPlugin { enable_kitty_protocol: false }),
));
App::new().add_plugins((DefaultPlugins, WindowedPlugins));

// or, with both features, choose at runtime
let mut app = App::new();
if std::env::args_os().any(|a| a == "--windowed") {
    app.add_plugins((DefaultPlugins, WindowedPlugins));
} else {
    app.add_plugins((MinimalPlugins, TerminalPlugins));
}
```

`TerminalPlugins` needs no other plugin: an app that adds its own
`ScheduleRunnerPlugin` and never added `MinimalPlugins` keeps that shape. If
rustc suggests importing `ratatui_plugin` instead of `RatatuiPlugins`, ignore
it: that is a private module, not a plugin group.

An app gets exactly one backend: with both groups' context plugins, or one
group plus the other backend's context inserted before `ContextSystems`, setup
returns an error instead of creating a context. It cannot undo a session the
app already started: a hand-inserted `CrosstermContext::init()` has entered the
alternate screen before setup runs. A second context inserted later makes
`RatatuiContext::draw` return an error.

## Drawing: `RatatuiContext` is a system parameter

`RatatuiContext` is no longer a resource. It is a `SystemParam` that draws
through whichever context the app installed, so one draw system serves either
backend. Its `draw` returns Bevy's `Result` of an `Option`: `Ok(None)`, without
calling the closure, while the terminal session is suspended. For anything else
that named the resource (`Res<..>`, `init`, `size`), use the concrete resource,
`CrosstermContext` or `WindowedContext` (0.13's `context::DefaultContext` alias
is gone too). A system that takes `RatatuiContext` cannot also take either
concrete context: Bevy panics on that access conflict when the system is first
initialized.

```rust,ignore
// before
fn draw(mut context: ResMut<RatatuiContext>) -> Result {
    context.draw(|frame| frame.render_widget("hello", frame.area()))?;
    Ok(())
}
fn size(context: Res<RatatuiContext>) {
    let _ = context.size();
    let _inner = &context.0; // the tuple field
}
fn compose(mut context: ResMut<RatatuiContext>) -> Result {
    context.autoresize()?;
    let area = context.current_buffer_mut().area;
    "hello".render(area, context.current_buffer_mut());
    context.apply_buffer_with_cursor(None)?;
    Ok(())
}
```

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::{CrosstermContext, RatatuiContext};
use ratatui::widgets::Widget;

// after
fn draw(mut context: RatatuiContext) -> Result {
    context.draw(|frame| frame.render_widget("hello", frame.area()))?;
    Ok(())
}
fn size(context: Res<CrosstermContext>) -> Result {
    if context.is_active() {
        let _area = context.size()?;
    }
    Ok(())
}
// alternative: several systems composing one frame (do not run next to `draw`
// in the same frame; the second call replaces the first)
fn compose(mut context: ResMut<CrosstermContext>) -> Result {
    if let Some(buffer) = context.frame_buffer()? {
        "hello".render(buffer.area, buffer); // fitted to the terminal first
    }
    context.present_buffer(None)?; // nothing while suspended
    Ok(())
}
App::new().add_systems(Update, (draw, size));
App::new().add_systems(Update, compose);
```

`RatatuiContext::draw` returns an error when there is no context, when there
are two, or when a panic hook has ended the terminal session. `CrosstermContext`
no longer derefs to `Terminal`, and no method lends one out: `draw`,
`frame_buffer`/`present_buffer`, `size`, `window_size` and `is_active` replace
the `Terminal` API (`clear`, direct `Terminal` cursor queries/writes and
`backend` methods have no substitute; set the cursor inside `draw` or via
`present_buffer(Some(position))`). `size` and `window_size` return an error
while the session is suspended or ended. `WindowedContext` still derefs to its
`Terminal`.

## Cargo features

`keyboard` and `mouse` are folded into `crossterm`, which also turns on
`bevy/std`. `std`, `async_executor`, `libm` and `critical-section` are removed.
Building with neither `crossterm` nor `windowed` is a compile error. The crate
now declares `rust-version = "1.97.1"` and depends on `bevy` `0.20` and
`ratatui` `0.30.1`.

```toml
# before
bevy_ratatui = { version = "0.13", default-features = false, features = ["crossterm", "keyboard", "mouse", "std"] }
# after
bevy_ratatui = { version = "0.14", default-features = false, features = ["crossterm"] }
```

Neither backend enables `bevy/async_executor`, which 0.13's default features
did: if you build Bevy without its default features, enable it on your own
`bevy` dependency to keep that executor. With `windowed`, drop
`keyboard`/`mouse`, and enable `bevy/keyboard` or `bevy/mouse` there if you want
Bevy's keyboard or mouse input.

Both backends now turn on Ratatui's `scrolling-regions` feature, which adds
`scroll_region_up` and `scroll_region_down` to Ratatui's `Backend` trait for the
whole build. A custom `Backend` in the same build, yours or a dependency's, must
implement them.

## Imports: modules flattened, lifecycle plugins removed

The `context`, `cleanup`, `error`, `kitty` and `mouse` modules are gone, and so
is the `TerminalContext` trait. Contexts and plugin groups live at the crate
root (`EventPlugin` stays in `event`, `WindowedPlugin` in `windowed`).
`MousePlugin` became `TerminalMousePlugin` (see Mouse). `CleanupPlugin`,
`ErrorPlugin` and `KittyPlugin` have no replacement to add: the session
restores the terminal itself, once and in order, when it is suspended, when the
context drops, on `AppExit` and from a panic hook that starting a session
installs (also under `panic = "abort"`). `EventPlugin` now reads terminal input
only while a `CrosstermContext` session is active: with no context (for
example, your own terminal setup), no terminal messages are polled, so typing
Ctrl+C is not handled by the plugin.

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

// after: forwarded
App::new().add_plugins((MinimalPlugins, TerminalPlugins));
// or raw messages only
App::new().add_plugins((MinimalPlugins, TerminalPlugins.build().disable::<TerminalKeysPlugin>()));
```

`EmulationPolicy`, `Capability`, `Detected` and `Emulate` are removed, and so is
`InputSet::CheckEmulation`; order against `InputSet::EmitBevy` or
`InputSet::Post` instead, and delete code that only showed them. `InputSet` is
now ordered around Bevy's `InputSystems` in `PreUpdate` (`EmitBevy` before,
`Post` after), so with `InputPlugin` installed `ButtonInput` is ready in `Post`.
Only `ReleaseKey` is left to configure. It keeps its four variants (`Immediate`,
`Duration`, `FrameCount` and `OnNextKey`), but its default changed from a
one-second `Duration` to `Immediate`, and `Duration` now uses real time
(`Time<Real>`) rather than virtual `Time`.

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

- **Key holds and repeats.** Whether a key waits for its release report is
  decided when it is pressed: it waits if the session reports releases (Kitty on,
  or the Windows console), otherwise `ReleaseKey` releases it. No later report
  changes that. Under the new default, a key held on a terminal without releases
  (for example xterm) turns off and on at each gap between repeats; use a
  `ReleaseKey::Duration` longer than the repeat delay for steady holds.
  Forwarded `Repeat` reports now emit `ButtonState::Pressed` with `repeat: true`
  instead of synthetic release/repress pairs, and `KeyboardInput::text` is
  `None` on releases and Ctrl/Alt/Super/Hyper/Meta chords.
- **Taps normally span two updates.** A press and release read in one poll
  arrive in two updates, so `ButtonInput` readers see the key down. Focus loss
  and bursts of more than 32 pending keys skip that staging; read `KeyMessage`
  for unstaged timing.
- **Focus loss** releases every key and mouse button this crate holds (the key
  and mouse plugins turn on focus reporting for each session), and so does the
  end of a session.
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

// after: a left-click shortcut that reads state, in `Update`
fn click(buttons: Res<ButtonInput<MouseButton>>, cell: Res<MouseCell>) {
    if buttons.just_pressed(MouseButton::Left)
        && let Some(position) = cell.0
    {
        let _ = (position.x, position.y);
    }
}
App::new()
    .add_plugins((MinimalPlugins, TerminalPlugins, TerminalMousePlugin))
    .add_systems(Update, click);
```

`MouseCell` is one cell per update, not per report, and in a terminal requires
`TerminalMousePlugin` (`Res<MouseCell>` fails without it). Like a key tap, a
click read in one poll normally spans two updates, with `MouseCell` on the
press's cell in the first. Focus loss and bursts of more than 32 reports skip
that staging: if that update includes a `Down` press, `MouseCell` shows the
last press's cell and the final cell (`None` after focus loss) follows an
update later; with no press in that update, the final cell (`None` on focus
loss) shows at once. For every button and each report's own coordinates, keep
the `MouseMessage` reader above. Mouse capture begins with the session's first
update, so a `Startup` system sees it off.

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
    if context.is_active() {
        // Ok(true) once on (including if already on); Ok(false) only for Kitty
        // when support was not established. Errors while suspended or revoked,
        // or if the probe or write fails.
        let _enabled: bool = context.enable_mode(TerminalMode::Kitty)?;
    }
    Ok(())
}
App::new().add_systems(Update, sys);
```

A system that draws and also asks about a mode takes `ResMut<CrosstermContext>`
alone, since it cannot also take `RatatuiContext`, and draws through it. That
`draw` returns an `io::Result` (`?` converts it), `Ok(None)` while suspended.

```rust,no_run
use bevy::prelude::*;
use bevy_ratatui::{CrosstermContext, TerminalMode};

// after: 0.13's `ResMut<RatatuiContext>` next to `Option<Res<KittyEnabled>>`
fn draw(mut context: ResMut<CrosstermContext>) -> Result {
    let kitty = context.mode_enabled(TerminalMode::Kitty);
    let text = if kitty { "Kitty on" } else { "Kitty off" };
    context.draw(|frame| frame.render_widget(text, frame.area()))?;
    Ok(())
}
App::new().add_systems(Update, draw);
```

The plugins turn the modes they need on for every session, including one the
app inserts or resumes: bracketed paste and Kitty (`TerminalContextPlugin`),
focus reporting (`TerminalKeysPlugin` or `TerminalMousePlugin`) and mouse
capture (`TerminalMousePlugin`). They do so in `InputSet::Pre` of the session's
first update, so a `Startup` system sees every mode off, Kitty included; check
Kitty in `Update`. A mode that fails to turn on is retried every update, and its
first failure in a session is a `TerminalModeFailed` message, the plugin's
first session included (the context stays installed), except: bracketed paste
on Windows is not attempted; a Kitty probe that finds no support is quiet; and
one that would block is retried quietly. A probe that fails (no reply in time)
is reported once and not repeated, as it can wait for 2 seconds.

Bracketed paste is new and on by default: a paste arrives as one `PasteMessage`
instead of a stream of `KeyMessage`s (and Bevy key input). Windows consoles
cannot report pastes, so it is not turned on there. Turning off
`enable_kitty_protocol` keeps paste; an app that needs pastes as keys disables
`TerminalContextPlugin` and then inserts `CrosstermContext::init()?` itself and
suspends it on `AppExit`.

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
App::new().add_systems(Update, paste);
```

## Suspend and resume: in place

`RatatuiContext::restore()` is gone. The `CrosstermContext` stays installed
for the app's life; `suspend()` ends its session, restoring the terminal, and
`resume()` starts a new one, whose modes the plugins turn on again. Do both in
one `Update` system, around the program that takes the terminal. No input is
read while suspended, so the child program gets the keys, and drawing needs no
run condition: a suspended context draws nothing.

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
use bevy_ratatui::{CrosstermContext, RatatuiContext, event::KeyMessage};
use bevy_ratatui::crossterm::event::{KeyCode, KeyEventKind};

// after
fn edit(mut keys: MessageReader<KeyMessage>, mut context: ResMut<CrosstermContext>) -> Result {
    // Press only: with the Kitty protocol, the terminal also reports the key's
    // release, which would run the editor a second time. Clear the reader to
    // discard the rest of this update's messages before suspending.
    let open = keys.read().any(|k| {
        k.kind == KeyEventKind::Press && k.modifiers.is_empty() && k.code == KeyCode::Char('e')
    });
    if open {
        keys.clear();
        context.suspend()?;
        let editor = std::process::Command::new("vi").status();
        context.resume()?; // resume even if the editor failed to start
        editor?;
    }
    Ok(())
}

fn draw(mut context: RatatuiContext) -> Result {
    context.draw(|frame| frame.render_widget("hello", frame.area()))?;
    Ok(())
}

App::new().add_systems(Update, (edit, draw));
```

## When a session is refused or created

No code change, but an app can notice:

- **Stdout must be a terminal.** `CrosstermContext::init` (and so
  `TerminalPlugins`' setup) returns `stdout is not a terminal: run the app
  without redirecting stdout` when stdout is redirected, before touching the
  terminal. In 0.13, `app > out.txt` wrote escapes into the file. Setup gives
  that error to Bevy's error handler, not to `main`: the default handler
  panics, so the app exits with the panic (code 101 when unwinding) and has
  written nothing. `App::set_error_handler` chooses otherwise.
- **The context exists from `Startup` on.** It is created in `PreStartup`, in
  the `ContextSystems` set, so `Startup` systems can use it (its modes come on
  in the first update). A context the app inserts before that set runs is kept
  as it is, even suspended (`CrosstermContext::default()`), instead of creating
  one. The initial state's `OnEnter` runs before `PreStartup`, so it sees no
  context.
- **The resource means installed, not active.** It stays while suspended and
  after exit, so `resource_exists::<CrosstermContext>`, `Added` and removal
  observers no longer track the session: ask `is_active()`.
- **Exit.** The session ends in `Last`, in Bevy's `OnAppExitSystems`, and the
  context stays, inactive; write `AppExit` before that set.
- **At most 512 terminal reports per update, and focus changes end the batch.**
  A flood (an unbracketed paste, a mouse storm) no longer holds one frame
  forever, and a focus change (`FocusLost` or `FocusGained`) ends the batch
  after that report so input on either side is handled on separate frames.
  Reports crossterm has already read wait, in order, for the next updates. On
  Unix, bytes still in the kernel may wait for crossterm's next wake-up, which
  only new input brings.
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
App::new().add_systems(Startup, larger_text);
```

Behaviour you can notice:

- **The grid fits the camera.** It starts at 80×24 (not 100×50) and in
  `PreUpdate`, once measured and while the viewport is visible, fills the
  visible part of the camera's viewport (the whole window without a viewport),
  at the window's scale factor times `UiScale`, instead of following
  `WindowResized` (a minimized window keeps its grid; manual
  `backend_mut().resize(..)` and `TerminalRenderConfig::raster.scale` are
  overwritten each `PreUpdate`). A texture is shown only while measured and
  fitted to that viewport, so the first frames, a replaced context (including
  `*context = WindowedContext::init()?`) until refitted, and loading or failed
  measurement states are blank.
- **The camera.** The terminal is shown on Bevy UI's default camera if it is an
  active `Camera2d`/`Camera3d` on the primary window with room for a cell, else
  the highest-order such camera, else a fallback `Camera2d` the plugin spawns,
  keeps while no app camera qualifies (including in a window smaller than a
  cell), and despawns once the app has its own. It follows camera changes. In
  0.13 the plugin always spawned a camera.
- **Fonts.** The default is Bevy's built-in font: ASCII and one face, so bold
  and italic look regular and other symbols need a font set on
  `TerminalRenderConfig` (box-drawing, block and braille are drawn without one).
- **Order.** Add `WindowedPlugin` (and `Assets<Image>`) before the context is
  inserted, as `WindowedPlugins` with `DefaultPlugins` does; otherwise the next
  `PreUpdate` returns an error. Draw in `Update`, or in `PostUpdate` before
  `TerminalSystems::Sync`.
