use std::time::Duration;

use bevy::input::keyboard::KeyboardFocusLost;
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    },
    prelude::*,
    time::TimePlugin,
};
use ratatui::crossterm::event::{KeyCode as TermKey, KeyEvent, KeyEventKind, KeyModifiers as Mods};

use super::{Detected, ReleaseKey, Staged, TerminalInput, build_shared, finish_shared, mapping};
use crate::{
    CrosstermContext,
    crossterm_context::context::Mode,
    event::{InputSet, KeyMessage},
};

/// Terminal keys as Bevy keyboard input, forwarded in `PreUpdate` as the
/// [`translation`](crate::translation) docs describe; on in
/// [`TerminalPlugins`](crate::TerminalPlugins).
///
/// On terminals without key releases (no Kitty protocol, for example xterm), a held key turns off
/// and on at each repeat gap under the default [`ReleaseKey::Immediate`]. For steady holds, insert
/// a [`ReleaseKey::Duration`] longer than the repeat delay, or use the Kitty protocol.
pub struct TerminalKeysPlugin;

impl Plugin for TerminalKeysPlugin {
    fn build(&self, app: &mut App) {
        build_shared(app, &[Mode::Focus]);
        app.add_message::<KeyMessage>()
            .init_resource::<ReleaseKey>()
            .init_resource::<Detected>()
            .add_systems(PreUpdate, forward_keys.in_set(InputSet::EmitBevy));
    }

    fn finish(&self, app: &mut App) {
        finish_shared(app);
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
    }
}

/// An update: its count and real time.
#[derive(Clone, Copy)]
struct Stamp(u64, Duration);

impl Stamp {
    fn down(self, code: TermKey, press: KeyboardInput, role: Role) -> Down {
        Down {
            code,
            press,
            role,
            since: self.0,
            seen: self,
        }
    }
}

#[derive(Clone, Copy)]
enum Release {
    Terminal,
    Timer,
}

#[derive(Clone, Copy)]
enum Role {
    Key(Mods, Release),
    Native(Mods, Release),
    Synthetic(Mods),
}

impl Role {
    fn modifier_bit(self) -> Mods {
        match self {
            Self::Native(bit, _) | Self::Synthetic(bit) => bit,
            Self::Key(..) => Mods::empty(),
        }
    }
}

#[derive(Clone)]
struct Down {
    /// The terminal key, so distinct keys that map to one Bevy key keep separate holds.
    code: TermKey,
    press: KeyboardInput,
    role: Role,
    since: u64,
    seen: Stamp,
}

impl ReleaseKey {
    fn expired(self, seen: Stamp, now: Stamp) -> bool {
        match self {
            Self::Immediate => true,
            Self::FrameCount(n) => now.0.wrapping_sub(seen.0) >= u64::from(n),
            Self::Duration(delay) => now.1.saturating_sub(seen.1) >= delay,
            Self::OnNextKey => false,
        }
    }
}

fn same_key(a: &KeyboardInput, b: &KeyboardInput) -> bool {
    if a.key_code != b.key_code {
        return false;
    }
    match a.key_code {
        KeyCode::MediaPlayPause => a.logical_key == b.logical_key,
        KeyCode::Unidentified(_) => match (&a.logical_key, &b.logical_key) {
            (Key::Character(a), Key::Character(b)) => {
                // Lower then upper also unifies final sigma and sharp S.
                fn folded(s: &str) -> impl Iterator<Item = char> {
                    s.chars()
                        .flat_map(char::to_lowercase)
                        .flat_map(char::to_uppercase)
                }
                a == b || folded(a).eq(folded(b))
            }
            (a, b) => a == b,
        },
        _ => true,
    }
}

fn same_hold(d: &Down, code: TermKey, press: &KeyboardInput) -> bool {
    match (d.code, code) {
        (TermKey::Modifier(a), TermKey::Modifier(b)) => a == b,
        _ => same_key(&d.press, press),
    }
}

#[derive(Default)]
struct Held(Vec<Down>);

