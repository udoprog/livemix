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
//!
//! **The channel the notes go out on is the desk's, not the window's.** Octave
//! and velocity are how this window is being played and start again every time
//! it opens; the channel is what the instrument sends as, so it is stored and
//! comes back.

use std::collections::BTreeSet;

use api::ValueExt;
use sockel::{Gap, stack};
use web_sys::{KeyboardEvent, PointerEvent};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{Note, NumberSelect, Toggle, pitch_name};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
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

/// The MIDI channels there are, as a person counts them: sixteen, from one.
/// What travels on the wire is one less, which is the only place the other
/// counting appears.
const FIRST_CHANNEL: usize = 1;
const LAST_CHANNEL: usize = 16;

/// The channels offered without typing one. The first is where a device that
/// has never been told otherwise sends; the rest are the corners a person
/// reaches for.
const CHANNELS: [usize; 5] = [1, 2, 9, 10, 16];

/// Where the chosen channel is kept. Beside the switch that offers the device,
/// under `virtual`, because it is a property of the instrument rather than of
/// one browser's window - which is what makes it come back the next time the
/// window opens.
const CHANNEL_KEY: api::ConfigKey = api::ConfigField::Virtual
    .key()
    .with_field(api::ConfigField::Channel);

/// The channel the instrument was left playing on, as a person counts it.
fn stored_channel(global: &Global) -> usize {
    global
        .configs()
        .borrow()
        .get(&CHANNEL_KEY)
        .and_then(ValueExt::to_i64)
        .and_then(|channel| usize::try_from(channel).ok())
        .unwrap_or(FIRST_CHANNEL)
        .clamp(FIRST_CHANNEL, LAST_CHANNEL)
}

/// Remember the channel for the next time the window opens.
fn store_channel(global: &Global, channel: usize) {
    global.set_config(
        CHANNEL_KEY,
        api::Value::i64(channel as i64),
        api::ConfigScope::Global,
    );
}

/// One message the keyboard has decided to send: which channel it goes out on,
/// which pitch, and how hard - a velocity of zero being the release of a note
/// rather than a strike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Struck {
    channel: u8,
    pitch: u8,
    velocity: u8,
}

/// **What is sounding, and the channel it is sounding on.**
///
/// A release names a pitch and a velocity of zero, and the channel it goes out
/// on is whatever the keyboard is set to at the time - so a channel changed
/// under a held key would release it somewhere it was never struck and leave it
/// hanging for as long as the desk is up. Rather than remember a channel per
/// note, the window lets go of everything before it moves, which is the same
/// thing it already does when the octave moves and is a behaviour somebody can
/// see rather than bookkeeping nobody can.
#[derive(Default)]
struct Voices {
    channel: u8,
    held: BTreeSet<u8>,
}

impl Voices {
    /// Everything down, ready to play on `channel` as a person counts it.
    fn new(channel: usize) -> Self {
        Self {
            channel: wire(channel),
            held: BTreeSet::new(),
        }
    }

    /// The channel notes go out on, as it travels.
    fn channel(&self) -> u8 {
        self.channel
    }

    /// Whether this pitch is down.
    fn holds(&self, pitch: u8) -> bool {
        self.held.contains(&pitch)
    }

    /// Take a note down, unless this hand already has it.
    fn strike(&mut self, pitch: u8, velocity: u8) -> Option<Struck> {
        self.held.insert(pitch).then_some(Struck {
            channel: self.channel,
            pitch,
            velocity,
        })
    }

    /// Let a note up, unless it was never down.
    fn release(&mut self, pitch: u8) -> Option<Struck> {
        self.held.remove(&pitch).then_some(Struck {
            channel: self.channel,
            pitch,
            velocity: 0,
        })
    }

    /// **Let go of everything**, on the channel it was struck on.
    fn silence(&mut self) -> Vec<Struck> {
        let channel = self.channel;

        core::mem::take(&mut self.held)
            .into_iter()
            .map(|pitch| Struck {
                channel,
                pitch,
                velocity: 0,
            })
            .collect()
    }

    /// **Play somewhere else from here on**, letting go of everything that is
    /// down first so nothing is left sounding on the channel being left.
    fn retune(&mut self, channel: usize) -> Vec<Struck> {
        let released = self.silence();
        self.channel = wire(channel);
        released
    }
}

