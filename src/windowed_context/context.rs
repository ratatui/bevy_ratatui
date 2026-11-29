use std::io;

use bevy::prelude::*;
use bevy_terminal_ratatui::RatatuiBackend;
use ratatui::Terminal;

/// The context of the windowed backend: a Ratatui [`Terminal`] whose grid
/// [`WindowedPlugin`](crate::windowed::WindowedPlugin) shows in a window. See
/// [Drawing a frame](crate#drawing-a-frame) for the one-`draw`-per-frame rule.
///
/// The grid keeps showing the last frame until the next draw. [`autoresize`](Terminal::autoresize),
/// which `draw` calls, clears it, so call it only on a frame that goes on to draw.
#[derive(Resource, Deref, DerefMut)]
pub struct WindowedContext(Terminal<RatatuiBackend>);

/// Names the context without printing the screen it holds.
impl std::fmt::Debug for WindowedContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowedContext").finish_non_exhaustive()
    }
}

impl WindowedContext {
    /// Create a terminal backed by the windowed renderer. The grid starts at 80×24, then
    /// [`WindowedPlugin`](crate::windowed::WindowedPlugin) fits it to the primary window.
    pub fn init() -> Result<Self> {
        Ok(Self(Terminal::new(RatatuiBackend::new(80, 24))?))
    }

    /// No-op: the windowed renderer acquires no terminal modes.
    pub fn restore() -> Result {
        Ok(())
    }

    /// Always `Ok(false)`: the windowed renderer uses Bevy keyboard input.
    pub fn enable_kitty_protocol(&self) -> io::Result<bool> {
        Ok(false)
    }

    /// Always `false`: the windowed renderer uses Bevy keyboard input.
    pub fn kitty_enabled(&self) -> bool {
        false
    }

    /// No-op: the windowed renderer uses Bevy mouse input.
    #[cfg(feature = "mouse")]
    pub fn enable_mouse_capture(&self) -> io::Result<()> {
        Ok(())
    }

    /// Always `false`: the windowed renderer uses Bevy mouse input.
    #[cfg(feature = "mouse")]
    pub fn mouse_enabled(&self) -> bool {
        false
    }
}
