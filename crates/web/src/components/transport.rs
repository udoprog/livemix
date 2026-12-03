//! The transport: rewind, play, stop, record, and where the playhead is.

use sockel::{Align, ClusterProps, Gap, Justify};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use yew::prelude::*;

use api::TransportCommand;

use crate::Global;
use crate::class;
use crate::components::{Block, ControlAddress, GridMenu, PressReadout, band_part, block_row_of};
use crate::ctx::link_ctx;
use crate::l10n::Phrases;
use crate::state::{GlobalSamples, Listener};
use crate::ui::{is_pressing, is_typing};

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

    for (place, part) in text.rsplit(':').enumerate() {
        if place > 2 {
            return None;
        }

        let part = part.trim();

        let value: f64 = part.parse().ok()?;

        if !value.is_finite() || value < 0.0 {
            return None;
        }

        seconds += value * 60f64.powi(place as i32);
    }

    Some(seconds)
}

pub(crate) enum Msg {
    SetL10n(Phrases),
    Changed,
    Frame,
    Command(TransportCommand),
    /// A key pressed anywhere on the page. A press some window already
    /// answered arrives default-prevented and is left alone, so one press is
    /// never answered twice.
    Key(KeyboardEvent),
    ToggleReturn,
    Panic,
    Edit(Option<String>),
    EditHere,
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

/// Every press the bar needs, built once. The bar redraws on the meter frame,
/// and a callback made in `view` is a fresh `Rc` that leaves each block's props
/// unequal to the last frame's - so the row would redraw whether or not
/// anything about it had moved.
struct Presses {
    rewind: Callback<MouseEvent>,
    play: Callback<MouseEvent>,
    stop: Callback<MouseEvent>,
    record: Callback<MouseEvent>,
    returns: Callback<MouseEvent>,
    panic: Callback<MouseEvent>,
    edit: Callback<MouseEvent>,
    grid_menu: Callback<MouseEvent>,
}

impl Presses {
    fn new(link: &html::Scope<TransportBar>) -> Self {
        Self {
            rewind: link
                .callback(|_: MouseEvent| Msg::Command(TransportCommand::Seek { position: 0 })),
            play: link.callback(|_: MouseEvent| Msg::Command(TransportCommand::Play)),
            stop: link.callback(|_: MouseEvent| Msg::Command(TransportCommand::Stop)),
            record: link.callback(|_: MouseEvent| Msg::Command(TransportCommand::Record)),
            returns: link.callback(|_: MouseEvent| Msg::ToggleReturn),
            panic: link.callback(|_: MouseEvent| Msg::Panic),
            edit: link.callback(|_: MouseEvent| Msg::EditHere),
            grid_menu: link.callback(|e: MouseEvent| {
                e.prevent_default();
                Msg::GridMenu(Some((f64::from(e.client_x()), f64::from(e.client_y()))))
            }),
        }
    }
}

pub(crate) struct TransportBar {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    samples: GlobalSamples,
    _samples_handle: Option<ContextHandle<GlobalSamples>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _transport: Listener<()>,
    _config: Listener<crate::state::Change<api::ConfigKey>>,
    _midi_learn: Listener<()>,
    editing: Option<String>,
    field: NodeRef,
    grid_at: Option<(f64, f64)>,
    on_grid_close: Callback<()>,
    keydown: Option<Closure<dyn FnMut(KeyboardEvent)>>,
    presses: Presses,
}

impl Component for TransportBar {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let (samples, _samples_handle) = link_ctx(ctx.link(), ctx.link().callback(|_| Msg::Frame));

