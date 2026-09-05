//! The virtual instrument's keyboard: two octaves a hand can play, by mouse,
//! by touch, and by the computer keyboard.
//!
//! **It sends, it does not edit.** A press is one `VirtualNote` at the chosen
//! velocity and the release of it is the same request at velocity zero, which
//! is what the server reads as a note off. Nothing here writes to a take: what
//! is played reaches a lane by being recorded, the same way a device's playing
//! does.
//!
//! **Everything held is held here**, in one set, because a note can be taken
//! down by one hand and up by another - struck with the mouse and released by
//! the pointer leaving the key, or struck by a letter and released when the
//! window loses the keyboard. The set is what makes a release exactly once,
//! and it is what lets the window let go of everything when it goes away.

use std::collections::BTreeSet;

use web_sys::{KeyboardEvent, PointerEvent};
use yew::prelude::*;

use crate::Global;
use crate::components::{Note, NumberSelect, Toggle, pitch_name};
use crate::ctx::link_ctx;
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};

/// How many octaves are drawn. Two is what the item asked for and what a hand
/// reaches: wider keys matter more here than more of them.
const OCTAVES: u8 = 2;

/// The pitches in one octave, which is what a key is measured in.
const SEMITONES: u8 = 12;

/// How many white keys are drawn, and so how wide one of them is.
const WHITES: u8 = 7 * OCTAVES;

/// The octave the keyboard opens on. C4 is middle C.
const OPENS_ON: i32 = 3;

/// The octaves the bottom of the keyboard may sit in. The top is two octaves
/// above it, so the highest here still draws every one of its keys under 128.
const LOWEST: i32 = -1;
const HIGHEST: i32 = 7;

/// How hard a key is struck when nothing has said otherwise.
const VELOCITY: usize = 100;

/// The velocities offered without typing one: as quiet as the desk will hear,
/// through the one a hand lands with, to as hard as MIDI goes.
const VELOCITIES: [usize; 5] = [1, 32, 64, 100, 127];

/// The letters that play, in the order the keys under them run. The home row
/// carries the white keys and the row above it the black ones, which is the
/// layout a hand already knows from every other keyboard on a screen. `Z` and
/// `X` move the octave, so they are not among them.
const PLAYED: [(&str, u8); 17] = [
    ("a", 0),
    ("w", 1),
    ("s", 2),
    ("e", 3),
    ("d", 4),
    ("f", 5),
    ("t", 6),
    ("g", 7),
    ("y", 8),
    ("h", 9),
    ("u", 10),
    ("j", 11),
    ("k", 12),
    ("o", 13),
    ("l", 14),
    ("p", 15),
    (";", 16),
];

/// The white pitches of an octave, in order, and how many white keys stand
/// below each black one - which is where a black key is drawn.
const WHITE: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
const BLACK_AT: [(u8, f64); 5] = [(1, 1.0), (3, 2.0), (6, 4.0), (8, 5.0), (10, 6.0)];

pub(crate) enum Msg {
    SetL10n(L10n),
    Strike(u8),
    Release(u8),
    Key(String, bool),
    Silence,
    Octave(i32),
    Velocity(usize),
    PortsChanged,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {}

pub(crate) struct Keyboard {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
    _ports: Listener<Change<api::PortId>>,
    octave: i32,
    velocity: usize,
    held: BTreeSet<u8>,
    keys: NodeRef,
}

impl Keyboard {
    /// The pitch a letter plays, at the octave the keyboard is showing. A
    /// letter reaching past 127 plays nothing rather than wrapping.
    fn played(&self, key: &str) -> Option<u8> {
        let offset = PLAYED
            .iter()
            .find(|(letter, _)| *letter == key)
            .map(|&(_, offset)| offset)?;

        self.pitch(offset)
    }

