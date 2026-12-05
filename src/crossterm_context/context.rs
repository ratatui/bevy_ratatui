use std::{
    io::{self, StdoutLock, Write, stderr, stdout},
    panic,
    sync::{
        Mutex, MutexGuard, Once,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::event::TerminalModeFailed;
use TerminalMode::{Focus, Kitty, Mouse, Paste};
use bevy::prelude::*;
use ratatui::{
    CompletedFrame, Frame, Terminal,
    backend::{Backend, ClearType, CrosstermBackend, WindowSize},
    buffer::{Buffer, Cell},
    crossterm::{
        ExecutableCommand, cursor,
        event::{
            DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
            EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags,
            PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
        },
        terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
    },
    layout::{Position, Size},
};

static ACTIVE: Mutex<Option<Session>> = Mutex::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn active() -> MutexGuard<'static, Option<Session>> {
    ACTIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Runs `f` on the session `id` if it is active. `ACTIVE` is a leaf lock: `f` only reads or records
/// state, with no I/O or caller code, so the panic hook can always take it.
fn session<R>(id: SessionId, f: impl FnOnce(&mut Session) -> R) -> io::Result<R> {
    active()
        .as_mut()
        .filter(|s| s.id == id)
        .map(f)
        .ok_or_else(|| io::Error::other("the crossterm session has ended: resume its context"))
}

/// A session's id, never reused in the process.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SessionId(u64);

/// A terminal mode that the plugins turn on for each session, in this order, as their docs say, and
/// that the session turns off at teardown.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum TerminalMode {
    /// Bracketed paste, so a paste arrives as one `PasteMessage`.
    Paste,
    /// The Kitty keyboard protocol, if the terminal supports it.
    Kitty,
    /// Mouse capture.
    Mouse,
    /// Focus reporting.
    Focus,
}

impl TerminalMode {
    const ALL: [Self; 4] = [Self::Paste, Self::Kitty, Self::Mouse, Self::Focus];

    fn write(self, out: &mut impl Write, on: bool) -> io::Result<()> {
        match (self, on) {
            (Self::Paste, true) => out.execute(EnableBracketedPaste),
            (Self::Paste, false) => out.execute(DisableBracketedPaste),
            (Self::Kitty, true) => {
                out.execute(PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::all()))
            }
            (Self::Kitty, false) => out.execute(PopKeyboardEnhancementFlags),
            (Self::Mouse, true) => out.execute(EnableMouseCapture),
            (Self::Mouse, false) => out.execute(DisableMouseCapture),
            (Self::Focus, true) => out.execute(EnableFocusChange),
            (Self::Focus, false) => out.execute(DisableFocusChange),
        }
        .map(drop)
    }
}

/// The Kitty protocol in a session: probed once, then pushed if supported.
#[derive(Clone, Copy, PartialEq, Eq)]
enum KittyState {
    Unprobed,
    Unsupported,
    Supported,
    Enabled,
}

// The input mode a session restores. Unix: raw mode is turned on unless it is on, and only then off
// again. Windows: crossterm's `disable_raw_mode` turns echo, line and processed input on, and its
// mouse capture restores the process's first mode, so `CONIN$`'s mode is always saved and set back;
// the console calls here name the failing call.
#[cfg(not(windows))]
struct Saved;
#[cfg(not(windows))]
impl Saved {
    fn enable_raw() -> io::Result<Option<Self>> {
        if terminal::is_raw_mode_enabled()? {
            return Ok(None);
        }
        terminal::enable_raw_mode().map(|()| Some(Self))
    }

    fn restore(self) -> io::Result<()> {
        terminal::disable_raw_mode()
    }
}

#[cfg(windows)]
struct Saved(u32);
#[cfg(windows)]
impl Saved {
    fn enable_raw() -> io::Result<Option<Self>> {
        let mode = console()?.mode().map_err(named("GetConsoleMode"))?;
        if !terminal::is_raw_mode_enabled()? {
            terminal::enable_raw_mode()?;
        }
        Ok(Some(Self(mode)))
    }

    fn restore(self) -> io::Result<()> {
        let set = console()?.set_mode(self.0);
        set.map_err(named(format!("SetConsoleMode({:#x})", self.0)))
    }
}

