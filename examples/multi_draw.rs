//! Several independent draw systems composing one frame, in a terminal or (with the `windowed`
//! feature) a window.
//!
//! A second `context.draw` in one frame starts from a cleared buffer and erases the first, so
//! `draw` is taken apart: each contributor in [`DrawSystems`] renders into the buffer that
//! [`begin_frame`] lends, and [`present_frame`] runs after the set and presents it. [`Compose`]
//! does both for either backend: `CrosstermContext::frame_buffer` and `present_buffer` in a
//! terminal (no buffer while suspended), `Terminal::autoresize`, `current_buffer_mut` and
//! `apply_buffer_with_cursor` in a window. Four rules, marked `Rule N` in the code:
//!
//! 1. Fit the buffer to the terminal (which each contributor's buffer does) never on an idle
//!    frame: a resize clears the screen, so a redraw must follow.
//! 2. Present only a started pass. Presenting an untouched buffer writes a blank frame.
//! 3. On a frame that presents, every contributor must render; what is left unpainted is blank.
//! 4. Pass the cursor through the resource: `get_frame().set_cursor_position(..)` is dropped,
//!    as only `draw` and `try_draw` read it. Presenting with `None` hides the cursor.
//!
//! Keys:
//! - Up & Down: select a note
//! - Left & Right: move the cursor in the editor
//! - C: show or hide the cursor
//! - P: redraw every frame, or only when something changed (watch the frame counter)
//! - Q or Esc: quit

#[cfg(not(feature = "windowed"))]
use std::time::Duration;

#[cfg(not(feature = "windowed"))]
use bevy::app::ScheduleRunnerPlugin;
use bevy::{
    app::AppExit,
    input::{ButtonState, keyboard::KeyboardInput},
    prelude::*,
};
#[cfg(not(feature = "windowed"))]
use bevy_ratatui::{CrosstermContext as Context, TerminalPlugins};
#[cfg(feature = "windowed")]
use bevy_ratatui::{WindowedContext as Context, WindowedPlugins};
use ratatui::{
    Terminal,
    backend::Backend,
    buffer::Buffer,
    layout::{Constraint, Layout, Position, Rect},
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, List, ListState, Paragraph, StatefulWidget, Widget},
};

fn main() -> Result {
    color_eyre::install()?;

    let mut app = App::new();

    #[cfg(not(feature = "windowed"))]
    app.add_plugins((
        MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(Duration::from_secs_f32(
            1. / 60.,
        ))),
        TerminalPlugins,
    ));

    #[cfg(feature = "windowed")]
    app.add_plugins((DefaultPlugins, WindowedPlugins));

    app.add_plugins(multi_draw).run();

    Ok(())
}

fn multi_draw(app: &mut App) {
    app.init_resource::<Ui>()
        .init_resource::<FramePass>()
        // Skipping the whole set makes a frame idle: the pass never starts.
        .configure_sets(Update, DrawSystems.run_if(needs_redraw))
        .add_systems(
            Update,
            (
                // Chained: later systems paint over earlier ones where areas overlap.
                (draw_chrome, draw_sidebar, draw_editor)
                    .chain()
                    .in_set(DrawSystems),
                present_frame.after(DrawSystems),
                input.before(DrawSystems),
            ),
        );
}

/// The systems that contribute to the frame.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct DrawSystems;

#[derive(Resource, Default)]
struct FramePass {
    /// Whether a contributor has rendered into the current buffer this frame.
    started: bool,
    /// Where to show the cursor this frame; hidden if unset.
    cursor: Option<Position>,
}

/// A frame composed by several systems, in either backend.
trait Compose {
    /// The frame's buffer, fitted to the terminal (Rule 1); `None` while there is no session.
    fn buffer(&mut self) -> Result<Option<&mut Buffer>>;
    /// Writes the buffer, then shows the cursor there, or hides it.
    fn present(&mut self, cursor: Option<Position>) -> Result;
}

impl<B: Backend<Error: Send + Sync + 'static>> Compose for Terminal<B> {
    fn buffer(&mut self) -> Result<Option<&mut Buffer>> {
        self.autoresize()?;
        Ok(Some(self.current_buffer_mut()))
    }

    fn present(&mut self, cursor: Option<Position>) -> Result {
        self.apply_buffer_with_cursor(cursor)?;
        Ok(())
    }
}