impl Held {
    /// Releases the selected holds and strips the flags of released native modifiers.
    fn release(&mut self, select: impl Fn(&mut Down) -> bool, out: &mut Vec<KeyboardInput>) {
        let mut stripped = Mods::empty();
        let (start, mut synthetic) = (out.len(), false);
        for d in self.0.extract_if(.., select) {
            match d.role {
                Role::Native(bit, _) => stripped |= bit,
                Role::Synthetic(_) => synthetic = true,
                Role::Key(..) => {}
            }
            out.push(KeyboardInput {
                state: ButtonState::Released,
                text: None,
                repeat: false,
                ..d.press
            });
        }
        // Bevy releases the key code and logical key outright, so re-press any hold sharing one
        // with a real release. A synthetic modifier is only dropped while the real one owning its
        // key is pressed, so it re-presses nothing: a call that releases one releases only those
        // (`sync_modifiers`) or every hold (`release_all`).
        let end = if synthetic { start } else { out.len() };
        for d in &self.0 {
            let shared = |up: &KeyboardInput| {
                up.key_code == d.press.key_code || up.logical_key == d.press.logical_key
            };
            if out
                .get(start..end)
                .is_some_and(|ups| ups.iter().any(shared))
            {
                out.push(KeyboardInput {
                    text: None,
                    repeat: true,
                    ..d.press.clone()
                });
            }
        }
        self.strip_modifiers(stripped);
    }

    /// Releases every hold, keys before modifiers.
    fn release_all(&mut self, out: &mut Vec<KeyboardInput>) {
        self.release(|d| matches!(d.role, Role::Key(..)), out);
        self.release(|_| true, out);
    }

    fn strip_modifiers(&mut self, stripped: Mods) {
        for d in &mut self.0 {
            if let Role::Key(flags, _) = &mut d.role {
                flags.remove(stripped);
            }
        }
    }

    /// Whether `edge` would hide a press that this frame has published in `out`.
    fn hides(&self, edge: &KeyboardInput, out: &[KeyboardInput], frame: u64) -> bool {
        let new_chord_uses = |bit: Mods| {
            self.0.iter().any(|d| {
                d.since == frame && matches!(d.role, Role::Key(flags, _) if flags.intersects(bit))
            })
        };
        match edge.state {
            ButtonState::Released => self.0.iter().any(|d| {
                same_key(&d.press, edge)
                    && (d.since == frame || new_chord_uses(d.role.modifier_bit()))
            }),
            ButtonState::Pressed => {
                !edge.repeat
                    && out
                        .iter()
                        .any(|up| up.state == ButtonState::Released && same_key(up, edge))
            }
        }
    }

    fn sync_modifiers(&mut self, frame: Stamp, preserve_new: bool, out: &mut Vec<KeyboardInput>) {
        let (mut flags, mut native, mut synthetic) = (Mods::empty(), Mods::empty(), Mods::empty());
        for d in &self.0 {
            match d.role {
                Role::Key(bits, _) => flags |= bits,
                Role::Native(bit, _) => native |= bit,
                Role::Synthetic(bit) => synthetic |= bit,
            }
        }
        let wanted = flags - native;
        self.release(
            |d| {
                matches!(d.role, Role::Synthetic(bit) if !wanted.contains(bit))
                    && !(preserve_new && d.since == frame.0)
            },
            out,
        );
        let missing = wanted - synthetic;
        for m in mapping::LEFT_MODIFIERS {
            let bit = mapping::modifier(m).2;
            if missing.contains(bit) {
                let (press, _) = mapping::map(KeyEvent::new(TermKey::Modifier(m), bit));
                let synthetic =
                    frame.down(TermKey::Modifier(m), press.clone(), Role::Synthetic(bit));
                self.0.push(synthetic);
                out.push(press);
            }
        }
    }

    fn apply(
        &mut self,
        event: KeyEvent,
        emulate_release: bool,
        frame: Stamp,
        out: &mut Vec<KeyboardInput>,
    ) {
        let (mut press, flags) = mapping::map(event);
        if event.kind == KeyEventKind::Release {
            self.release(
                |d| !matches!(d.role, Role::Synthetic(_)) && same_hold(d, event.code, &press),
                out,
            );
            if let TermKey::Modifier(m) = event.code {
                self.strip_modifiers(mapping::modifier(m).2);
            }
            self.sync_modifiers(frame, false, out);
            return;
        }
        let release = if emulate_release {
            Release::Timer
        } else {
            Release::Terminal
        };
        let role = match event.code {
            TermKey::Modifier(m) => Role::Native(mapping::modifier(m).2, release),
            _ => Role::Key(flags, release),
        };
        // Any key carrying modifier flags keeps the real modifiers it uses alive.
        for d in &mut self.0 {
            if matches!(d.role, Role::Native(bit, _) if flags.intersects(bit)) {
                d.seen = frame;
            }
        }
        if let Some(d) = self.0.iter_mut().find(|d| same_hold(d, event.code, &press)) {
            // A real left modifier can take ownership of its synthetic press.
            let promoted = matches!(d.role, Role::Synthetic(_));
            d.role = role;
            d.seen = frame;
            if promoted {
                return;
            }
            press.repeat = true;
            press.logical_key = d.press.logical_key.clone();
        } else {
            // Older timed holds may never get a release report, whatever this hold gets.
            if event.kind == KeyEventKind::Press && matches!(role, Role::Key(..)) {
                self.release(
                    |d| match d.role {
                        Role::Key(_, Release::Timer) => true,
                        Role::Native(bit, Release::Timer) => !flags.intersects(bit),
                        _ => false,
                    },
                    out,
                );
            }
            self.0.push(frame.down(event.code, press.clone(), role));
        }
        self.sync_modifiers(frame, false, out);
        out.push(press);
    }
}

