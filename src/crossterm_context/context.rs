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
    Terminal,
    backend::{Backend, ClearType, CrosstermBackend, WindowSize},
    buffer::Cell,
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
        .ok_or_else(|| io::Error::other("crossterm session is not active"))
}

/// A session's id, unique to each [`CrosstermContext::init`].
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

/// The Ratatui backend of a [`CrosstermContext`]: crossterm's, writing to stdout, each call (and
/// each [`io::Write`] call) under stdout's lock while its session is active. Once its session has
/// ended (a caught panic, a replacement), every call that writes or queries the terminal returns an
/// error first; `size` and `window_size` write nothing, are not gated, and may return `Ok`. It
/// buffers no output of its own; bytes that std's stdout buffer keeps after a failed write (a full
/// non-blocking stdout) are std's, and a later flush of stdout can send them, as before. `draw`
/// collects the cells into a `Vec` (an allocation per draw) before it takes stdout, so the
/// iterator, which may be caller code, never runs under that lock; it is consumed (up to the first
/// refused cell) even if the draw then fails. A coordinate of `u16::MAX`, in `draw` or
/// `set_cursor_position`, fails with [`io::ErrorKind::InvalidInput`], as crossterm cannot move
/// there.
#[derive(Debug)]
pub struct SessionBackend {
    id: SessionId,
    /// Set as its context drops: Ratatui's own `Drop` follows, and must write nothing.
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
            // So a muted `Write::write` returns `Ok(0)`; unreachable, as only `Drop` mutes.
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

impl Write for SessionBackend {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.gate(|out| out.write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.gate(|out| Write::flush(out))
    }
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
        CrosstermBackend::new(io::sink()).size()
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        CrosstermBackend::new(io::sink()).window_size()
    }

    fn flush(&mut self) -> io::Result<()> {
        Write::flush(self)
    }

    fn scroll_region_up(&mut self, region: std::ops::Range<u16>, n: u16) -> io::Result<()> {
        self.gate(|out| out.scroll_region_up(region, n))
    }

    fn scroll_region_down(&mut self, region: std::ops::Range<u16>, n: u16) -> io::Result<()> {
        self.gate(|out| out.scroll_region_down(region, n))
    }
}

/// The context of the crossterm backend: a Ratatui [`Terminal`] that is the terminal session.
/// Dropping it restores the terminal (`commands.remove_resource` drops it). To suspend (to run
/// `$EDITOR`, say), remove the `CrosstermContext`, then insert a fresh [`init`](Self::init) once
/// the removal has been applied: `commands.remove_resource` is deferred, so `init` in the same
/// system is refused; do both in `Update`. The modes of the plugins in use follow every session:
/// bracketed paste and Kitty ([`TerminalContextPlugin`](crate::TerminalContextPlugin)), focus
/// reporting ([`TerminalKeysPlugin`](crate::TerminalKeysPlugin) or
/// [`TerminalMousePlugin`](crate::TerminalMousePlugin)) and mouse capture (`TerminalMousePlugin`).
/// See [Drawing a frame](crate#drawing-a-frame) for the one-`draw`-per-frame rule.
///
/// Once its session has ended, it writes nothing more by any path (see [`SessionBackend`]). All its
/// output, and the panic hook's restore, holds stdout's lock throughout; the session lock is only
/// taken briefly inside it, never across I/O or caller code. So a panic inside a draw, or on a
/// thread that holds stdout's lock (in a `print!`, say), still restores. A thread that holds
/// `stdout().lock()` while it waits for a thread that panics deadlocks, as that hook needs the
/// lock. A hook on another thread also waits for a cursor query or Kitty probe in progress, which
/// waits for the terminal's reply. Swapping the terminal or backend between contexts through
/// `DerefMut` moves the session authority with it, and is unsupported.
#[derive(Resource, Deref, DerefMut, Debug)]
pub struct CrosstermContext {
    #[deref]
    terminal: Terminal<SessionBackend>,
    id: SessionId,
}

impl CrosstermContext {
    /// Start a terminal session, installing a process-wide panic hook before changing modes.
    /// Refused, with the terminal untouched, while panicking or when stdout is not a terminal.
    pub fn init() -> Result<Self> {
        if std::thread::panicking() {
            return Err("cannot initialize a terminal while panicking".into());
        }
        if !io::IsTerminal::is_terminal(&stdout()) {
            return Err("stdout is not a terminal: run the app without redirecting stdout".into());
        }
        install_hook();
        if active().is_some() {
            return Err("a crossterm session is already active".into());
        }
        let id = SessionId(NEXT_ID.fetch_add(1, Ordering::Relaxed));
        let terminal = Terminal::new(SessionBackend { id, muted: false })?;
        // No session can begin or end while stdout is held: this check holds to the publish.
        let mut out = stdout().lock();
        if active().is_some() {
            return Err("a crossterm session is already active".into());
        }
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
        Ok(Self { terminal, id })
    }

