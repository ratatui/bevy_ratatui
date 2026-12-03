use std::{
    io::{self, Stdout, Write, stderr, stdout},
    mem, panic,
    sync::{
        Mutex, MutexGuard, Once,
        atomic::{AtomicU64, Ordering},
    },
};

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

struct Session {
    id: u64,
    raw: bool,
    focus: bool,
    kitty: bool,
    /// Whether the terminal supports Kitty, once probed.
    kitty_supported: Option<bool>,
    mouse: bool,
    paste: bool,
}

impl Session {
    /// End the active session with this `id`, or for the panic hook (`None`) any. Holds `ACTIVE`
    /// throughout so a racing hook, `Drop`, or `init` cannot overtake it; returns the first error.
    fn end(
        id: Option<u64>,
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

        if session.paste {
            record(out.execute(DisableBracketedPaste).map(drop));
        }
        if session.focus {
            record(out.execute(DisableFocusChange).map(drop));
        }
        if session.kitty {
            record(out.execute(PopKeyboardEnhancementFlags).map(drop));
        }
        if session.mouse {
            record(out.execute(DisableMouseCapture).map(drop));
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
    id: u64,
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
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        *guard = Some(Session {
            id,
            raw,
            kitty: false,
            kitty_supported: None,
            focus: false,
            mouse: false,
            paste: false,
        });
        Ok(Self { terminal, id })
    }

    /// Whether this context still owns the active session; a caught panic can end it early.
    pub(crate) fn is_active(&self) -> bool {
        self.session(|_| Ok(())).is_ok()
    }

    /// This context's session id while it is active, unique to each [`init`](Self::init).
    pub(crate) fn active_id(&self) -> Option<u64> {
        self.is_active().then_some(self.id)
    }

    fn session<R>(&self, f: impl FnOnce(&mut Session) -> io::Result<R>) -> io::Result<R> {
        active()
            .as_mut()
            .filter(|s| s.id == self.id)
            .ok_or_else(|| io::Error::other("crossterm session is not active"))
            .and_then(f)
    }

    /// Enable the Kitty keyboard protocol if supported; returns whether it is enabled. The terminal
    /// is probed once per session: a failed probe, which may have waited for a reply, returns its
    /// error, and later calls return `Ok(false)` without probing again, unless the probe failed
    /// because output would block.
    pub fn enable_kitty_protocol(&self) -> io::Result<bool> {
        let (enabled, supported) = self.session(|s| Ok((s.kitty, s.kitty_supported)))?;
        if enabled {
            return Ok(true);
        }
        let supported = match supported {
            Some(supported) => supported,
            None => {
                // Bytes stuck from an earlier failure fail this first, as for the enables. Probe
                // without holding `ACTIVE` so a blocking terminal query cannot stall a panic hook.
                stdout().flush()?;
                let probe = terminal::supports_keyboard_enhancement();
                if !matches!(&probe, Err(err) if err.kind() == io::ErrorKind::WouldBlock) {
                    let supported = probe.as_ref().is_ok_and(|&supported| supported);
                    self.session(|s| {
                        s.kitty_supported = Some(supported);
                        Ok(())
                    })?;
                }
                probe?
            }
        };
        if !supported {
            return Ok(false);
        }
        self.session(|session| {
            if !session.kitty {
                let mut out = stdout();
                // Bytes stuck from an earlier failure fail this first, so nothing more queues.
                out.flush()?;
                if let Err(err) =
                    out.execute(PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::all()))
                {
                    // A failed flush may still send the escape; the rollback is best effort.
                    let _ = out.execute(PopKeyboardEnhancementFlags);
                    return Err(err);
                }
                session.kitty = true;
            }
            Ok(true)
        })
    }

    /// Whether this session has the Kitty keyboard protocol enabled.
    pub fn kitty_enabled(&self) -> bool {
        self.session(|s| Ok(s.kitty)).unwrap_or(false)
    }

    /// Enable bracketed paste for this session, so a paste arrives as one
    /// [`PasteMessage`](crate::event::PasteMessage). On Windows, crossterm cannot read pastes: this
    /// returns [`io::ErrorKind::Unsupported`] without writing anything.
    pub fn enable_bracketed_paste(&self) -> io::Result<()> {
        if cfg!(windows) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        self.session(|session| {
            if !session.paste {
                let mut out = stdout();
                // Bytes stuck from an earlier failure fail this first, so nothing more queues.
                out.flush()?;
                if let Err(err) = out.execute(EnableBracketedPaste) {
                    // A failed flush may still send the escape; the rollback is best effort.
                    let _ = out.execute(DisableBracketedPaste);
                    return Err(err);
                }
                session.paste = true;
            }
            Ok(())
        })
    }

    /// Enable focus reporting for this session.
    pub fn enable_focus_reporting(&self) -> io::Result<()> {
        self.session(|session| {
            if !session.focus {
                let mut out = stdout();
                // Bytes stuck from an earlier failure fail this first, so nothing more queues.
                out.flush()?;
                if let Err(err) = out.execute(EnableFocusChange) {
                    // A failed flush may still send the escape; the rollback is best effort.
                    let _ = out.execute(DisableFocusChange);
                    return Err(err);
                }
                session.focus = true;
            }
            Ok(())
        })
    }

    /// Whether this session reports focus changes.
    pub fn focus_reporting_enabled(&self) -> bool {
        self.session(|s| Ok(s.focus)).unwrap_or(false)
    }

    /// Enable mouse capture for this session.
    pub fn enable_mouse_capture(&self) -> io::Result<()> {
        self.session(|session| {
            if !session.mouse {
                let mut out = stdout();
                // Bytes stuck from an earlier failure fail this first, so nothing more queues.
                out.flush()?;
                if let Err(err) = out.execute(EnableMouseCapture) {
                    // A failed flush may still send the escape; the rollback is best effort.
                    let _ = out.execute(DisableMouseCapture);
                    return Err(err);
                }
                session.mouse = true;
            }
            Ok(())
        })
    }

    /// Whether this session captures mouse input.
    pub fn mouse_enabled(&self) -> bool {
        self.session(|s| Ok(s.mouse)).unwrap_or(false)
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