    /// The pitch `offset` semitones above the bottom of the keyboard.
    fn pitch(&self, offset: u8) -> Option<u8> {
        let bottom = (self.octave + 1) * i32::from(SEMITONES);
        u8::try_from(bottom + i32::from(offset))
            .ok()
            .filter(|&pitch| pitch <= 127)
    }

    /// Take a note down, and say so, unless this hand already has it.
    fn strike(&mut self, pitch: u8) -> bool {
        if !self.held.insert(pitch) {
            return false;
        }

        let velocity = u8::try_from(self.velocity).unwrap_or(127);
        self.global.virtual_note(pitch, velocity);
        true
    }

    /// Let a note up, and say so, unless it was never down.
    fn release(&mut self, pitch: u8) -> bool {
        if !self.held.remove(&pitch) {
            return false;
        }

        self.global.virtual_note(pitch, 0);
        true
    }

    /// **Let go of everything.** What the window does when it goes away, when
    /// the instrument is turned off under it, and when the octave moves - a
    /// note struck on one octave has no key to be released on the next.
    fn silence(&mut self) -> bool {
        if self.held.is_empty() {
            return false;
        }

        for pitch in std::mem::take(&mut self.held) {
            self.global.virtual_note(pitch, 0);
        }

        true
    }

    /// One key, white or black. A black one is placed over the seam between
    /// two white ones and takes its width from the same count, so the drawing
    /// stays right at any size.
    fn key(&self, ctx: &Context<Self>, pitch: u8, offset: f64, black: bool) -> Html {
        let link = ctx.link();
        let held = self.held.contains(&pitch);
        let name = pitch_name(pitch);

        let style = black.then(|| {
            let width = 62.0 / f64::from(WHITES);
            let left = offset * 100.0 / f64::from(WHITES);
            format!("left:{left:.4}%;width:{width:.4}%")
        });

        html! {
            <span
                key={pitch}
                class={classes!(
                    "keyboard-key",
                    if black { "keyboard-black" } else { "keyboard-white" },
                    held.then_some("held"),
                )}
                {style}
                role="button"
                aria-pressed={held.to_string()}
                aria-label={name.clone()}
                title={name}
                data-test={format!("keyboard-key-{pitch}")}
                onpointerdown={link.callback(move |e: PointerEvent| {
                    e.prevent_default();
                    Msg::Strike(pitch)
                })}
                onpointerup={link.callback(move |_: PointerEvent| Msg::Release(pitch))}
                onpointerleave={link.callback(move |_: PointerEvent| Msg::Release(pitch))}
                onpointercancel={link.callback(move |_: PointerEvent| Msg::Release(pitch))}
            />
        }
    }

    /// The bar over the keys: which octave they are, and how hard they strike.
    fn bar(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let octave = self.octave;

        let step = |to: i32, icon: &'static str, hint: &'static str, test: &'static str| {
            let reachable = (LOWEST..=HIGHEST).contains(&to);

            html! {
                <Toggle
                    class="toggle-bar"
                    disabled={!reachable}
                    test={test}
                    title={self.l10n.text(hint)}
                    onclick={link.callback(move |_: MouseEvent| Msg::Octave(to))}
                >
                    <icon name={icon} class="toggle-glyph" aria-hidden="true" />
                </Toggle>
            }
        };

        let bottom = ((octave + 1) * i32::from(SEMITONES)).clamp(0, 127);
        let named = u8::try_from(bottom).map(pitch_name).unwrap_or_default();

        html! {
            <div class="keyboard-bar">
                {step(octave - 1, "chevron-left", "keyboard-lower", "keyboard-lower")}
                <span class="keyboard-octave" data-test="keyboard-octave">{named}</span>
                {step(octave + 1, "chevron-right", "keyboard-raise", "keyboard-raise")}

                <span class="keyboard-spacer" />

                <NumberSelect
                    current={self.velocity}
                    options={VELOCITIES.to_vec()}
                    min={1}
                    max={127}
                    prompt={self.l10n.text("keyboard-velocity")}
                    help={self.l10n.text("keyboard-velocity-hint")}
                    test="keyboard-velocity"
                    onchange={link.callback(Msg::Velocity)}
                />
            </div>
        }
    }
}