        let (l10n, _l10n_handle) =
            link_ctx::<Self, Phrases>(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let _transport = global.on_transport(ctx.link().callback(|()| Msg::Changed));
        let _config = global.on_config(ctx.link().callback(|_| Msg::Changed));
        let _midi_learn = global.on_midi_learn(ctx.link().callback(|()| Msg::Changed));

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
            presses: Presses::new(ctx.link()),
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
            Msg::Frame => self.editing.is_none(),
            Msg::Command(command) => {
                self.global.set_transport(command);
                true
            }
            Msg::EditHere => {
                let at = timecode(self.seconds());

                if self.editing.as_deref() == Some(at.as_str()) {
                    return false;
                }

                self.editing = Some(at);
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
                self.editing = Some(draft);
                false
            }
            Msg::Typed(seconds) => {
                self.editing = None;

                let Some(seconds) = seconds else {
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
            Msg::Panic => {
                self.global.midi_panic();
                false
            }
            Msg::Key(event) => {
                if event.default_prevented() || is_typing(event.target()) {
                    return false;
                }

                if event.repeat() {
                    return false;
                }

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

                if event.alt_key() {
                    return false;
                }

                let command = match event.code().as_str() {
                    "Space" if is_pressing(event.target()) => {
                        return false;
                    }
                    "Space" => {
                        if self.global.transport().borrow().transport.playing {
                            TransportCommand::Stop
                        } else {
                            TransportCommand::Play
                        }
                    }
                    "KeyR" => TransportCommand::Record,
                    "Home" => TransportCommand::Seek { position: 0 },
                    "End" => TransportCommand::Seek {
                        position: self.last_take(),
                    },
                    _ => return false,
                };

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
        let t = self.global.transport().borrow().transport;

        let rewind = Block::new(class::REWIND, "rewind", self.l10n.text("tracks-rewind"))
            .icon("backward")
            .address(self.control(api::GlobalControl::Rewind), &self.global)
            .onclick(self.presses.rewind.clone());

        let play = Block::new(class::PLAY, "play", self.l10n.text("tracks-play"))
            .icon("play")
            .pressed(t.playing)
            .address(self.control(api::GlobalControl::Play), &self.global)
            .onclick(self.presses.play.clone());

        let stop = Block::new(class::STOP, "stop", self.l10n.text("tracks-stop"))
            .icon("stop")
            .pressed(!t.playing)
            .address(self.control(api::GlobalControl::Stop), &self.global)
            .onclick(self.presses.stop.clone());

        let record = Block::new(class::RECORD, "record", self.l10n.text("tracks-record"))
            .icon("record-circle")
            .pressed(t.armed)
            .extra(if t.captures() { class::CAPTURING } else { "" })
            .address(self.control(api::GlobalControl::Record), &self.global)
            .onclick(self.presses.record.clone());

        let returns = Block::new(
            class::REWIND,
            "return-on-stop",
            self.l10n.text("tracks-return-toggle"),
        )
        .icon("arrow-uturn-left")
        .pressed(self.global.tracks_config().return_on_stop)
        .address(self.control(api::GlobalControl::ReturnOnStop), &self.global)
        .onclick(self.presses.returns.clone());

        let seconds = self.seconds();

        html! {
            <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::TRANSPORT, ctx.props().class.clone())}>
                {block_row_of([rewind, play, stop, record, returns], classes!(class::TRANSPORT_KEYS))}
                {self.clock(ctx, seconds)}
                {self.bars(seconds)}
                {self.panic()}

                if let Some(at) = self.grid_at {
                    <GridMenu {at} onclose={self.on_grid_close.clone()} />
                }
            </div>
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
    fn panic(&self) -> Html {
        if !self.global.has_midi() {
            return Html::default();
        }

        block_row_of(
            [Block::new(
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
            .onclick(self.presses.panic.clone())],
            band_part(false),
        )
    }

    fn bars(&self, seconds: f64) -> Html {
        let Some(tempo) = self.global.tracks_config().tempo else {
            return Html::default();
        };

        html! {
            <readout
                class={classes!(class::TRANSPORT_BARS, class::CLICKABLE)}
                data-test="transport-bars"
                title={self.l10n.text("transport-bars-hint")}
                oncontextmenu={self.presses.grid_menu.clone()}
            >
                {tempo.label(seconds)}
            </readout>
        }
    }

    /// Where the playhead is, in seconds, against the graph's rate.
    fn seconds(&self) -> f64 {
        let rate = self.samples.samples().borrow().sample_rate();
        let rate = if rate == 0 { 48_000.0 } else { f64::from(rate) };

        self.global.transport().borrow().transport.position as f64 / rate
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
                <readout class={class::TRANSPORT_CLOCK} data-test="transport-clock">{"-"}</readout>
            };
        }

        let Some(draft) = self.editing.clone() else {
            return html! {
                <PressReadout
                    class={class::TRANSPORT_CLOCK}
                    test="transport-clock"
                    title={self.l10n.text("transport-clock-hint")}
                    onclick={self.presses.edit.clone()}
                    oncontextmenu={self.presses.grid_menu.clone()}
                >
                    {timecode(seconds)}
                </PressReadout>
            };
        };

        let onchange = link.callback(|e: Event| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();
            Msg::Typed(parse_timecode(&input.value()))
        });

        let oninput = link.callback(|e: InputEvent| {
            let input: web_sys::HtmlInputElement = e.target_unchecked_into();
            Msg::Typing(input.value())
        });

        let onblur = link.callback(|_: FocusEvent| Msg::Edit(None));

        let onkeydown = link.batch_callback(|e: KeyboardEvent| {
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
                class={class::TRANSPORT_CLOCK}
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