#[cfg(feature = "windowed")]
impl Compose for Context {
    fn buffer(&mut self) -> Result<Option<&mut Buffer>> {
        Compose::buffer(&mut **self)
    }

    fn present(&mut self, cursor: Option<Position>) -> Result {
        Compose::present(&mut **self, cursor)
    }
}

#[cfg(not(feature = "windowed"))]
impl Compose for Context {
    fn buffer(&mut self) -> Result<Option<&mut Buffer>> {
        Ok(self.frame_buffer()?)
    }

    fn present(&mut self, cursor: Option<Position>) -> Result {
        Ok(self.present_buffer(cursor)?)
    }
}

/// Called by every contributor: the buffer to render into, if there is a session to draw for.
fn begin_frame<'a>(
    context: &'a mut impl Compose,
    pass: &mut FramePass,
) -> Result<Option<&'a mut Buffer>> {
    let buffer = context.buffer()?;
    pass.started |= buffer.is_some();
    Ok(buffer)
}

/// Writes the composed buffer to the backend, if anything was drawn into it.
fn present(context: &mut impl Compose, pass: &mut FramePass) -> Result {
    // Rule 4: taken first, so an idle frame or an error leaves no stale position.
    let cursor = pass.cursor.take();
    // Rule 2: reset even when nothing is presented.
    if !std::mem::take(&mut pass.started) {
        return Ok(());
    }
    context.present(cursor)
}

fn present_frame(mut context: ResMut<Context>, mut pass: ResMut<FramePass>) -> Result {
    present(&mut *context, &mut pass)
}

/// Rule 3: the condition covers the whole set, so every contributor renders or none does.
/// A real app redrawing on change would also redraw on resize.
fn needs_redraw(ui: Res<Ui>) -> bool {
    !ui.redraw_on_change || ui.is_changed()
}

fn draw_chrome(
    mut context: ResMut<Context>,
    mut pass: ResMut<FramePass>,
    ui: Res<Ui>,
    mut frames: Local<u32>,
) -> Result {
    let Some(buf) = begin_frame(&mut *context, &mut pass)? else {
        return Ok(());
    };
    *frames = frames.wrapping_add(1);
    render_chrome(&ui, *frames, &Panes::split(buf.area), buf);
    Ok(())
}

fn draw_sidebar(
    mut context: ResMut<Context>,
    mut pass: ResMut<FramePass>,
    ui: Res<Ui>,
    mut list: Local<ListState>,
) -> Result {
    let Some(buf) = begin_frame(&mut *context, &mut pass)? else {
        return Ok(());
    };
    render_sidebar(&ui, &mut list, Panes::split(buf.area).sidebar, buf);
    Ok(())
}

fn draw_editor(mut context: ResMut<Context>, mut pass: ResMut<FramePass>, ui: Res<Ui>) -> Result {
    let Some(buf) = begin_frame(&mut *context, &mut pass)? else {
        return Ok(());
    };
    let cursor = render_editor(&ui, Panes::split(buf.area).editor, buf);
    // Rule 4: only set, never cleared, so another contributor's request survives.
    if cursor.is_some() {
        pass.cursor = cursor;
    }
    Ok(())
}

/// The regions of the frame, which each contributor computes from its area.
struct Panes {
    header: Rect,
    sidebar: Rect,
    editor: Rect,
    footer: Rect,
}

impl Panes {
    fn split(area: Rect) -> Self {
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(area);
        let [sidebar, editor] =
            Layout::horizontal([Constraint::Length(18), Constraint::Fill(1)]).areas(body);
        Self {
            header,
            sidebar,
            editor,
            footer,
        }
    }
}

fn render_chrome(ui: &Ui, frames: u32, panes: &Panes, buf: &mut Buffer) {
    let on_off = |on| if on { "on" } else { "off" };
    let redraw = if ui.redraw_on_change {
        "on change"
    } else {
        "every frame"
    };
    Line::from(format!(
        " multi_draw | frame {frames} | redraw: {redraw} | cursor: {}",
        on_off(ui.cursor),
    ))
    .style(Modifier::REVERSED)
    .render(panes.header, buf);
    Line::from(" Up/Down note | Left/Right cursor | C cursor | P redraw | Q quit")
        .style(Modifier::DIM)
        .render(panes.footer, buf);
}