/// One channel as it travels, from the number a person reads.
fn wire(channel: usize) -> u8 {
    u8::try_from(channel.clamp(FIRST_CHANNEL, LAST_CHANNEL) - FIRST_CHANNEL).unwrap_or_default()
}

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
    SetL10n(Phrases),
    Strike(u8),
    Release(u8),
    Key(String, bool),
    Silence,
    Octave(i32),
    Velocity(usize),
    Channel(usize),
    ConfigChanged,
    GraphChanged,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {}

pub(crate) struct Keyboard {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _graph: Listener<()>,
    _configs: Listener<Change<api::ConfigKey>>,
    octave: i32,
    velocity: usize,
    voices: Voices,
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

    /// Say what the keyboard has decided, in the order it decided it.
    fn play(&self, struck: impl IntoIterator<Item = Struck>) -> bool {
        let mut said = false;

        for note in struck {
            self.global
                .virtual_note(note.channel, note.pitch, note.velocity);

            said = true;
        }

        said
    }

    /// Take a note down, and say so, unless this hand already has it.
    fn strike(&mut self, pitch: u8) -> bool {
        let velocity = u8::try_from(self.velocity).unwrap_or(127);
        let struck = self.voices.strike(pitch, velocity);
        self.play(struck)
    }

    /// Let a note up, and say so, unless it was never down.
    fn release(&mut self, pitch: u8) -> bool {
        let released = self.voices.release(pitch);
        self.play(released)
    }

    /// **Let go of everything.** What the window does when it goes away, when
    /// the instrument is turned off under it, and when the octave moves - a
    /// note struck on one octave has no key to be released on the next.
    fn silence(&mut self) -> bool {
        let released = self.voices.silence();
        self.play(released)
    }