#[derive(Default)]
struct Keyboard {
    held: Held,
    frame: u64,
    /// The session, and keys staged for the next update.
    staged: Staged<KeyEvent>,
}

fn forward_keys(
    mut keyboard: Local<Keyboard>,
    mut input: TerminalInput<KeyMessage>,
    mut output: MessageWriter<KeyboardInput>,
    mut focus_lost_out: MessageWriter<KeyboardFocusLost>,
    time: Res<Time<Real>>,
    timer: Res<ReleaseKey>,
    mut detected: ResMut<Detected>,
) {
    let keyboard = &mut *keyboard;
    keyboard.frame = keyboard.frame.wrapping_add(1);
    let frame = Stamp(keyboard.frame, time.elapsed());
    let held = &mut keyboard.held;
    let mut edges = Vec::new();
    let begin = input.begin(&mut keyboard.staged);
    // The Windows console reports releases without Kitty; no session reports none.
    let kitty = || {
        input
            .context
            .as_deref()
            .is_some_and(CrosstermContext::kitty_enabled)
    };
    let releases = || keyboard.staged.session.is_some() && (cfg!(windows) || kitty());

    // A new session, or none, releases every hold.
    if begin.changed {
        held.release_all(&mut edges);
        output.write_batch(edges.drain(..));
        detected.set_if_neq(Detected {
            key_release: releases(),
        });
    } else if !detected.key_release && releases() {
        // Kitty turned on later in the same session, by a retried enable.
        detected.key_release = true;
    }

    let mut events = begin.events.into_iter();
    // Stays empty while flushing, so nothing is staged or deferred then.
    let mut out: Vec<KeyboardInput> = Vec::new();
    let mut staged = Held::default();
    while let Some(event) = events.next() {
        let observed = Detected {
            key_release: detected.key_release || event.kind != KeyEventKind::Press,
        };
        // Stage the entire event, including implicit modifier and supersession
        // edges. Deferring only its final release would split a chord in half.
        let stage = !out.is_empty();
        if stage {
            staged.0.clone_from(&held.0);
        }
        held.apply(event, !observed.key_release, frame, &mut edges);
        if stage && edges.iter().any(|edge| staged.hides(edge, &out, frame.0)) {
            std::mem::swap(&mut staged, held);
            keyboard.staged.pending.push(event);
            keyboard.staged.pending.extend(events);
            break;
        }
        detected.set_if_neq(observed);
        if begin.flush {
            output.write_batch(edges.drain(..));
        } else {
            out.append(&mut edges);
        }
    }

    let queued = |d: &Down| {
        keyboard.staged.pending.iter().any(|&e| {
            if e.kind == KeyEventKind::Release {
                return false;
            }
            let (mapped, flags) = mapping::map(e);
            same_hold(d, e.code, &mapped)
                || matches!(d.role, Role::Native(bit, _) if flags.intersects(bit))
        })
    };
    held.release(
        |d| {
            matches!(
                d.role,
                Role::Key(_, Release::Timer) | Role::Native(_, Release::Timer)
            ) && d.seen.0 != frame.0
                && timer.expired(d.seen, frame)
                && !queued(d)
        },
        &mut out,
    );
    held.sync_modifiers(frame, true, &mut out);
    if begin.lost {
        held.release_all(&mut out);
    }
    output.write_batch(out);
    if begin.lost {
        focus_lost_out.write(KeyboardFocusLost);
    }
}
