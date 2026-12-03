use std::{
    io::{self, Write, stderr, stdout},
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
        ExecutableCommand, QueueableCommand, cursor,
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

struct Session {
    id: SessionId,
    raw: bool,
    /// The modes on, but Kitty, which `kitty` tracks.
    modes: Vec<TerminalMode>,
    kitty: KittyState,
    /// The modes whose failure to turn on was reported.
    reported: std::collections::HashSet<TerminalMode>,
    /// Whether its writer holds frame bytes that a failed flush could not send.
    stuck: bool,
}

impl Session {
    fn is_on(&self, mode: TerminalMode) -> bool {
        match mode {
            Kitty => self.kitty == KittyState::Enabled,
            Paste | Mouse | Focus => self.modes.contains(&mode),
        }
    }

    fn turn_on(&mut self, mode: TerminalMode) -> io::Result<()> {
        if self.is_on(mode) {
            return Ok(());
        }
        let mut out = stdout();
        // Bytes stuck from an earlier failure fail this first, so nothing more queues.
        self.unstuck()?;
        out.flush()?;
        if let Err(err) = mode.write(&mut out, true) {
            // A failed flush may still send the escape; the rollback is best effort, and the
            // enable's error is the one to report.
            let _ = mode.write(&mut out, false);
            return Err(err);
        }
        match mode {
            Kitty => self.kitty = KittyState::Enabled,
            Paste | Mouse | Focus => self.modes.push(mode),
        }
        Ok(())
    }

    fn unstuck(&self) -> io::Result<()> {
        if self.stuck {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(())
    }

    /// End the active session with this `id`, or for the panic hook (`None`) any. Holds `ACTIVE`
    /// throughout so a racing hook, `Drop`, or `init` cannot overtake it; returns the first error.
    fn end(id: Option<SessionId>) -> io::Result<()> {
        let mut guard = active();
        let Some(session) = guard.take_if(|s| id.is_none_or(|id| id == s.id)) else {
            return Ok(());
        };
        // Queued in memory, then sent with one write and one flush. Every mode off before the
        // leave: Kitty's flags belong to the alternate screen.
        let mut restore = Vec::new();
        let queued = TerminalMode::ALL
            .into_iter()
            .filter(|&m| session.is_on(m))
            .try_for_each(|mode| mode.write(&mut restore, false))
            .and_then(|()| restore.queue(LeaveAlternateScreen).map(drop))
            .and_then(|()| restore.queue(cursor::Show).map(drop));
        let mut out = stdout().lock();
        let sent = out.write_all(&restore).and_then(|()| out.flush());
        let raw = session
            .raw
            .then(terminal::disable_raw_mode)
            .unwrap_or(Ok(()));
        queued.and(sent).and(raw)
    }
}

/// The unsent bytes past which a [`SessionBackend`] refuses more.
const MAX_HELD: usize = 1 << 20;
type Queue<'a> = CrosstermBackend<&'a mut Vec<u8>>;

/// The Ratatui backend of a [`CrosstermContext`]: crossterm's, over a writer (its [`io::Write`])
/// that holds the bytes until a flush, then sends them only while the context's session is
/// active. Once that session has ended (a caught panic, a replacement), every write is dropped
/// with an error, and the cursor is not queried. Over 1 MiB unsent, a draw, command or write
/// retries them, then fails with `WouldBlock` if stdout is still stuck, queuing nothing; Ratatui
/// redraws a refused frame's changes. At most 1 MiB plus one frame's diff (or write) is held.
#[derive(Debug)]
pub struct SessionBackend {
    id: SessionId,
    buf: Vec<u8>,
    /// Set as its context drops: Ratatui's own `Drop` follows, and must write nothing.
    muted: bool,
}

impl SessionBackend {
    /// Sends the held bytes if `active` is this session; otherwise drops them and fails.
    fn send(&mut self, active: &mut Option<Session>) -> io::Result<()> {
        let Some(session) = active.as_mut().filter(|s| s.id == self.id) else {
            self.buf.clear();
            return Err(io::Error::other("crossterm session is not active"));
        };
        let mut out = stdout().lock();
        // Each accepted prefix is dropped at once, so a retry never sends it again.
        let sent = (|| {
            while !self.buf.is_empty() {
                match out.write(&self.buf) {
                    Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                    Ok(n) => drop(self.buf.drain(..n.min(self.buf.len()))),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => return Err(err),
                }
            }
            out.flush()
        })();
        session.stuck = !self.buf.is_empty();
        sent
    }

    /// The held bytes, to queue more; over the cap, a failed retry refuses before anything queues.
    fn held(&mut self) -> io::Result<&mut Vec<u8>> {
        if self.buf.len() > MAX_HELD {
            Write::flush(self)?;
        }
        Ok(&mut self.buf)
    }

    /// Queues a crossterm command whole (the cap is checked once), then flushes.
    fn command(&mut self, f: impl FnOnce(&mut Queue) -> io::Result<()>) -> io::Result<()> {
        f(&mut CrosstermBackend::new(self.held()?))?;
        Write::flush(self)
    }
}

impl Write for SessionBackend {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.held()?.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.muted {
            self.buf.clear();
            return Ok(());
        }
        self.send(&mut active())
    }
}

impl Backend for SessionBackend {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        CrosstermBackend::new(self.held()?).draw(content)
    }

    fn append_lines(&mut self, n: u16) -> io::Result<()> {
        self.command(|c| c.append_lines(n))
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.command(|c| c.hide_cursor())
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.command(|c| c.show_cursor())
    }

    /// Crossterm queries via stdout: check the session, send what is held, and hold `ACTIVE`.
    fn get_cursor_position(&mut self) -> io::Result<Position> {
        let mut guard = active();
        self.send(&mut guard)?;
        CrosstermBackend::new(io::sink()).get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.command(|c| c.set_cursor_position(position))
    }

    fn clear(&mut self) -> io::Result<()> {
        self.clear_region(ClearType::All)
    }

    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.command(|c| c.clear_region(clear_type))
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

    #[cfg(feature = "scrolling-regions")]
    fn scroll_region_up(&mut self, region: std::ops::Range<u16>, n: u16) -> io::Result<()> {
        self.command(|c| c.scroll_region_up(region, n))
    }

    #[cfg(feature = "scrolling-regions")]
    fn scroll_region_down(&mut self, region: std::ops::Range<u16>, n: u16) -> io::Result<()> {
        self.command(|c| c.scroll_region_down(region, n))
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
/// Once its session has ended, it writes nothing more by any path (see [`SessionBackend`]). One
/// edge remains: an app that holds `stdout().lock()` across a draw while another thread panics can
/// deadlock, as the panic hook takes the session lock, then stdout's, and a flush the other way.
#[derive(Resource, Deref, DerefMut, Debug)]
pub struct CrosstermContext {
    #[deref]
    terminal: Terminal<SessionBackend>,
    id: SessionId,
}

impl CrosstermContext {
    /// Start a terminal session, installing a process-wide panic hook before changing modes.
    pub fn init() -> Result<Self> {
        if std::thread::panicking() {
            return Err("cannot initialize a terminal while panicking".into());
        }
        install_hook();
        if active().is_some() {
            return Err("a crossterm session is already active".into());
        }
        let id = SessionId(NEXT_ID.fetch_add(1, Ordering::Relaxed));
        let terminal = Terminal::new(SessionBackend {
            id,
            buf: Vec::new(),
            muted: false,
        })?;
        let mut guard = active();
        if guard.is_some() {
            return Err("a crossterm session is already active".into());
        }
        let raw = !terminal::is_raw_mode_enabled()?;
        if raw {
            terminal::enable_raw_mode()?;
        }
        if let Err(err) = stdout().execute(EnterAlternateScreen) {
            if raw {
                let _ = terminal::disable_raw_mode();
            }
            return Err(err.into());
        }
        *guard = Some(Session {
            id,
            raw,
            modes: Vec::new(),
            kitty: KittyState::Unprobed,
            reported: default(),
            stuck: false,
        });
        Ok(Self { terminal, id })
    }

    /// This context's session id while it owns the active session; a caught panic can end it early.
    pub(crate) fn active_id(&self) -> Option<SessionId> {
        // The only error is that this session is not active.
        self.session(|_| Ok(self.id)).ok()
    }

    fn session<R>(&self, f: impl FnOnce(&mut Session) -> io::Result<R>) -> io::Result<R> {
        active()
            .as_mut()
            .filter(|s| s.id == self.id)
            .ok_or_else(|| io::Error::other("crossterm session is not active"))
            .and_then(f)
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
                Paste | Mouse | Focus => self.session(|s| s.turn_on(mode)),
            };
            // Kitty is optional: only a failed push, once the probe found it, is reported.
            let report = |s: &mut Session| {
                Ok((mode != Kitty || s.kitty == KittyState::Supported) && s.reported.insert(mode))
            };
            if let Err(error) = result
                && self.session(report).is_ok_and(|r| r)
            {
                failed.push(TerminalModeFailed { mode, error });
            }
        }
        failed
    }

    fn enabled(&self, mode: TerminalMode) -> bool {
        self.session(|s| Ok(s.is_on(mode))).is_ok_and(|on| on)
    }

    /// Enable the Kitty keyboard protocol if supported; returns whether it is enabled. The terminal
    /// is probed once per session: a failed probe, which may have waited for a reply, returns its
    /// error, and later calls return `Ok(false)` without probing again, unless the probe failed
    /// because output would block.
    pub fn enable_kitty_protocol(&self) -> io::Result<bool> {
        if self.session(|s| Ok(s.kitty))? == KittyState::Unprobed {
            // Bytes stuck from an earlier failure fail this first, as for the enables. Probe
            // without holding `ACTIVE` so a blocking terminal query cannot stall a panic hook.
            self.session(|s| s.unstuck())?;
            stdout().flush()?;
            let probe = terminal::supports_keyboard_enhancement();
            if !matches!(&probe, Err(err) if err.kind() == io::ErrorKind::WouldBlock) {
                let probed = match probe {
                    Ok(true) => KittyState::Supported,
                    Ok(false) | Err(_) => KittyState::Unsupported,
                };
                self.session(|s| {
                    if s.kitty == KittyState::Unprobed {
                        s.kitty = probed;
                    }
                    Ok(())
                })?;
            }
            probe?;
        }
        self.session(|s| match s.kitty {
            KittyState::Unprobed | KittyState::Unsupported => Ok(false),
            KittyState::Supported | KittyState::Enabled => s.turn_on(Kitty).map(|()| true),
        })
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
        self.session(|s| s.turn_on(Paste))
    }

    /// Enable focus reporting for this session.
    pub fn enable_focus_reporting(&self) -> io::Result<()> {
        self.session(|s| s.turn_on(Focus))
    }

    /// Whether this session reports focus changes.
    pub fn focus_reporting_enabled(&self) -> bool {
        self.enabled(Focus)
    }

    /// Enable mouse capture for this session.
    pub fn enable_mouse_capture(&self) -> io::Result<()> {
        self.session(|s| s.turn_on(Mouse))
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
