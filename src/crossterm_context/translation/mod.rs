//! Forwards terminal input to Bevy's input types: keys with
//! [`TerminalKeysPlugin`](crate::TerminalKeysPlugin), which is on in
//! [`TerminalPlugins`](crate::TerminalPlugins), and the mouse with the opt-in
//! [`TerminalMousePlugin`](crate::TerminalMousePlugin). Opting out with
//! `TerminalPlugins.build().disable::<TerminalKeysPlugin>()` keeps the raw messages in
//! [`event`](crate::event) and Ctrl+C handling.
//!
//! Physical and logical [`ButtonInput`](bevy::input::ButtonInput) are ready in
//! [`InputSet::Post`](crate::event::InputSet::Post) and `Update` on the frame the terminal reports
//! a press; [`KeyboardInput`](bevy::input::keyboard::KeyboardInput) carries each transition and
//! repeat, so counting its presses counts repeats too. Filtering `!repeat` skips the repeats a
//! terminal reports or this crate recognizes: after a timed release, another plain press is new.
//!
//! A tap received in one poll normally spans two updates, so state-based readers see the key down;
//! focus loss and bursts of more than 32 pending keys skip that deferral. Focus loss releases
//! every key and button this crate holds, and only those: a distinct key another producer pressed
//! stays down, but Bevy tracks no owner, so one this crate also holds is released for both. Both
//! plugins turn on focus reporting for each session, including one the app supplied or resumed, before
//! it is polled, and retry a failed write each update (see
//! [`TerminalModeFailed`](crate::event::TerminalModeFailed)). When the session ends or another
//! replaces it, the key plugin releases every held key and drops staged keys; a suspend never
//! leaves a key pressed. Suspend or resume a context in `Update`, after the frame's input has been
//! forwarded.
//!
//! A hold's release is decided when it is first pressed, from the session alone: if the session
//! reports releases then (the Windows console always does, other terminals when Kitty is on), the
//! hold waits for its release, focus loss or the session's end; otherwise a [`ReleaseKey`] timer
//! releases it. No report changes this, so a repeat or release never makes later holds wait.
//! Terminals without key releases report a held key only as repeated presses: under the default
//! [`ReleaseKey::Immediate`] it turns off and on at each gap between repeats.
//!
//! A report Bevy can represent neither physically nor logically (`F(0)`, `F(36)` and up, `Null`,
//! `IsoLevel5Shift` or media `Reverse`) is not forwarded and changes no key: read it as a
//! [`KeyMessage`](crate::event::KeyMessage). Crossterm carries no scan codes or key identity, so
//! physical positions are inferred from a US layout, shifted symbols on other layouts may map to
//! the wrong [`KeyCode`], and a release pairs with its press by that position (or case-folded
//! character) until crossterm reports the key's identity (issue #125).
//!
//! Terminal input names no window: its `window` is [`Entity::PLACEHOLDER`].
//!
//! # Mouse
//!
//! Each press, release and wheel step is written once, in report order, as
//! [`MouseButtonInput`](bevy::input::mouse::MouseButtonInput) and
//! [`MouseWheel`](bevy::input::mouse::MouseWheel), and [`MouseCell`] follows the reported cell. A
//! terminal wheel step is one `MouseScrollUnit::Line` of ±1 with winit's signs, while a window
//! forwards winit's own `Line` or `Pixel` deltas.
//!
//! Like a key tap, a click or drag read in one poll spans two updates: the press update has the
//! button `pressed` and [`MouseCell`] on the press's cell, and the release, motion and later reports
//! come in the next. Focus loss and bursts of more than 32 reports forward everything at once, but
//! [`MouseCell`] still shows the cell of the update's last `Down` press, and the final cell (`None`
//! after focus loss) one update later: under a burst the cell lags an update. When the session ends
//! or another replaces it, held buttons are released, staged reports dropped and [`MouseCell`] set
//! to `None`.
//!
//! Where the terminal leaves the button unknown, recovery is best effort: a drag of a button not
//! held presses it, a press of a held button (its release was missed) releases it first so
//! `MouseButtonInput` stays paired, and plain motion releases every button. A release naming a
//! button that is not held releases the one held button, and none when several are held. This
//! covers a legacy X10/RXVT release, which names no button and parses as `Up(Left)`. On Windows, a
//! console event that changes two buttons at once reports only one, so chords there are best
//! effort.
//!
//! [`MouseCell`]: crate::MouseCell
//!
//! # Plugin order
//!
//! In [`Plugin::finish`], both plugins add `InputPlugin` and the key plugin adds `TimePlugin`, if
//! absent, so plugin order does not matter, but their resources do not exist while plugins build: a
//! plugin that needs them in its own `build` must have the app add them first. An app that calls
//! [`App::update`] itself must call [`App::finish`] first, as `App::run` does.