fn render_sidebar(ui: &Ui, list: &mut ListState, area: Rect, buf: &mut Buffer) {
    list.select(Some(ui.selected));
    let notes = List::new(NOTES.iter().map(|note| note.title))
        .block(Block::bordered().title(" Notes "))
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    StatefulWidget::render(notes, area, buf, list);
}

/// Renders the selected note and returns where its cursor belongs, if it is shown.
fn render_editor(ui: &Ui, area: Rect, buf: &mut Buffer) -> Option<Position> {
    let block = Block::bordered().title(" Editor ");
    let inner = block.inner(area);
    Paragraph::new(ui.note().body)
        .block(block)
        .render(area, buf);
    let last_column = inner.width.checked_sub(1)?;
    (ui.cursor && inner.height > 0)
        .then(|| Position::new(inner.x.saturating_add(ui.column.min(last_column)), inner.y))
}

struct Note {
    title: &'static str,
    body: &'static str,
}

const NOTES: [Note; 3] = [
    Note {
        title: "Groceries",
        body: "Tea, oat milk, two lemons.",
    },
    Note {
        title: "Ideas",
        body: "A terminal that is also a window.",
    },
    Note {
        title: "Todo",
        body: "Draw once per frame.",
    },
];

/// The state every contributor reads; `is_changed` drives redrawing on change.
#[derive(Resource)]
struct Ui {
    selected: usize,
    /// The cursor's column in the note's text.
    column: u16,
    cursor: bool,
    redraw_on_change: bool,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            selected: 0,
            column: 0,
            cursor: true,
            redraw_on_change: false,
        }
    }
}

#[derive(Clone, Copy)]
enum Action {
    Previous,
    Next,
    Left,
    Right,
    ToggleCursor,
    ToggleRedraw,
}

impl Ui {
    fn note(&self) -> &'static Note {
        const EMPTY: Note = Note {
            title: "",
            body: "",
        };
        NOTES.get(self.selected).unwrap_or(&EMPTY)
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::Previous => self.selected = self.selected.saturating_sub(1),
            Action::Next => {
                self.selected = self
                    .selected
                    .saturating_add(1)
                    .min(NOTES.len().saturating_sub(1));
            }
            Action::Left => self.column = self.column.saturating_sub(1),
            Action::Right => self.column = self.column.saturating_add(1),
            Action::ToggleCursor => self.cursor = !self.cursor,
            Action::ToggleRedraw => self.redraw_on_change = !self.redraw_on_change,
        }
        // Keep the cursor on the note's text, or just past its end.
        let end = u16::try_from(self.note().body.chars().count()).unwrap_or(u16::MAX);
        self.column = self.column.min(end);
    }
}