#[cfg(windows)]
fn console() -> io::Result<crossterm_winapi::ConsoleMode> {
    let handle = crossterm_winapi::Handle::current_in_handle().map_err(named("open"))?;
    Ok(handle.into())
}

/// Keeps the error's kind, not its OS code.
#[cfg(windows)]
fn named(call: impl std::fmt::Display) -> impl FnOnce(io::Error) -> io::Error {
    move |e| io::Error::new(e.kind(), format!("{call} on CONIN$: {e}"))
}

struct Session {
    id: SessionId,
    raw: Option<Saved>,
    /// The modes on, but Kitty, which `kitty` tracks.
    modes: Vec<TerminalMode>,
    kitty: KittyState,
    /// The modes whose failure to turn on was reported.
    reported: std::collections::HashSet<TerminalMode>,
}

impl Session {
    fn is_on(&self, mode: TerminalMode) -> bool {
        match mode {
            Kitty => self.kitty == KittyState::Enabled,
            Paste | Mouse | Focus => self.modes.contains(&mode),
        }
    }

    /// End the active session with this `id`, or for the panic hook (`None`) any. Takes it out under
    /// stdout's lock, which it holds through teardown, so a racing hook, `Drop`, `init` or draw
    /// cannot overtake it. Every step is tried, as one can fail and the next still work; returns
    /// the first error.
    fn end(id: Option<SessionId>) -> io::Result<()> {
        let mut out = stdout().lock();
        let Some(session) = active().take_if(|s| id.is_none_or(|id| id == s.id)) else {
            return Ok(());
        };
        let mut first_err = None;
        let mut record = |res: io::Result<()>| {
            if let Err(err) = res {
                first_err.get_or_insert(err);
            }
        };

        // Every mode off before the leave: Kitty's flags belong to the alternate screen.
        for mode in TerminalMode::ALL.into_iter().filter(|&m| session.is_on(m)) {
            record(mode.write(&mut out, false));
        }
        record(out.execute(LeaveAlternateScreen).map(drop));
        record(out.execute(cursor::Show).map(drop));
        if let Some(saved) = session.raw {
            record(saved.restore());
        }
        first_err.map_or(Ok(()), Err)
    }
}

/// The Ratatui backend of a [`CrosstermContext`]: crossterm's, writing to stdout, each call under
/// stdout's lock while its session is active. Once its session has ended, every call that writes
/// or queries the terminal (`size` and `window_size` included) returns an error first. It buffers
/// no output of its own. `draw` collects the cells into a `Vec` (an allocation per draw) before it
/// takes stdout, so the iterator, which may be caller code, never runs under that lock; it is
/// consumed (up to the first refused cell) even if the draw then fails. A coordinate of
/// `u16::MAX`, in `draw` or `set_cursor_position`, fails with [`io::ErrorKind::InvalidInput`], as
/// crossterm cannot move there.
#[derive(Debug)]
struct SessionBackend {
    id: SessionId,
    /// Set as its session ends: Ratatui's own `Drop` follows, and must write nothing.
    muted: bool,
}

impl SessionBackend {
    /// Runs `f` on stdout if this session is active, holding stdout's lock throughout; muted,
    /// nothing. No session can end or begin while stdout is held.
    fn gate<R: Default>(
        &mut self,
        f: impl FnOnce(&mut CrosstermBackend<&mut StdoutLock<'static>>) -> io::Result<R>,
    ) -> io::Result<R> {
        if self.muted {
            return Ok(R::default());
        }
        let mut out = stdout().lock();
        session(self.id, |_| ())?;
        f(&mut CrosstermBackend::new(&mut out))
    }
}

/// Crossterm's `MoveTo` adds one to each coordinate, which overflows at `u16::MAX`.
fn movable(x: u16, y: u16) -> io::Result<Position> {
    if x == u16::MAX || y == u16::MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot move the cursor to u16::MAX",
        ));
    }
    Ok(Position { x, y })
}