pub(crate) mod keyboard_translation;
mod mapping;
pub(crate) mod mouse_translation;

use super::{context::SessionId, want};
use crate::{CrosstermContext, TerminalMode, event::FocusMessage};
use bevy::{ecs::system::SystemParam, input::InputPlugin, prelude::*};
use std::time::Duration;

// Beyond this many queued events, publish the whole burst in wire order. This
// bounds latency and storage at the cost of per-tap visibility for large pastes.
const MAX_PENDING: usize = 32;

/// The window terminal input names: there is none.
const WINDOW: Entity = Entity::PLACEHOLDER;

/// What both plugins need, with the session `modes` each wants; adding it twice is harmless.
fn build_shared(app: &mut App, modes: &[TerminalMode]) {
    want(app, modes);
    app.add_message::<FocusMessage>();
}

/// Adds `InputPlugin` in `finish` rather than in `build`, so the app may add it afterwards.
fn finish_shared(app: &mut App) {
    if !app.is_plugin_added::<InputPlugin>() {
        app.add_plugins(InputPlugin);
    }
}

/// A forwarder's session: the one its input comes from, and input staged for the next update.
struct Staged<T> {
    session: Option<SessionId>,
    pending: Vec<T>,
}

impl<T> Default for Staged<T> {
    fn default() -> Self {
        Self {
            session: None,
            pending: Vec::new(),
        }
    }
}

/// What both forwarders read: the session, its input and focus changes.
#[derive(SystemParam)]
struct TerminalInput<'w, 's, M: Message> {
    context: Option<Res<'w, CrosstermContext>>,
    input: MessageReader<'w, 's, M>,
    focus: MessageReader<'w, 's, FocusMessage>,
}

/// The start of a forwarder's update: the context, whether the session changed (dropping staged
/// input), focus was lost (a live terminal sends at most one focus change per poll; see
/// [`TerminalInput::begin`] for several), and to forward
/// every event at once, on focus loss or for a burst of more than [`MAX_PENDING`]; and the staged
/// input, then this update's, in wire order.
struct Begin<'a, T> {
    context: Option<&'a CrosstermContext>,
    changed: bool,
    lost: bool,
    flush: bool,
    events: std::vec::IntoIter<T>,
}

impl<'w, 's, M: Message + std::ops::Deref<Target = T>, T: Copy> TerminalInput<'w, 's, M> {
    /// Follows the active session (an inactive context, ended by a caught panic, has none), and
    /// takes the input. With no session, input already read is dropped: a suspended app is not
    /// polled, so only input it writes itself arrives. Of several focus changes, `any_lost` counts
    /// any loss, else only the last. Only input `admit` accepts counts toward a burst.
    fn begin(
        &mut self,
        staged: &mut Staged<T>,
        any_lost: bool,
        admit: impl Fn(&T) -> bool,
    ) -> Begin<'_, T> {
        let focus = self.focus.read().map(|f| *f == FocusMessage::Lost);
        // Read every message either way, so none is left for the next update.
        let lost = if any_lost {
            focus.fold(false, |any, lost| any | lost)
        } else {
            focus.last() == Some(true)
        };
        let context = self.context.as_deref();
        let session = context.and_then(CrosstermContext::active_id);
        let changed = session != staged.session;
        if changed {
            staged.session = session;
            staged.pending.clear();
            if session.is_none() {
                self.input.clear();
            }
        }
        let mut events = std::mem::take(&mut staged.pending);
        events.extend(self.input.read().map(|m| **m));
        let flush = lost || events.iter().filter(|e| admit(e)).count() > MAX_PENDING;
        Begin {
            context,
            changed,
            lost,
            flush,
            events: events.into_iter(),
        }
    }
}

/// When to release a key born while the session does not report releases (no Kitty protocol, for
/// example xterm), which then reports a held key only as repeated presses. A different key press
/// supersedes the previous timer-managed non-modifier key.
///
/// Under the default, [`Immediate`](Self::Immediate), a held key turns off and on at each gap
/// between repeats. For steady holds (movement, say), use a [`Duration`](Self::Duration) longer
/// than the terminal's repeat delay, or a terminal with the Kitty protocol.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReleaseKey {
    /// Release after this much real time since the last press or repeat.
    Duration(Duration),
    /// Release after this many frames, with a minimum of one.
    FrameCount(u32),
    /// Release on the next frame unless refreshed by another press or repeat.
    #[default]
    Immediate,
    /// Hold until the next key press or focus loss.
    OnNextKey,
}