/// The same system in either backend: Bevy's input. Navigation acts on each press and
/// auto-repeat; toggles act once per press.
fn input(
    mut keys: MessageReader<KeyboardInput>,
    mut ui: ResMut<Ui>,
    mut exit: MessageWriter<AppExit>,
) {
    for key in keys.read() {
        if key.state != ButtonState::Pressed {
            continue;
        }
        let action = match key.key_code {
            KeyCode::KeyQ | KeyCode::Escape => {
                exit.write_default();
                continue;
            }
            KeyCode::ArrowUp => Action::Previous,
            KeyCode::ArrowDown => Action::Next,
            KeyCode::ArrowLeft => Action::Left,
            KeyCode::ArrowRight => Action::Right,
            KeyCode::KeyC if !key.repeat => Action::ToggleCursor,
            KeyCode::KeyP if !key.repeat => Action::ToggleRedraw,
            _ => continue,
        };
        ui.apply(action);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::schedule::{LogLevel, ScheduleBuildSettings, ScheduleLabel};
    use ratatui::backend::TestBackend;

    use super::*;

    const SIDEBAR: &str = " Notes ";
    const EDITOR: &str = "Tea, oat milk, two lemons.";
    const FOOTER: &str = "Up/Down note";

    /// Runs the contributors' render helpers and [`present`] on any backend.
    fn frame(terminal: &mut impl Compose, pass: &mut FramePass, ui: &Ui) -> Result<Rect> {
        fn buffer<'a>(
            terminal: &'a mut impl Compose,
            pass: &mut FramePass,
        ) -> Result<&'a mut Buffer> {
            begin_frame(terminal, pass)?.ok_or_else(|| "no session".into())
        }
        let buf = buffer(&mut *terminal, &mut *pass)?;
        render_chrome(ui, 0, &Panes::split(buf.area), buf);
        let buf = buffer(&mut *terminal, &mut *pass)?;
        let sidebar = Panes::split(buf.area).sidebar;
        render_sidebar(ui, &mut ListState::default(), sidebar, buf);
        let buf = buffer(&mut *terminal, &mut *pass)?;
        let area = buf.area;
        let cursor = render_editor(ui, Panes::split(area).editor, buf);
        if cursor.is_some() {
            pass.cursor = cursor;
        }
        present(terminal, pass)?;
        Ok(area)
    }

    fn screen(terminal: &Terminal<TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        let width = usize::from(buffer.area.width);
        let mut out = String::new();
        for (index, cell) in buffer.content().iter().enumerate() {
            if index > 0 && width > 0 && index % width == 0 {
                out.push('\n');
            }
            out.push_str(cell.symbol());
        }
        out
    }

    #[test]
    fn contributors_compose_one_frame_where_two_draws_overwrite() -> Result {
        let ui = Ui::default();

        // Two `draw` calls: the second erases the first.
        let mut twice = Terminal::new(TestBackend::new(60, 8))?;
        twice.draw(|frame| {
            let area = Panes::split(frame.area()).sidebar;
            render_sidebar(&ui, &mut ListState::default(), area, frame.buffer_mut());
        })?;
        assert!(screen(&twice).contains(SIDEBAR));
        twice.draw(|frame| {
            let area = Panes::split(frame.area()).editor;
            render_editor(&ui, area, frame.buffer_mut());
        })?;
        assert!(!screen(&twice).contains(SIDEBAR) && screen(&twice).contains(EDITOR));

        // The pattern: every region and the cursor are on screen.
        let mut terminal = Terminal::new(TestBackend::new(60, 8))?;
        let mut pass = FramePass::default();
        frame(&mut terminal, &mut pass, &ui)?;
        assert!(!pass.started && pass.cursor.is_none());
        let composed = screen(&terminal);
        for text in ["multi_draw", SIDEBAR, EDITOR, FOOTER] {
            assert!(composed.contains(text), "{text:?} is missing");
        }
        let editor = Panes::split(Rect::new(0, 0, 60, 8)).editor;
        assert!(terminal.backend().cursor_visible());
        assert_eq!(
            terminal.backend().cursor_position(),
            Position::new(editor.x + 1, editor.y + 1)
        );

        // An idle frame changes nothing.
        present(&mut terminal, &mut pass)?;
        assert_eq!(screen(&terminal), composed);
        assert!(terminal.backend().cursor_visible());

        // A frame in which nobody asks for the cursor hides it.
        let hidden = Ui {
            cursor: false,
            ..Ui::default()
        };
        frame(&mut terminal, &mut pass, &hidden)?;
        assert!(!terminal.backend().cursor_visible());
        assert!(screen(&terminal).contains(EDITOR));

        // A resize is adopted by the next drawn frame.
        terminal.backend_mut().resize(70, 12);
        assert_eq!(terminal.current_buffer_mut().area, Rect::new(0, 0, 60, 8));
        assert_eq!(
            frame(&mut terminal, &mut pass, &ui)?,
            Rect::new(0, 0, 70, 12)
        );
        let resized_area = Rect::new(0, 0, 70, 12);
        assert_eq!(terminal.backend().buffer().area, resized_area);
        let resized = screen(&terminal);
        for text in ["multi_draw", SIDEBAR, EDITOR, FOOTER] {
            assert!(resized.contains(text), "{text:?} is missing after a resize");
        }

        // Degenerate editor panes hide or clamp the cursor.
        let tiny = Rect::new(0, 0, 2, 2);
        assert_eq!(render_editor(&ui, tiny, &mut Buffer::empty(tiny)), None);
        let moved = Ui {
            column: 10,
            ..Ui::default()
        };
        let narrow = Rect::new(0, 0, 4, 3);
        assert_eq!(
            render_editor(&moved, narrow, &mut Buffer::empty(narrow)),
            Some(Position::new(2, 1))
        );
        Ok(())
    }

    #[cfg(feature = "windowed")]
    #[test]
    fn an_idle_resize_keeps_the_frame_until_the_next_draw() -> Result {
        fn grid(app: &App) -> &bevy_ratatui::windowed::TerminalGrid {
            app.world().resource::<Context>().backend().grid()
        }
        fn resize(app: &mut App, columns: u16, rows: u16) {
            let mut context = app.world_mut().resource_mut::<Context>();
            Terminal::backend_mut(&mut context).resize(columns, rows);
        }

        let mut app = App::new();
        app.insert_resource(Context::init()?)
            .add_message::<KeyboardInput>()
            .add_plugins(multi_draw);
        app.update();
        let size = grid(&app).size();
        let composed = grid(&app).to_string();
        for text in ["multi_draw", SIDEBAR, EDITOR, FOOTER] {
            assert!(composed.contains(text), "{text:?} is missing");
        }
        let editor = Panes::split(Rect::new(0, 0, size.width, size.height)).editor;
        assert!(grid(&app).cursor_visible());
        assert_eq!(
            grid(&app).cursor_position(),
            bevy_ratatui::windowed::CellPosition::new(editor.x + 1, editor.y + 1)
        );

        // Redraw on change only: the change draws one more frame, the next is idle.
        app.world_mut()
            .resource_mut::<Ui>()
            .apply(Action::ToggleRedraw);
        app.update();
        let drawn = grid(&app).to_string();
        assert!(drawn.contains("redraw: on change"));
        app.update();
        assert_eq!(grid(&app).to_string(), drawn);

        // An idle resize keeps Ratatui's buffer size and the last frame.
        resize(&mut app, 30, 6);
        app.update();
        assert_eq!(
            app.world_mut()
                .resource_mut::<Context>()
                .current_buffer_mut()
                .area,
            Rect::new(0, 0, size.width, size.height)
        );
        assert!(grid(&app).row_text(0).starts_with(" multi_draw | frame"));
        assert!(grid(&app).to_string().contains(SIDEBAR));
        resize(&mut app, size.width, size.height);
        app.update();
        assert_eq!(grid(&app).to_string(), drawn);

        // The next change draws at the new size.
        resize(&mut app, 60, 10);
        {
            let mut ui = app.world_mut().resource_mut::<Ui>();
            ui.apply(Action::Next);
            ui.apply(Action::ToggleCursor);
        }
        app.update();
        assert_eq!(
            (grid(&app).size().width, grid(&app).size().height),
            (60, 10)
        );
        assert!(!grid(&app).cursor_visible());
        assert!(grid(&app).row_text(9).contains(FOOTER));
        let redrawn = grid(&app).to_string();
        for text in ["multi_draw", SIDEBAR, "A terminal that is also a window."] {
            assert!(redrawn.contains(text), "{text:?} is missing after a resize");
        }
        Ok(())
    }

    #[test]
    fn systems_schedule_without_ambiguities() {
        let mut app = App::new();
        #[cfg(feature = "windowed")]
        {
            use bevy_ratatui::windowed::{TerminalSystems, WindowedPlugin};
            // `bevy_terminal` leaves its own two `Build` systems unordered.
            app.add_plugins(WindowedPlugin).configure_sets(
                PostUpdate,
                TerminalSystems::Build.ambiguous_with(TerminalSystems::Build),
            );
        }
        app.add_plugins(multi_draw);

        for label in [Update.intern(), PostUpdate.intern()] {
            app.edit_schedule(label, |schedule| {
                schedule.set_build_settings(ScheduleBuildSettings {
                    ambiguity_detection: LogLevel::Error,
                    ..default()
                });
            });
            // Build only: running would need a terminal or a window.
            let built = app.world_mut().schedule_scope(label, |world, schedule| {
                schedule
                    .initialize(world)
                    .map_err(|error| error.to_string(schedule.graph(), world))
            });
            assert!(
                built.is_ok(),
                "{label:?}: {}",
                built.err().unwrap_or_default()
            );
        }
    }
}
