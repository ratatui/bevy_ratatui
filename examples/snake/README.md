# Snake example

A complete terminal game built with `bevy_ratatui`.

```sh
cargo run --example snake
cargo test --example snake
```

## Application pattern

1. `TerminalPlugins` initializes the terminal context and forwards its keys to Bevy's
   `KeyboardInput`.
2. A `PreUpdate` system translates those messages into the application's own `GameCommand`
   messages.
3. Chained `Update` systems sync terminal-dependent resources, apply commands and advance the
   game.
4. A `PostUpdate` system calls `CrosstermContext::draw`, so rendering sees the state the update
   produced and changes none of it.

## Module map

- [`main.rs`](main.rs) wires the app.
- [`controls.rs`](controls.rs) translates `KeyboardInput`s into `GameCommand`s.
- [`game_loop.rs`](game_loop.rs) holds the Bevy systems and `GameTiming`.
- [`terminal.rs`](terminal.rs) lays out and draws the game with Ratatui.
- [`game.rs`](game.rs), [`snake.rs`](snake.rs) and [`geometry.rs`](geometry.rs) hold the rules,
  independent of Bevy systems and the terminal.
- [`playfield.rs`](playfield.rs) derives the board from the terminal size.
- [`hud.rs`](hud.rs), [`terminal_cells.rs`](terminal_cells.rs) and
  [`snake_rendering.rs`](snake_rendering.rs) draw the text, the cells and the moving snake.

## Design notes

- Each logical cell is two terminal columns wide, so cells look square.
- The rules move on whole cells. Only the head and tail are drawn between cells, with Unicode
  eighth-block glyphs; the middle of the body stays on whole cells.
- A resize that changes the board restarts the round and keeps the high score. A terminal that is
  too small suspends the round without changing the pause state.
- Up to two turns are queued, so `Up, Left` pressed within one tick are both applied, on
  consecutive ticks. Direction keys accept key repeat; pause and restart do not.
- A collision starts a short wall-clock grace window in which a late turn can still save the
  round, after [Nokia's 1997 Snake][history-of-snake].
- After a stall, at most four movement steps are processed in one frame.

[history-of-snake]: https://www.itsnicethat.com/features/taneli-armanto-the-history-of-snake-design-legacies-230221
