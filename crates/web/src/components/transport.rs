//! The transport: rewind, play, stop, record, and where the playhead is.

use wasm_bindgen::UnwrapThrowExt;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use yew::prelude::*;

use api::TransportCommand;

use crate::Global;
use crate::components::{Block, ControlAddress, GridMenu, row};
use crate::l10n::L10n;
use crate::state::{GlobalSamples, Listener};
use crate::ui::is_typing;

/// Seconds as `h:mm:ss.mmm`.
pub(crate) fn timecode(seconds: f64) -> String {
    let seconds = seconds.max(0.0);

    let hours = (seconds / 3600.0).floor();
    let rest = seconds - hours * 3600.0;
    let minutes = (rest / 60.0).floor();
    let rest = rest - minutes * 60.0;

    format!("{hours:.0}:{minutes:02.0}:{rest:06.3}")
}

/// The inverse: a typed time, as seconds.
pub(crate) fn parse_timecode(text: &str) -> Option<f64> {
    let text = text.trim();

    if text.is_empty() {
        return None;
    }

    let mut seconds = 0.0;

    // Seconds, then minutes, then hours — each field sixty times the last.
    for (place, part) in text.rsplit(':').enumerate() {
        if place > 2 {
            return None;
        }

        let part = part.trim();

        // An empty field is a typo rather than a zero: `1::30` means nothing,
        // and guessing which of the two neighbours it belongs to is guessing.
        let value: f64 = part.parse().ok()?;

        if !value.is_finite() || value < 0.0 {
            return None;
        }

        seconds += value * 60f64.powi(place as i32);
    }

    Some(seconds)
}

pub(crate) enum Msg {
    SetL10n(L10n),
    Changed,
    Frame,
    Command(TransportCommand),
    Key(KeyboardEvent),
    ToggleReturn,
    Panic,
    Edit(Option<String>),
    GridMenu(Option<(f64, f64)>),
    Typing(String),
    Typed(Option<f64>),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or(true)]
    pub(crate) ready: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
    #[prop_or_default]
    pub(crate) shortcuts: bool,
}

pub(crate) struct TransportBar {
    global: Global,
    _global_handle: ContextHandle<Global>,
    samples: GlobalSamples,
    _samples_handle: ContextHandle<GlobalSamples>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    _transport: Listener<()>,
    _config: Listener<crate::state::Change<api::ConfigKey>>,
    _midi_learn: Listener<()>,
    editing: Option<String>,
    field: NodeRef,
    grid_at: Option<(f64, f64)>,
    on_grid_close: Callback<()>,
    keydown: Option<Closure<dyn FnMut(KeyboardEvent)>>,
}

impl Component for TransportBar {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        // The playhead rides the meter frame, so this is re-rendered by the same
        // context the meters are: a topic firing sixty times a second would be
        // this component asking to redraw for a number it is about to read
        // anyway.
        let (samples, _samples_handle) = ctx
            .link()
            .context(ctx.link().callback(|_| Msg::Frame))
            .expect_throw("missing samples");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context::<L10n>(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let _transport = global.on_transport(ctx.link().callback(|()| Msg::Changed));
        let _config = global.on_config(ctx.link().callback(|_| Msg::Changed));
        let _midi_learn = global.on_midi_learn(ctx.link().callback(|()| Msg::Changed));

        // On the *document*, because a shortcut you have to aim is not a
        // shortcut: space works from anywhere in the application, which is the
        // whole reason it is worth having.
        let keydown = ctx.props().shortcuts.then(|| {
            let on_key = ctx.link().callback(Msg::Key);

            let closure =
                Closure::<dyn FnMut(KeyboardEvent)>::wrap(Box::new(move |event: KeyboardEvent| {
                    on_key.emit(event);
                }));

            if let Some(document) = web_sys::window().and_then(|w| w.document()) {
                let _ = document
                    .add_event_listener_with_callback("keydown", closure.as_ref().unchecked_ref());
            }

            closure
        });

        Self {
            global,
            _global_handle,
            samples,
            _samples_handle,
            l10n,
            _l10n_handle,
            _transport,
            _config,
            _midi_learn,
            editing: None,
            field: NodeRef::default(),
            grid_at: None,
            on_grid_close: ctx.link().callback(|()| Msg::GridMenu(None)),
            keydown,
        }
    }