impl Backend for SessionBackend {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        // Refuse before advancing the iterator, then run it before taking stdout: caller code that
        // catches its own panic must not resume under the lock the hook restored with.
        if !self.muted {
            session(self.id, |_| ())?;
        }
        let cells: Vec<_> = content
            .map(|(x, y, cell)| movable(x, y).map(|_| (x, y, cell)))
            .collect::<io::Result<_>>()?;
        self.gate(|out| out.draw(cells.into_iter()))
    }

    fn append_lines(&mut self, n: u16) -> io::Result<()> {
        self.gate(|out| out.append_lines(n))
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.gate(|out| out.hide_cursor())
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.gate(|out| out.show_cursor())
    }

    /// Crossterm queries the cursor through stdout, under the lock held here.
    fn get_cursor_position(&mut self) -> io::Result<Position> {
        self.gate(|out| out.get_cursor_position())
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        // As in `draw`: refuse before the conversion, which may be caller code, then run it.
        if !self.muted {
            session(self.id, |_| ())?;
        }
        let Position { x, y } = position.into();
        let position = movable(x, y)?;
        self.gate(|out| out.set_cursor_position(position))
    }

    fn clear(&mut self) -> io::Result<()> {
        self.clear_region(ClearType::All)
    }

    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.gate(|out| out.clear_region(clear_type))
    }

    fn size(&self) -> io::Result<Size> {
        session(self.id, |_| ())?;
        CrosstermBackend::new(io::sink()).size()
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        session(self.id, |_| ())?;
        CrosstermBackend::new(io::sink()).window_size()
    }

    fn flush(&mut self) -> io::Result<()> {
        self.gate(|out| Backend::flush(out))
    }

    fn scroll_region_up(&mut self, region: std::ops::Range<u16>, n: u16) -> io::Result<()> {
        self.gate(|out| out.scroll_region_up(region, n))
    }

    fn scroll_region_down(&mut self, region: std::ops::Range<u16>, n: u16) -> io::Result<()> {
        self.gate(|out| out.scroll_region_down(region, n))
    }
}

/// The context of the crossterm backend: the terminal session, which it starts and ends in place,
/// and that session's Ratatui terminal. After successful setup,
/// [`TerminalContextPlugin`](crate::TerminalContextPlugin) has inserted an active one, which stays
/// for the app's life: its session ends at [`AppExit`](bevy::app::AppExit), or as it drops. To
/// run `$EDITOR`, say, [`suspend`](Self::suspend) it and [`resume`](Self::resume) it, in one
/// `Update` system: while suspended, [`draw`](Self::draw) returns `Ok(None)` without rendering,
/// and no input is read. The modes of the plugins in use follow every session, from its first
/// [`InputSet::Pre`](crate::event::InputSet::Pre): bracketed paste and Kitty
/// (`TerminalContextPlugin`), focus reporting ([`TerminalKeysPlugin`](crate::TerminalKeysPlugin)
/// or [`TerminalMousePlugin`](crate::TerminalMousePlugin)) and mouse capture
/// (`TerminalMousePlugin`). See [Drawing a frame](crate#drawing-a-frame) for the
/// one-`draw`-per-frame rule.
///
/// A panic hook ends the active session without the app: a context whose session ended so (a
/// caught panic) is revoked. It writes nothing more by any path, and its calls that write or query
/// the terminal return an error, until `resume` starts a session with a new Ratatui terminal (no
/// buffer, cursor or size carries over). Bytes std's stdout buffer kept after a failed write (a
/// full non-blocking stdout) are std's, and a later flush of stdout can send them. All its output,
/// and the panic hook's restore, holds stdout's lock throughout; the session lock is only taken
/// briefly inside it, never across I/O or caller code. So a panic inside a draw, or on a thread
/// that holds stdout's lock (in a `print!`, say), still restores. A thread that holds
/// `stdout().lock()` while it waits for a thread that panics deadlocks, as that hook needs the
/// lock. A hook on another thread also waits for a cursor query or Kitty probe in progress, which
/// waits for the terminal's reply.
#[derive(Resource, Debug, Default)]
pub struct CrosstermContext {
    live: Option<Live>,
}

/// A session's terminal, whose backend holds the session's id (its only copy).
#[derive(Debug)]
struct Live(Terminal<SessionBackend>);

