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
pub struct WindowedContext {
    #[deref]
    terminal: Terminal<RatatuiBackend>,
    /// Whether the grid was fitted to the view's camera since this value was created or inserted:
    /// until then the texture holds the 80×24 grid it starts with.
    pub(crate) fitted: bool,
}

/// Names the context without printing the screen it holds.
impl std::fmt::Debug for WindowedContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowedContext").finish_non_exhaustive()
    }
}

impl WindowedContext {
    /// Create a terminal backed by the windowed renderer. The grid starts at 80×24, then
    /// [`WindowedPlugin`](crate::windowed::WindowedPlugin) fits it to the
    /// viewport of the camera showing it.
    pub fn init() -> Result<Self> {
        Ok(Self {
            terminal: Terminal::new(RatatuiBackend::new(80, 24))?,
            fitted: false,
        })
    }
}
