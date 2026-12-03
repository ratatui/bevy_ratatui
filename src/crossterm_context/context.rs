use std::{
    io::{self, Stdout, Write, stderr, stdout},
    mem, panic,
    sync::{
        Mutex, MutexGuard, Once,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::event::TerminalModeFailed;
use TerminalMode::{Focus, Kitty, Mouse, Paste};
use bevy::prelude::*;
use ratatui::{
    Terminal, TerminalOptions, Viewport,
    backend::CrosstermBackend,
    buffer::Buffer,
    crossterm::{
        ExecutableCommand, cursor,
        event::{
            DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
            EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags,
            PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
        },
        terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
    },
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

    fn write(self, out: &mut Stdout, on: bool) -> io::Result<()> {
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

    /// End the active session with this `id`, or for the panic hook (`None`) any. Holds `ACTIVE`
    /// throughout so a racing hook, `Drop`, or `init` cannot overtake it; returns the first error.
    fn end(
        id: Option<SessionId>,
        terminal: Option<&mut Terminal<CrosstermBackend<Stdout>>>,
    ) -> io::Result<()> {
        let mut guard = active();
        let Some(session) = guard.take_if(|s| id.is_none_or(|id| id == s.id)) else {
            // A panic hook ended this session, so Ratatui's `Drop` would write `Show` into whichever
            // session is live now. Only a `Show` clears that flag: leak the terminal, less its cells.
            let options = TerminalOptions {
                viewport: Viewport::Fixed(default()),
            };
            if let Some(terminal) = terminal
                && let Ok(blank) = Terminal::with_options(CrosstermBackend::new(stdout()), options)
            {
                let mut stale = mem::replace(terminal, blank);
                for _ in 0..2 {
                    *stale.current_buffer_mut() = Buffer::default();
                    stale.swap_buffers();
                }
                mem::forget(stale);
            }
            return Ok(());
        };
        let mut out = stdout();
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
        // Clearing Ratatui's `hidden_cursor` here avoids a duplicate `Show` on normal drop.
        record(match terminal {
            Some(terminal) => terminal.show_cursor(),
            None => out.execute(cursor::Show).map(drop),
        });
        if session.raw {
            record(terminal::disable_raw_mode());
        }
        first_err.map_or(Ok(()), Err)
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
#[derive(Resource, Deref, DerefMut, Debug)]
pub struct CrosstermContext {
    #[deref]
    terminal: Terminal<CrosstermBackend<Stdout>>,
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
        let terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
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
        let id = SessionId(NEXT_ID.fetch_add(1, Ordering::Relaxed));
        *guard = Some(Session {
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
        if let Err(err) = Session::end(Some(self.id), Some(&mut self.terminal)) {
            let _ = writeln!(stderr(), "Failed to restore terminal: {err}");
        }
    }
}

fn install_hook() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let _ = Session::end(None, None);
            previous(info);
        }));
    });
}