impl Live {
    fn open() -> Result<Self> {
        if std::thread::panicking() {
            return Err("cannot initialize a terminal while panicking".into());
        }
        if !io::IsTerminal::is_terminal(&stdout()) {
            return Err("stdout is not a terminal: run the app without redirecting stdout".into());
        }
        install_hook();
        let busy = || "a crossterm session is already active: suspend its context first".into();
        if active().is_some() {
            return Err(busy());
        }
        // No session can begin or end while stdout is held: this check holds to the publish.
        let mut out = stdout().lock();
        if active().is_some() {
            return Err(busy());
        }
        let id = NEXT_ID.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1));
        let id = SessionId(id.map_err(|n| format!("no session id after {n}: restart the app"))?);
        let raw = Saved::enable_raw()?;
        if let Err(err) = out.execute(EnterAlternateScreen) {
            // The enter's error comes first; a failed rollback is named in it.
            return Err(match raw.map_or(Ok(()), Saved::restore) {
                Ok(()) => err,
                Err(e) => io::Error::new(err.kind(), format!("{err}; restoring input: {e}")),
            }
            .into());
        }
        *active() = Some(Session {
            id,
            raw,
            modes: Vec::new(),
            kitty: KittyState::Unprobed,
            reported: default(),
        });
        // Built once its session is active, as the backend's size query is gated; a failure ends it.
        match Terminal::new(SessionBackend { id, muted: false }) {
            Ok(terminal) => Ok(Self(terminal)),
            Err(err) => Err(match Session::end(Some(id)) {
                Ok(()) => err,
                Err(e) => io::Error::new(err.kind(), format!("{err}; restoring the terminal: {e}")),
            }
            .into()),
        }
    }

    fn id(&self) -> SessionId {
        self.0.backend().id
    }

    /// Ends its session if still active, not one that replaced it, muted first: Ratatui's own
    /// `Drop` follows, and must write nothing.
    fn end(&mut self) -> io::Result<()> {
        self.0.backend_mut().muted = true;
        Session::end(Some(self.id()))
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Err(err) = self.end() {
            let _ = writeln!(stderr(), "Failed to restore terminal: {err}");
        }
    }
}

/// Runs `read` under stdout's lock while session `id` is active, so no panic hook can end it
/// meanwhile; `None` once it is not.
pub(crate) fn while_active<R>(id: SessionId, read: impl FnOnce() -> R) -> Option<R> {
    let _out = stdout().lock();
    // The only error is that the session is not active.
    session(id, |_| ()).ok().map(|()| read())
}

impl CrosstermContext {
    /// A context with its session started: [`default`](Self::default), which is suspended, then
    /// [`resume`](Self::resume).
    pub fn init() -> Result<Self> {
        let mut context = Self::default();
        context.resume()?;
        Ok(context)
    }

    /// Start a session, unless this context's is active, installing a process-wide panic hook
    /// before changing modes. Refused, with the terminal untouched, while panicking, when stdout is
    /// not a terminal, and while another context's session is active. A revoked context that
    /// fails to resume stays revoked.
    pub fn resume(&mut self) -> Result<()> {
        if !self.is_active() {
            self.live = Some(Live::open()?);
        }
        Ok(())
    }

    /// End this context's session, restoring the terminal: its modes off, the alternate screen
    /// left, the cursor shown and the input mode restored. Every step is tried; returns the first
    /// error, the context suspended all the same. Nothing to do while suspended; a revoked
    /// context is suspended without I/O.
    pub fn suspend(&mut self) -> io::Result<()> {
        self.live.take().map_or(Ok(()), |mut live| live.end())
    }

    /// Whether this context's session is active: neither suspended nor ended by a panic hook.
    pub fn is_active(&self) -> bool {
        self.active_id().is_some()
    }

    /// The plugin's end of the session at exit, as dropping does: a failure is only printed.
    pub(crate) fn end(&mut self) {
        self.live = None;
    }

    fn live(&self) -> io::Result<&Live> {
        let suspended = || io::Error::other("the crossterm context is suspended: resume it first");
        self.live.as_ref().ok_or_else(suspended)
    }

    /// Runs `f` on this context's session; an error while suspended or revoked.
    fn with_session<R>(&self, f: impl FnOnce(&mut Session) -> R) -> io::Result<R> {
        session(self.live()?.id(), f)
    }

    /// This context's session id while it owns the active session; a caught panic can end it early.
    pub(crate) fn active_id(&self) -> Option<SessionId> {
        // The only errors are that it is suspended or revoked.
        self.with_session(|s| s.id).ok()
    }