    /// This context's session id while it owns the active session; a caught panic can end it early.
    pub(crate) fn active_id(&self) -> Option<SessionId> {
        // The only error is that this session is not active.
        session(self.id, |s| s.id).ok()
    }

    /// Turns `mode` on, with `out` held throughout: `ACTIVE` only to read, then record, the state.
    fn turn_on(&self, out: &mut StdoutLock<'static>, mode: TerminalMode) -> io::Result<()> {
        if session(self.id, |s| s.is_on(mode))? {
            return Ok(());
        }
        // Bytes stuck from an earlier failure fail this first, so nothing more queues.
        out.flush()?;
        if let Err(err) = mode.write(out, true) {
            // A failed flush may still send the escape; the rollback is best effort, and the
            // enable's error is the one to report.
            let _ = mode.write(out, false);
            return Err(err);
        }
        session(self.id, |s| match mode {
            Kitty => s.kitty = KittyState::Enabled,
            Paste | Mouse | Focus => s.modes.push(mode),
        })
    }

    /// Turns on each of `modes` not yet on, in order, and returns each mode's first failure in the
    /// session. Every mode is tried: each fails at once while earlier bytes are stuck.
    pub(crate) fn apply(&self, modes: &[TerminalMode]) -> Vec<TerminalModeFailed> {
        let mut failed = Vec::new();
        for mode in TerminalMode::ALL.into_iter().filter(|m| modes.contains(m)) {
            let result = match mode {
                // Crossterm cannot read pastes on Windows.
                Paste if cfg!(windows) => Ok(()),
                Kitty => self.enable_kitty_protocol().map(drop),
                Paste | Mouse | Focus => self.turn_on(&mut stdout().lock(), mode),
            };
            // Kitty is optional: only a failed push, once the probe found it, is reported.
            let report = |s: &mut Session| {
                (mode != Kitty || s.kitty == KittyState::Supported) && s.reported.insert(mode)
            };
            if let Err(error) = result
                && session(self.id, report).is_ok_and(|r| r)
            {
                failed.push(TerminalModeFailed { mode, error });
            }
        }
        failed
    }

    fn enabled(&self, mode: TerminalMode) -> bool {
        session(self.id, |s| s.is_on(mode)).is_ok_and(|on| on)
    }

    /// Enable the Kitty keyboard protocol if supported; returns whether it is enabled. The terminal
    /// is probed once per session: a failed probe, which may have waited for a reply, returns its
    /// error, and later calls return `Ok(false)` without probing again, unless the probe failed
    /// because output would block. The probe holds stdout's lock, so no restore can come between it
    /// and the push; a panic hook on another thread waits for it.
    pub fn enable_kitty_protocol(&self) -> io::Result<bool> {
        let mut out = stdout().lock();
        if session(self.id, |s| s.kitty)? == KittyState::Unprobed {
            // Bytes stuck from an earlier failure fail this first, as for the enables.
            out.flush()?;
            let probe = terminal::supports_keyboard_enhancement();
            if !matches!(&probe, Err(err) if err.kind() == io::ErrorKind::WouldBlock) {
                let probed = match probe {
                    Ok(true) => KittyState::Supported,
                    Ok(false) | Err(_) => KittyState::Unsupported,
                };
                session(self.id, |s| s.kitty = probed)?;
            }
            probe?;
        }
        match session(self.id, |s| s.kitty)? {
            KittyState::Unprobed | KittyState::Unsupported => Ok(false),
            KittyState::Supported | KittyState::Enabled => {
                self.turn_on(&mut out, Kitty).map(|()| true)
            }
        }
    }

    /// Whether this session has the Kitty keyboard protocol enabled.
    pub fn kitty_enabled(&self) -> bool {
        self.enabled(Kitty)
    }

    /// Enable bracketed paste for this session, so a paste arrives as one
    /// [`PasteMessage`](crate::event::PasteMessage). On Windows, crossterm cannot read pastes: this
    /// returns [`io::ErrorKind::Unsupported`] without writing anything.
    pub fn enable_bracketed_paste(&self) -> io::Result<()> {
        if cfg!(windows) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        self.turn_on(&mut stdout().lock(), Paste)
    }

    /// Enable focus reporting for this session.
    pub fn enable_focus_reporting(&self) -> io::Result<()> {
        self.turn_on(&mut stdout().lock(), Focus)
    }

    /// Whether this session reports focus changes.
    pub fn focus_reporting_enabled(&self) -> bool {
        self.enabled(Focus)
    }

    /// Enable mouse capture for this session.
    pub fn enable_mouse_capture(&self) -> io::Result<()> {
        self.turn_on(&mut stdout().lock(), Mouse)
    }

    /// Whether this session captures mouse input.
    pub fn mouse_enabled(&self) -> bool {
        self.enabled(Mouse)
    }
}

impl Drop for CrosstermContext {
    fn drop(&mut self) {
        self.terminal.backend_mut().muted = true;
        if let Err(err) = Session::end(Some(self.id)) {
            let _ = writeln!(stderr(), "Failed to restore terminal: {err}");
        }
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