    /// **Take the document listener off with the bar.**
    fn destroy(&mut self, _: &Context<Self>) {
        let (Some(keydown), Some(document)) = (
            self.keydown.take(),
            web_sys::window().and_then(|w| w.document()),
        ) else {
            return;
        };

        _ = document
            .remove_event_listener_with_callback("keydown", keydown.as_ref().unchecked_ref());
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Changed => true,
            // **Nothing redraws for a frame while the readout is being typed
            // into.** The frame is what moves the playhead, and the playhead is
            // the one thing on this bar that is not being shown just now — the
            // clock is holding what is being typed instead. Redrawing anyway
            // would write the field's own text back into it sixty times a
            // second, which some browsers answer by putting the caret at the
            // end.
            //
            // Nothing else here moves on a frame: which buttons are lit comes
            // from the transport, and that arrives on its own topic.
            Msg::Frame => self.editing.is_none(),
            Msg::Command(command) => {
                self.global.set_transport(command);
                true
            }
            Msg::Edit(draft) => {
                if self.editing == draft {
                    return false;
                }

                self.editing = draft;
                true
            }
            Msg::GridMenu(at) => {
                if self.grid_at == at {
                    return false;
                }

                self.grid_at = at;
                true
            }
            Msg::Typing(draft) => {
                // Held, and *not* redrawn for: the field already has what was
                // typed in it, and rendering it back would be the component
                // fighting the caret.
                self.editing = Some(draft);
                false
            }
            Msg::Typed(seconds) => {
                self.editing = None;

                let Some(seconds) = seconds else {
                    // Not a time. The field simply closes, leaving the playhead
                    // where it was — which is the honest answer to something
                    // that named nowhere.
                    return true;
                };

                let rate = self.samples.samples().borrow().sample_rate();
                let rate = if rate == 0 { 48_000.0 } else { f64::from(rate) };

                self.global.set_transport(TransportCommand::Seek {
                    position: (seconds.max(0.0) * rate) as u64,
                });

                true
            }
            Msg::ToggleReturn => {
                let mut next = self.global.tracks_config();
                next.return_on_stop = !next.return_on_stop;

                if let Some(payload) = next.encode() {
                    self.global.set_config(
                        api::TracksConfig::KEY,
                        payload,
                        api::TracksConfig::SCOPE,
                    );
                }

                true
            }
            // Nothing is redrawn: a panic changes no state anywhere, so there is
            // nothing on the surface for it to move. What it does happens on the
            // audio thread, and the evidence is a synth going quiet.
            Msg::Panic => {
                self.global.midi_panic();
                false
            }
            Msg::Key(event) => {
                if is_typing(event.target()) {
                    return false;
                }

                // Held down is one press. A key that repeated would toggle the
                // transport as fast as the keyboard fires.
                if event.repeat() {
                    return false;
                }

                // **Undo and redo, from anywhere.**
                //
                // Here rather than on the tracks window, which is where they
                // began: what they undo is a take, but the mistake they exist
                // for is a press aimed at the wrong thing — and a press aimed at
                // the wrong thing very often lands on a *different window*. A
                // shortcut you have to first go and click the right panel to use
                // is one that is not there when it is needed.
                //
                // This bar is the copy that is always mounted, which is why it
                // already answers the space bar; see `Props::shortcuts`.
                //
                // Shift-Z as well as Y, because both are redo depending on which
                // application taught you: Y is the Windows convention and
                // shift-Z is everywhere else.
                if event.ctrl_key() || event.meta_key() {
                    let redo = match event.code().as_str() {
                        "KeyZ" => event.shift_key(),
                        "KeyY" => true,
                        _ => return false,
                    };

                    event.prevent_default();
                    self.global.undo(redo);
                    return false;
                }

                // Any other modifier means the press is aimed at the browser or
                // the desktop rather than at the mixer — Ctrl-R is a reload, and
                // reloading is a thing people do here.
                if event.alt_key() {
                    return false;
                }

                // `code` rather than `key`, so these are physical keys whatever
                // the layout: `key` on a space is `" "`, which is also what a
                // keyboard produces in a hundred other ways.
                let command = match event.code().as_str() {
                    // One key, both ways round: the transport has exactly two
                    // states to be in, so a second key for stop would be a key
                    // nobody reaches for.
                    "Space" => {
                        if self.global.transport().borrow().transport.playing {
                            TransportCommand::Stop
                        } else {
                            TransportCommand::Play
                        }
                    }
                    // Arming, which is a mode and so is a toggle either way — it
                    // does not start the transport, exactly as the button does
                    // not.
                    "KeyR" => TransportCommand::Record,
                    // **The two ends of the tape.** Home is the start, which is
                    // a number; End is wherever the last take stops, which is a
                    // question about the model — and it is the *material* rather
                    // than the view, so it means the same thing whatever the
                    // timeline happens to be zoomed to.
                    //
                    // Here rather than on the tracks window, for the reason undo
                    // is: they are about where the tape is, and where the tape is
                    // is what the always-mounted bar in the toolbar shows. A
                    // shortcut you have to click the right panel to use is one
                    // that is not there when it is wanted.
                    "Home" => TransportCommand::Seek { position: 0 },
                    "End" => TransportCommand::Seek {
                        position: self.last_take(),
                    },
                    _ => return false,
                };

                // Otherwise the browser scrolls on a space, and — worse —
                // re-presses whichever button was last clicked, since space
                // activates a focused control. That is how a space bar aimed at
                // the transport would arm recording.
                event.prevent_default();

                self.global.set_transport(command);
                true
            }
        }
    }

    /// Focus the field the moment it appears, and select what is in it.
    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        if self.editing.is_none() {
            return;
        }

        if let Some(field) = self.field.cast::<web_sys::HtmlInputElement>() {
            // Only when it is not already the focused element, or every frame of
            // the meter would put the caret back to a selection while somebody
            // is typing.
            let focused = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.active_element())
                .and_then(|active| active.dyn_into::<web_sys::HtmlInputElement>().ok())
                .is_some_and(|active| active == field);

            if !focused {
                let _ = field.focus();
                field.select();
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let t = self.global.transport().borrow().transport;

        // **Every one of these carries its address**, which is what puts it on
        // a surface and under MIDI learn. A transport worked from a controller
        // is the case this whole bar exists for: a hand on the desk pressing
        // play is not a hand reaching for a pointer.
        let rewind = Block::new("rewind", "rewind", self.l10n.text("tracks-rewind"))
            .icon("backward")
            .address(self.control(api::GlobalControl::Rewind), &self.global)
            .onclick(
                link.callback(|_: MouseEvent| Msg::Command(TransportCommand::Seek { position: 0 })),
            );

        let play = Block::new("play", "play", self.l10n.text("tracks-play"))
            .icon("play")
            // Lit whenever the playhead is moving, recording or not. It was lit
            // for "playing and not recording", on the reasoning that two lit
            // buttons would be the bar claiming to do two things — which had it
            // backwards: a record pass *is* playing, and putting the light out
            // meant the play button went dark at the exact moment the transport
            // was most obviously running. The two buttons say two different
            // things, and both are true at once.
            .pressed(t.playing)
            .address(self.control(api::GlobalControl::Play), &self.global)
            .onclick(link.callback(|_: MouseEvent| Msg::Command(TransportCommand::Play)));

        let stop = Block::new("stop", "stop", self.l10n.text("tracks-stop"))
            .icon("stop")
            .pressed(!t.playing)
            .address(self.control(api::GlobalControl::Stop), &self.global)
            .onclick(link.callback(|_: MouseEvent| Msg::Command(TransportCommand::Stop)));

        let record = Block::new("record", "record", self.l10n.text("tracks-record"))
            // A microphone stood here, which is a *source* rather than a
            // command: it says what is being recorded, where a button beside
            // play and stop has to say what pressing it does.
            .icon("record-circle")
            // Lit by the *arm*, not by whether a take is being written. It is a
            // mode: it stays lit across a stop, because the next pass is still
            // going to be a take. Lit by `recording` instead, it went out every
            // time the transport stopped and the arm it was drawing was
            // invisible — which is the same button lying about itself as a
            // light that cannot be put out.
            .pressed(t.armed)
            // While actually capturing it says so as well, so "armed, and the
            // next pass is a take" and "on tape right now" are told apart at a
            // glance rather than by watching the clock beside it.
            .extra(if t.captures() { "capturing" } else { "" })
            .address(self.control(api::GlobalControl::Record), &self.global)
            .onclick(link.callback(|_: MouseEvent| Msg::Command(TransportCommand::Record)));

        // Whether stopping comes back to where the pass began.
        //
        // A button rather than only a setting, because it is switched as often
        // as the transport is worked — you turn it on to rehearse a passage and
        // off again to go looking through one — and a setting you reach for that
        // often is a control. It is the same stored row the settings page
        // writes, which is the arrangement the buffer size already has: the
        // toolbar for the press, the page for the explanation.
        let returns = Block::new(
            "rewind",
            "return-on-stop",
            self.l10n.text("tracks-return-toggle"),
        )
        .icon("arrow-uturn-left")
        .pressed(self.global.tracks_config().return_on_stop)
        .address(self.control(api::GlobalControl::ReturnOnStop), &self.global)
        .onclick(link.callback(|_: MouseEvent| Msg::ToggleReturn));

        let rate = self.samples.samples().borrow().sample_rate();
        let rate = if rate == 0 { 48_000.0 } else { f64::from(rate) };

        let seconds = t.position as f64 / rate;

        html! {
            <span class={classes!("transport", ctx.props().class.clone())}>
                {row([rewind, play, stop, record, returns])}
                {self.clock(ctx, seconds)}
                {self.bars(ctx, seconds)}
                {self.panic(ctx)}

                // **The grid, from the reading it is about.** Where a take
                // lands is a question that comes up while looking at the clock,
                // and the tracks window's own button for it is somewhere else
                // entirely — in another window, which on the toolbar's copy of
                // this bar may not even be open. Opened where the pointer is
                // (`ContextMenu`'s `at`), because it was asked for by pointing.
                if let Some(at) = self.grid_at {
                    <GridMenu {at} onclose={self.on_grid_close.clone()} />
                }
            </span>
        }
    }
}