    /// Render one frame, as [`Terminal::draw`] does; `Ok(None)` while suspended. Neither calls
    /// `render` while suspended or revoked: its size query, before `render`, is refused then. If
    /// a panic hook ends the session while `render` runs (another thread panics and the app
    /// catches it), nothing of the frame is written and `draw` returns an error.
    pub fn draw(
        &mut self,
        render: impl FnOnce(&mut Frame),
    ) -> io::Result<Option<CompletedFrame<'_>>> {
        let Some(Live(terminal)) = &mut self.live else {
            return Ok(None);
        };
        terminal.draw(render).map(Some)
    }

    /// The buffer of the frame being composed, for systems that each render part of one frame:
    /// fitted to the terminal first (cleared only when its size changed); `Ok(None)` while
    /// suspended. Present it once with [`present_buffer`](Self::present_buffer), as the
    /// [multi_draw example](crate#drawing-a-frame) does.
    pub fn frame_buffer(&mut self) -> io::Result<Option<&mut Buffer>> {
        let Some(Live(terminal)) = &mut self.live else {
            return Ok(None);
        };
        terminal.autoresize()?;
        Ok(Some(terminal.current_buffer_mut()))
    }

    /// Write the frame composed in [`frame_buffer`](Self::frame_buffer), showing the cursor at
    /// `cursor` or hiding it, and start the next one, as
    /// [`Terminal::apply_buffer_with_cursor`] does; nothing while suspended.
    pub fn present_buffer(&mut self, cursor: Option<Position>) -> io::Result<()> {
        if let Some(Live(terminal)) = &mut self.live {
            terminal.apply_buffer_with_cursor(cursor)?;
        }
        Ok(())
    }

    /// The terminal's size in cells; an error while suspended or revoked.
    pub fn size(&self) -> io::Result<Size> {
        self.live()?.0.size()
    }

    /// The terminal's size in cells and pixels; an error while suspended or revoked.
    pub fn window_size(&self) -> io::Result<WindowSize> {
        self.with_session(|_| ())?;
        CrosstermBackend::new(io::sink()).window_size()
    }

    /// The plugin's startup of the context it created: each mode's first failure is reported (and
    /// retried each update), then the context installed.
    pub(crate) fn install(
        self,
        modes: &[TerminalMode],
        commands: &mut Commands,
        failed: &mut MessageWriter<TerminalModeFailed>,
    ) {
        failed.write_batch(self.apply(modes));
        commands.insert_resource(self);
    }

    /// Turns on each of `modes` not yet on, in order, and returns each mode's first failure in the
    /// session. Every mode is tried: each fails at once while earlier bytes are stuck.
    pub(crate) fn apply(&self, modes: &[TerminalMode]) -> Vec<TerminalModeFailed> {
        let mut failed = Vec::new();
        for mode in TerminalMode::ALL.into_iter().filter(|m| modes.contains(m)) {
            // Crossterm cannot read pastes on Windows: not tried, so not reported.
            let result = if mode == Paste && cfg!(windows) {
                Ok(())
            } else {
                self.enable_mode(mode).map(drop)
            };
            // Kitty is optional: a failed probe or push is reported, not one that is retried (it
            // would block, or stuck bytes refused it) nor a probe that found no support.
            let report = |s: &mut Session| {
                (mode != Kitty || s.kitty != KittyState::Unprobed) && s.reported.insert(mode)
            };
            if let Err(error) = result
                && self.with_session(report).is_ok_and(|r| r)
            {
                failed.push(TerminalModeFailed { mode, error });
            }
        }
        failed
    }

    /// Whether this context's session is active with `mode` on.
    pub fn mode_enabled(&self, mode: TerminalMode) -> bool {
        self.with_session(|s| s.is_on(mode)).is_ok_and(|on| on)
    }

    /// Turn `mode` on for this session (nothing to do if it is on); returns `Ok(true)` once it is
    /// on, and `Ok(false)` only for [`TerminalMode::Kitty`] when support was not established (the
    /// terminal lacks it, or an earlier probe failed). A failed write is rolled back, best effort,
    /// and returns its error; so does a call while suspended or revoked.
    ///
    /// - [`Paste`](TerminalMode::Paste): a paste arrives as one
    ///   [`PasteMessage`](crate::event::PasteMessage). On Windows, crossterm cannot read pastes:
    ///   this returns [`io::ErrorKind::Unsupported`] without writing anything.
    /// - [`Kitty`](TerminalMode::Kitty): the terminal is probed once per session: a failed probe,
    ///   which may have waited for a reply, returns its error, and later calls return `Ok(false)`
    ///   without probing again, unless the probe failed because output would block. The probe
    ///   holds stdout's lock, so no restore can come between it and the push; a panic hook on
    ///   another thread waits for it.
    pub fn enable_mode(&self, mode: TerminalMode) -> io::Result<bool> {
        if mode == Paste && cfg!(windows) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let id = self.live()?.id();
        // `out` is held throughout: `ACTIVE` only to read, then record, the state.
        let mut out = stdout().lock();
        if mode == Kitty && session(id, |s| s.kitty)? == KittyState::Unprobed {
            // Bytes stuck from an earlier failure fail this first, as for the write below.
            out.flush()?;
            let probe = terminal::supports_keyboard_enhancement();
            if !matches!(&probe, Err(err) if err.kind() == io::ErrorKind::WouldBlock) {
                let probed = match probe {
                    Ok(true) => KittyState::Supported,
                    Ok(false) | Err(_) => KittyState::Unsupported,
                };
                session(id, |s| s.kitty = probed)?;
            }
            probe?;
        }
        if mode == Kitty
            && matches!(
                session(id, |s| s.kitty)?,
                KittyState::Unprobed | KittyState::Unsupported
            )
        {
            return Ok(false);
        }
        if session(id, |s| s.is_on(mode))? {
            return Ok(true);
        }
        // Bytes stuck from an earlier failure fail this first, so nothing more queues.
        out.flush()?;
        if let Err(err) = mode.write(&mut out, true) {
            // A failed flush may still send the escape; the rollback is best effort, and the
            // enable's error is the one to report.
            let _ = mode.write(&mut out, false);
            return Err(err);
        }
        session(id, |s| match mode {
            Kitty => s.kitty = KittyState::Enabled,
            Paste | Mouse | Focus => s.modes.push(mode),
        })
        .map(|()| true)
    }
}