impl Component for Keyboard {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let _ports = global.on_ports(
            ctx.link()
                .callback(|_: Change<api::PortId>| Msg::PortsChanged),
        );

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _ports,
            octave: OPENS_ON,
            velocity: VELOCITY,
            held: BTreeSet::new(),
            keys: NodeRef::default(),
        }
    }

    /// **The keys take the keyboard as soon as they are drawn.** A window
    /// whose whole purpose is that the letters play would otherwise want a
    /// click on a key first - which is a note nobody asked for - before the
    /// first typed one sounded.
    fn rendered(&mut self, _: &Context<Self>, first: bool) {
        if !first {
            return;
        }

        let Some(element) = self.keys.cast::<web_sys::HtmlElement>() else {
            return;
        };

        let _ = element.focus();
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.silence();
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Strike(pitch) => self.strike(pitch),
            Msg::Release(pitch) => self.release(pitch),
            Msg::Key(key, down) => {
                let Some(pitch) = self.played(&key) else {
                    return false;
                };

                match down {
                    true => self.strike(pitch),
                    false => self.release(pitch),
                }
            }
            Msg::Silence => self.silence(),
            Msg::Octave(to) => {
                let to = to.clamp(LOWEST, HIGHEST);

                if to == self.octave {
                    return false;
                }

                self.silence();
                self.octave = to;
                true
            }
            Msg::Velocity(velocity) => {
                let velocity = velocity.clamp(1, 127);

                if velocity == self.velocity {
                    return false;
                }

                self.velocity = velocity;
                true
            }
            Msg::PortsChanged => {
                if self.global.virtual_instrument().is_some() {
                    return false;
                }

                self.silence()
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        if self.global.virtual_instrument().is_none() {
            return html! {
                <div class="keyboard-page">
                    <Note
                        test="keyboard-off"
                        text={self.l10n.text("keyboard-off")}
                        detail={self.l10n.text("keyboard-off-detail")}
                    />
                </div>
            };
        }

        let mut white = Vec::with_capacity(usize::from(WHITES));
        let mut black = Vec::with_capacity(usize::from(OCTAVES) * BLACK_AT.len());

        for octave in 0..OCTAVES {
            let base = octave * SEMITONES;
            let whites = f64::from(octave) * 7.0;

            for semitone in WHITE {
                if let Some(pitch) = self.pitch(base + semitone) {
                    white.push(self.key(ctx, pitch, 0.0, false));
                }
            }

            for (semitone, at) in BLACK_AT {
                if let Some(pitch) = self.pitch(base + semitone) {
                    black.push(self.key(ctx, pitch, whites + at, true));
                }
            }
        }

        let octave = self.octave;

        html! {
            <div class="keyboard-page">
                {self.bar(ctx)}

                <div
                    ref={&self.keys}
                    class="keyboard-keys"
                    role="application"
                    tabindex="0"
                    aria-label={self.l10n.msg("keyboard-keys", &args([
                        ("octave", octave.to_string()),
                    ]))}
                    data-test="keyboard-keys"
                    onkeydown={link.batch_callback(move |e: KeyboardEvent| {
                        if e.repeat() {
                            return None;
                        }

                        let key = e.key().to_lowercase();

                        let step = match key.as_str() {
                            "z" => -1,
                            "x" => 1,
                            _ => return Some(Msg::Key(key, true)),
                        };

                        e.prevent_default();
                        Some(Msg::Octave(octave + step))
                    })}
                    onkeyup={link.callback(|e: KeyboardEvent| {
                        Msg::Key(e.key().to_lowercase(), false)
                    })}
                    onblur={link.callback(|_: FocusEvent| Msg::Silence)}
                >
                    {white}
                    {black}
                </div>
            </div>
        }
    }
}