impl TransportBar {
    /// One control of the desk, as an address.
    fn control(&self, control: api::GlobalControl) -> ControlAddress {
        ControlAddress::Global { control }
    }

    /// **Where the playhead is, said in bars and beats**, beside the clock and
    /// only while there is a tempo to say it in.
    fn panic(&self, ctx: &Context<Self>) -> Html {
        if !self.global.has_midi() {
            return Html::default();
        }

        // An address, which is what puts it on a surface and under MIDI learn —
        // and a panic on a physical button is where a panic actually wants to
        // be. It is also the argument for the address existing at all: this is
        // the one control somebody reaches for without looking, and looking is
        // what a pointer costs.
        row([Block::new(
            "panic",
            "midi-panic",
            self.l10n.text("transport-panic-hint"),
        )
        .icon("exclamation-circle")
        .address(
            ControlAddress::Global {
                control: api::GlobalControl::MidiPanic,
            },
            &self.global,
        )
        .onclick(ctx.link().callback(|_: MouseEvent| Msg::Panic))])
    }

    fn bars(&self, ctx: &Context<Self>, seconds: f64) -> Html {
        let Some(tempo) = self.global.tracks_config().tempo else {
            return Html::default();
        };

        html! {
            <readout
                class="transport-bars clickable"
                data-test="transport-bars"
                title={self.l10n.text("transport-bars-hint")}
                oncontextmenu={Self::grid_menu(ctx.link())}
            >
                {tempo.label(seconds)}
            </readout>
        }
    }