    /// One key, white or black. A black one is placed over the seam between
    /// two white ones and takes its width from the same count, so the drawing
    /// stays right at any size.
    fn key(&self, ctx: &Context<Self>, pitch: u8, offset: f64, black: bool) -> Html {
        let link = ctx.link();
        let held = self.voices.holds(pitch);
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
                    class::KEYBOARD_KEY,
                    if black { class::KEYBOARD_BLACK } else { class::KEYBOARD_WHITE },
                    held.then_some(class::HELD),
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
                    class={class::PACKED}
                    disabled={!reachable}
                    test={test}
                    title={self.l10n.text(hint)}
                    onclick={link.callback(move |_: MouseEvent| Msg::Octave(to))}
                >
                    <icon name={icon} class={class::TOGGLE_GLYPH} aria-hidden="true" />
                </Toggle>
            }
        };

        let bottom = ((octave + 1) * i32::from(SEMITONES)).clamp(0, 127);
        let named = u8::try_from(bottom).map(pitch_name).unwrap_or_default();

        html! {
            <div class={sockel::ToolbarProps { band: true, ..Default::default() }.classes()}>
                {step(octave - 1, "chevron-left", "keyboard-lower", "keyboard-lower")}
                <span class={class::KEYBOARD_OCTAVE} data-test="keyboard-octave">{named}</span>
                {step(octave + 1, "chevron-right", "keyboard-raise", "keyboard-raise")}

                <span class={class::KEYBOARD_SPACER} />

                <NumberSelect
                    soft=false
                    fill=false
                    current={usize::from(self.voices.channel()) + FIRST_CHANNEL}
                    options={CHANNELS.to_vec()}
                    min={FIRST_CHANNEL}
                    max={LAST_CHANNEL}
                    prompt={self.l10n.text("keyboard-channel")}
                    help={self.l10n.text("keyboard-channel-hint")}
                    test="keyboard-channel"
                    onchange={link.callback(Msg::Channel)}
                />

                <NumberSelect
                    soft=false
                    fill=false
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

        let _graph = global.on_graph(ctx.link().callback(|()| Msg::GraphChanged));
        let _configs = global.on_config(ctx.link().callback(|_| Msg::ConfigChanged));

        let voices = Voices::new(stored_channel(&global));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _graph,
            _configs,
            octave: OPENS_ON,
            velocity: VELOCITY,
            voices,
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
            Msg::Channel(channel) => {
                let channel = channel.clamp(FIRST_CHANNEL, LAST_CHANNEL);

                if channel == usize::from(self.voices.channel()) + FIRST_CHANNEL {
                    return false;
                }

                let released = self.voices.retune(channel);
                self.play(released);

                store_channel(&self.global, channel);
                true
            }
            Msg::ConfigChanged => {
                let stored = stored_channel(&self.global);

                if stored == usize::from(self.voices.channel()) + FIRST_CHANNEL {
                    return false;
                }

                let released = self.voices.retune(stored);
                self.play(released);
                true
            }
            Msg::GraphChanged => {
                if self.global.virtual_instrument_device() {
                    return false;
                }

                self.silence()
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        if !self.global.virtual_instrument_device() {
            return html! {
                <div class={classes!(stack(Gap::Tight), class::KEYBOARD_PAGE)}>
                    <Note
                        class={class::INSET}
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
            <div class={classes!(stack(Gap::Tight), class::KEYBOARD_PAGE)}>
                {self.bar(ctx)}

                <div
                    ref={&self.keys}
                    class={class::KEYBOARD_KEYS}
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

#[cfg(test)]
mod tests {
    use super::{CHANNEL_KEY, FIRST_CHANNEL, Struck, Voices, store_channel, stored_channel, wire};
    use crate::Global;
    use crate::error::ErrorSink;

    fn global() -> Global {
        Global::new(ErrorSink::new(yew::Callback::noop()))
    }

    /// **Nothing hangs when the channel moves under a held key.** A release
    /// carries a pitch and a velocity of zero and takes whatever channel the
    /// keyboard is on, so a note left down across a change would be released on
    /// a channel it was never struck on - and sound until the desk went away.
    #[test]
    fn changing_channel_lets_go_of_everything_first() {
        let mut voices = Voices::new(1);

        voices.strike(60, 100);
        voices.strike(64, 100);

        let released = voices.retune(10);

        assert_eq!(
            released,
            [
                Struck {
                    channel: 0,
                    pitch: 60,
                    velocity: 0
                },
                Struck {
                    channel: 0,
                    pitch: 64,
                    velocity: 0
                },
            ],
            "the releases went out somewhere other than where the notes were struck"
        );

        assert!(!voices.holds(60) && !voices.holds(64));

        assert_eq!(
            voices.strike(60, 100),
            Some(Struck {
                channel: 9,
                pitch: 60,
                velocity: 100
            })
        );

        assert_eq!(
            voices.release(60),
            Some(Struck {
                channel: 9,
                pitch: 60,
                velocity: 0
            })
        );
    }

    /// **A release goes out once and a strike goes out once**, whichever hand
    /// makes it: a key can be taken down by the mouse and let up by the pointer
    /// leaving it, and both hands reach the same set.
    #[test]
    fn a_note_is_struck_once_and_released_once() {
        let mut voices = Voices::new(1);

        assert!(voices.strike(60, 100).is_some());
        assert!(voices.strike(60, 100).is_none());

        assert!(voices.release(60).is_some());
        assert!(voices.release(60).is_none());

        assert!(voices.silence().is_empty());
    }

    /// **The channel is where the window left it, not where a fresh window
    /// starts.** Octave and velocity are how the window is being played and
    /// begin again every time; the channel is what the instrument sends as, so
    /// it is stored beside the switch that offers the device and read back the
    /// next time the keys are drawn.
    #[test]
    fn the_channel_comes_back_the_next_time_the_window_opens() {
        let global = global();

        assert_eq!(CHANNEL_KEY.to_string(), "virtual.channel");
        assert_eq!(stored_channel(&global), FIRST_CHANNEL);

        store_channel(&global, 10);

        assert_eq!(stored_channel(&global), 10);
        assert_eq!(Voices::new(stored_channel(&global)).channel(), 9);
    }

    /// **A stored channel outside the sixteen is brought back inside them.**
    /// The row survives whatever wrote it, and a status byte is only ever four
    /// bits of channel.
    #[test]
    fn a_stored_channel_is_held_inside_the_sixteen() {
        let global = global();

        store_channel(&global, 99);
        assert_eq!(stored_channel(&global), 16);

        store_channel(&global, 0);
        assert_eq!(stored_channel(&global), FIRST_CHANNEL);

        assert_eq!(wire(1), 0);
        assert_eq!(wire(16), 15);
    }
}