fn install_hook() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            // A panic hook has no caller to return an error to, and stderr is the terminal.
            let _ = Session::end(None);
            previous(info);
        }));
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Publishes a session without touching the terminal, for tests of its checks.
    pub(crate) fn fake_session() -> SessionId {
        let id = SessionId(NEXT_ID.fetch_add(1, Ordering::Relaxed));
        let (modes, kitty, reported) = (Vec::new(), KittyState::Unprobed, default());
        *active() = Some(Session {
            id,
            raw: None,
            modes,
            kitty,
            reported,
        });
        id
    }

    /// Ends the session `id` as a panic hook would, without touching the terminal.
    pub(crate) fn revoke(id: SessionId) {
        active().take_if(|s| s.id == id);
    }

    #[test]
    fn a_stale_backend_refuses_before_caller_code() {
        struct Panics;
        impl From<Panics> for Position {
            fn from(_: Panics) -> Self {
                unreachable!("a stale call ran the caller's conversion")
            }
        }
        // Ids start at 1: 0 was never active.
        let mut stale = SessionBackend {
            id: SessionId(0),
            muted: false,
        };
        let advanced = std::iter::once_with(|| -> (u16, u16, &Cell) { panic!("advanced") });
        let refused = [
            stale.draw(advanced).is_err(),
            stale.set_cursor_position(Panics).is_err(),
            stale.get_cursor_position().is_err(),
            stale.hide_cursor().is_err(),
            stale.show_cursor().is_err(),
            stale.append_lines(1).is_err(),
            stale.clear().is_err(),
            stale.scroll_region_up(0..2, 1).is_err(),
            stale.scroll_region_down(0..2, 1).is_err(),
            stale.size().is_err(),
            stale.window_size().is_err(),
            Backend::flush(&mut stale).is_err(),
        ];
        assert_eq!(refused, [true; 12], "a stale call reported success");
        for (x, y) in [(u16::MAX, 0), (0, u16::MAX)] {
            let kind = movable(x, y).map_err(|e| e.kind());
            assert_eq!(
                kind,
                Err(io::ErrorKind::InvalidInput),
                "moved to ({x}, {y})"
            );
        }
    }
}