    /// A right-click asking for the grid menu, wherever the reading is drawn.
    fn grid_menu(link: &html::Scope<Self>) -> Callback<MouseEvent> {
        link.callback(|e: MouseEvent| {
            e.prevent_default();
            Msg::GridMenu(Some((f64::from(e.client_x()), f64::from(e.client_y()))))
        })
    }

    /// Where the last take on any lane ends, in frames.
    fn last_take(&self) -> u64 {
        self.global
            .tracks()
            .borrow()
            .values()
            .flat_map(|track| track.snippets.values())
            .map(|snippet| snippet.at.saturating_add(snippet.len()))
            .max()
            .unwrap_or(0)
    }

    /// Where the playhead is: a reading, and a field once it is pressed.
    fn clock(&self, ctx: &Context<Self>, seconds: f64) -> Html {
        let link = ctx.link();

        if !ctx.props().ready {
            return html! {
                <readout class="transport-clock" data-test="transport-clock">{"-"}</readout>
            };
        }

        let Some(draft) = self.editing.clone() else {
            // Opened with the time it is showing already in it, which is a good
            // place to start editing from and a nuisance to have to type out.
            let start = timecode(seconds);

            return html! {
                <readout
                    class="transport-clock clickable"
                    data-test="transport-clock"
                    title={self.l10n.text("transport-clock-hint")}
                    onclick={link.callback(move |_: MouseEvent| Msg::Edit(Some(start.clone())))}
                    oncontextmenu={Self::grid_menu(link)}
                >
                    {timecode(seconds)}
                </readout>
            };
        };

        // Committed on change — which fires on Enter and on losing focus — so
        // the two ways of being finished with a field are one path. Escape is
        // the way out that changes nothing, which is what it means everywhere
        // else here.
        let onchange = link.callback(|e: Event| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();
            Msg::Typed(parse_timecode(&input.value()))
        });

        let oninput = link.callback(|e: InputEvent| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();
            Msg::Typing(input.value())
        });

        // **The way out of a field nobody typed in.** `change` was the whole of
        // how the readout closed, and it fires on losing focus *only if the
        // value moved* — so pressing the reading and then clicking anywhere else
        // left a text field standing in the toolbar with no way back to a
        // reading short of typing a time and pressing Enter. `blur` always
        // fires. It arrives after `change`, so a time that was typed is still
        // committed by the arm above and this only puts the field away.
        let onblur = link.callback(|_: FocusEvent| Msg::Edit(None));

        let onkeydown = link.batch_callback(|e: KeyboardEvent| {
            // Stopped either way, or the document listener above reads the
            // space in a time as a press of the transport.
            e.stop_propagation();

            match e.key().as_str() {
                "Escape" => Some(Msg::Edit(None)),
                _ => None,
            }
        });

        html! {
            <input
                ref={self.field.clone()}
                type="text"
                class="transport-clock"
                data-test="transport-clock-field"
                value={draft}
                {oninput}
                {onchange}
                {onblur}
                {onkeydown}
            />
        }
    }
}
