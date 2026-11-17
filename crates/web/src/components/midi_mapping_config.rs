//! **One mapping, with room to say all of it.**

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{
    AddressField, BarHost, Choice, Confirm, ControlAddress, ControlAddressExt, MidiRangeField,
    Number, NumberField, RelatedItem, RelatedToolbar, Select, Swatch, Switch, Toggle, controllers,
    form, mcu, midi_mappings, named,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener};
use crate::ui::{ContextMenu, Help, MenuRow, OpenWindows, Ticker, WindowKind, copy};

/// How often the traffic is asked for while a note is being picked, in
/// milliseconds. The mappings window's own, and for its reason: a note being
/// pressed is something somebody is doing *now*.
const POLL_MS: i32 = 100;

/// How long after a message a note still reads as sounding, in milliseconds.
const MOVING_MS: u64 = 400;

/// **Why Listen would hear nothing**, or `None` where it can. Listening takes
/// the next message from any controller and points the mapping at whichever
/// sent it, so it is only impossible when no controller on the desk can be
/// heard at all.
pub(crate) fn listen_blocked(global: &Global) -> Option<&'static str> {
    let all = controllers::controllers(global);

    if all.is_empty() {
        return Some("midi-listen-no-controller");
    }

    let mut joined = false;

    for (id, _) in all {
        if controllers::is_subscribed(global, id) {
            return None;
        }

        let Some(port) = controllers::side(global, id, api::Direction::Input) else {
            continue;
        };

        joined = true;

        if !controllers::device_link_failed(global, port)
            && !controllers::device_link_absent(global, port)
        {
            return None;
        }
    }

    Some(match joined {
        true => "midi-listen-unplugged",
        false => "midi-listen-no-input",
    })
}

/// **A mapping's trigger as its controller reads it.** A mapping follows its
/// controller's protocol; one stored before it did, or pointed at no
/// controller, is shown as it was kept.
pub(crate) fn following(global: &Global, mapping: &api::MidiMapping) -> api::Trigger {
    match controllers::held(global, mapping.controller) {
        Some(held) => trigger_for(held.protocol, mapping.trigger),
        None => mapping.trigger,
    }
}

/// **One trigger read in a protocol**, keeping the half that is not in force.
pub(crate) fn trigger_for(protocol: api::MidiProtocol, trigger: api::Trigger) -> api::Trigger {
    let mcu = protocol == api::MidiProtocol::Mcu;

    api::Trigger {
        raw: !mcu,
        mcu: trigger.mcu.or(mcu.then_some(api::McuControl {
            kind: api::McuKind::Fader,
            strip: 0,
        })),
        ..trigger
    }
}

pub(crate) enum Msg {
    Changed,
    SetEnabled(bool),
    SetController(api::ControllerId),
    SetTrigger(api::Trigger),
    Learn,
    Poll,
    Arrived(api::MidiMonitorResponse),
    SetMode(api::MidiMode),
    SetTakeover(api::Takeover),
    SetRange(Option<api::MidiRange>),
    TypeAddress(String),
    Copy,
    ShowControl,
    ArmClear(bool),
    Clear,
    SetGlobal(Global),
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
    FileMenu(bool),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) id: api::MidiBindingId,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct MidiMappingConfig {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    _configs: Listener<Change<api::ConfigKey>>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _learn: Listener<()>,
    _graph: Listener<()>,
    confirm_clear: bool,
    file_menu: bool,
    file_anchor: NodeRef,
    typing: Option<AttrValue>,
    sources: Vec<api::MidiSource>,
    now: u64,
    ticker: Ticker,
}

impl Component for MidiMappingConfig {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) =
            link_ctx::<Self, Global>(link, link.callback(Msg::SetGlobal));

        let (l10n, _l10n_handle) = link_ctx::<Self, Phrases>(link, link.callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx::<Self, OpenWindows>(link, link.callback(Msg::SetOpenWindows));

        let ticker = Ticker::every(ctx, POLL_MS, || Msg::Poll);

        let _configs = global.on_config(link.callback(|_| Msg::Changed));
        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _buses = global.on_buses(link.callback(|_| Msg::Changed));
        let _learn = global.on_midi_learn(link.callback(|_| Msg::Changed));
        let _graph = global.on_graph(link.callback(|_| Msg::Changed));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            _configs,
            _ports,
            _buses,
            _learn,
            _graph,
            confirm_clear: false,
            file_menu: false,
            file_anchor: NodeRef::default(),
            typing: None,
            sources: Vec::new(),
            now: 0,
            ticker,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let id = ctx.props().id;

        match msg {
            Msg::Changed => true,
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::SetEnabled(enabled) => {
                midi_mappings::edit(&self.global, id, |m| m.enabled = enabled);
                false
            }
            Msg::SetController(controller) => {
                let protocol = controllers::held(&self.global, controller)
                    .map(|held| held.protocol)
                    .unwrap_or_default();

                midi_mappings::edit(&self.global, id, |m| {
                    m.controller = controller;
                    m.trigger = trigger_for(protocol, m.trigger);
                });

                false
            }
            Msg::SetTrigger(trigger) => {
                midi_mappings::edit(&self.global, id, |m| m.trigger = trigger);
                false
            }
            Msg::Poll => {
                if !self.wants_traffic(ctx) || !self.ticker.claim() {
                    return false;
                }

                self.global
                    .midi_monitor(0, ctx.link().callback(Msg::Arrived));

                false
            }
            Msg::Arrived(response) => {
                self.ticker.release();

                let now = response.now;

                let lit = |at: u64| {
                    self.sources
                        .iter()
                        .flat_map(|source| source.state.iter())
                        .any(|state| at.saturating_sub(state.at) <= MOVING_MS)
                };

                let watching = lit(now) || lit(self.now);
                let moved = self.sources != response.sources || (self.now != now && watching);

                self.sources = response.sources;
                self.now = now;
                moved
            }
            Msg::Learn => {
                let armed = self.learning(ctx);

                let control = self.mapping(ctx).map(|m| m.control);

                self.global.set_midi_learn_into(
                    armed.then_some(None).unwrap_or(control),
                    (!armed).then_some(id),
                );

                false
            }
            Msg::SetMode(mode) => {
                midi_mappings::edit(&self.global, id, |m| m.mode = mode);
                false
            }
            Msg::SetTakeover(takeover) => {
                midi_mappings::edit(&self.global, id, |m| m.takeover = takeover);
                false
            }
            Msg::SetRange(range) => {
                midi_mappings::edit(&self.global, id, |m| m.range = range);
                false
            }
            Msg::TypeAddress(text) => {
                match text.parse::<ControlAddress>() {
                    Ok(control) if control.read(&self.global, &self.l10n).is_some() => {
                        midi_mappings::edit(&self.global, id, |m| m.control = control);

                        self.typing = None;
                    }
                    _ => self.typing = Some(text.into()),
                }

                true
            }
            Msg::Copy => {
                if let Some(mapping) = self.mapping(ctx) {
                    copy(&mapping.control.to_string());
                }

                false
            }
            Msg::ShowControl => {
                let Some(mapping) = self.mapping(ctx) else {
                    return false;
                };

                if let Some(kind) = window_of(mapping.control) {
                    self.open_windows.show(kind);
                }

                false
            }
            Msg::ArmClear(armed) => {
                self.confirm_clear = armed;
                true
            }
            Msg::FileMenu(open) => {
                self.file_menu = open;
                true
            }
            Msg::Clear => {
                self.confirm_clear = false;
                midi_mappings::clear(&self.global, id);
                self.open_windows.close(WindowKind::MidiMapping(id));
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let Some(mapping) = self.mapping(ctx) else {
            return html! {
                <p class={class::EMPTY_PAGE}>{self.l10n.text("midi-config-gone")}</p>
            };
        };

        html! {
            <div class={class::FORM} data-test="midi-config">
                <RelatedToolbar
                    label={self.l10n.text("config-related-label")}
                    host={ctx.props().menus.clone()}
                    items={vec![self.file_item(ctx)]}
                />

                {self.file_menu(ctx)}
                {self.clear_confirm(ctx)}

                {self.subject(ctx, &mapping)}
                {self.listens(ctx, &mapping)}
                {self.reading(ctx, &mapping)}
                {self.range(ctx, &mapping)}
            </div>
        }
    }
}

impl MidiMappingConfig {
    /// Whether this mapping listens for a note, and so wants to hear which
    /// notes are sounding.
    fn wants_traffic(&self, ctx: &Context<Self>) -> bool {
        self.mapping(ctx).is_some_and(|m| {
            let trigger = following(&self.global, &m);
            trigger.mcu().is_none() && trigger.note
        })
    }

    /// **Whether this note is sounding on the mapping's own controller.**
    fn sounding(&self, controller: api::ControllerId, note: u8) -> bool {
        self.sources
            .iter()
            .filter(|source| source.subject == api::MidiSubject::Controller { id: controller })
            .any(|source| {
                source.state.iter().any(|state| {
                    state.control.kind == api::MidiControlKind::Note
                        && state.control.number == note
                        && self.now.saturating_sub(state.at) <= MOVING_MS
                })
            })
    }

    fn learning(&self, ctx: &Context<Self>) -> bool {
        let armed = *self.global.midi_learn().borrow();

        armed.is_some() && armed == self.mapping(ctx).map(|m| m.control)
    }

    fn mapping(&self, ctx: &Context<Self>) -> Option<api::MidiMapping> {
        self.global
            .configs()
            .borrow()
            .get(&api::MidiMapping::key(ctx.props().id))
            .and_then(api::MidiMapping::decode)
    }

    /// **What it moves, and the address it moves it by.**
    fn subject(&self, ctx: &Context<Self>, mapping: &api::MidiMapping) -> Html {
        let link = ctx.link();
        let address = mapping.control;

        let gone = address.read(&self.global, &self.l10n).is_none();

        html! {
                   <>
                   {form::unmarked(
                       &self.l10n,
                       "midi-config-control",
                       html! {
                           <AddressField
                               value={self.typing.clone().unwrap_or_else(|| address.to_string().into())}
                               class={class::FILL}
                               test="midi-config-address"
                               onchange={link.callback(Msg::TypeAddress)}
                           >
                               <button
                                   type="button"
                                   class={classes!(plinth::class::BUTTON, plinth::class::ICON)}
                                   data-test="midi-config-copy"
                                   title={self.l10n.text("control-copy-address")}
                                   onclick={link.callback(|_: MouseEvent| Msg::Copy)}
                               >
                                   <icon name="clipboard-document" />
                               </button>

                               if window_of(address).is_some() {
                                   <button
                                       type="button"
                                       class={classes!(plinth::class::BUTTON, plinth::class::ICON)}
                                       data-test="midi-config-show"
                                       title={self.l10n.text("midi-config-show-hint")}
                                       onclick={link.callback(|_: MouseEvent| Msg::ShowControl)}
                                   >
                                       <icon name="arrow-top-right-on-square" />
                                   </button>
                               }
                           </AddressField>
                       },
                   )}

                   if gone {
                       <span class={class::FORM_MISTAKE} data-test="midi-config-missing">
                           {self.l10n.text("midi-config-missing")}
                       </span>
                   }

                   {form::switched_with_mark(
                       &self.l10n,
                       "midi-config-enabled",
        None,
                       html! {
                           <Switch
                               on={mapping.enabled}
                               test="midi-config-enabled"
                               title={self.l10n.text("midi-enabled-hint")}
                               onchange={link.callback(Msg::SetEnabled)} />
                       },
                       None,
                   )}
                   </>
               }
    }

    /// **Which controller, and which message of it.**
    fn listens(&self, ctx: &Context<Self>, mapping: &api::MidiMapping) -> Html {
        let link = ctx.link();
        let trigger = following(&self.global, mapping);

        let devices = controllers::controllers(&self.global)
            .into_iter()
            .map(|(id, held)| {
                Choice::new(id, AttrValue::from(controllers::label(id, &held)))
                    .key(id.to_string())
                    .glyph(html! { <Swatch color={held.style().color} /> })
            })
            .collect::<Vec<_>>();

        let learning = self.learning(ctx);
        let blocked = (!learning).then(|| listen_blocked(&self.global)).flatten();

        html! {
            <>
            {form::heading(&self.l10n, "midi-config-listens", None)}

            {form::unmarked(
                &self.l10n,
                "midi-config-controller",
                html! {
                    <span class={class::JOINED}>
                        <Select<api::ControllerId>
                            current={mapping.controller}
                            options={devices}
                            prompt={self.l10n.text("midi-config-controller")}
                            test="midi-config-controller"
                            class={class::PORT_FIELD}
                            style={controllers::held(&self.global, mapping.controller).map(|held| AttrValue::from(held.style().port_style().to_string()))}
                            onchange={link.callback(Msg::SetController)} />
                        <Toggle
                            class={classes!(plinth::class::BUTTON, class::MIDI_LEARN)}
                            active={learning}
                            pressed={learning}
                            disabled={blocked.is_some()}
                            test="midi-config-learn"
                            title={self.l10n.text(match (learning, blocked) {
                                (true, _) => "midi-config-learn-waiting-hint",
                                (false, Some(why)) => why,
                                (false, None) => "midi-config-learn-hint",
                            })}
                            onclick={link.callback(|_: MouseEvent| Msg::Learn)}
                        >
                            <icon name={if learning { "x-mark" } else { "signal" }} />
                            <span>{self.l10n.text(match learning {
                                true => "midi-config-learn-waiting",
                                false => "midi-config-learn-press",
                            })}</span>
                        </Toggle>
                    </span>
                },
            )}

            if let Some(mcu) = trigger.mcu() {
                {self.mcu_trigger(ctx, trigger, mcu)}
            } else {
                {self.raw_trigger(ctx, trigger, mapping.controller)}
            }
            </>
        }
    }

    /// **A named control is picked, not typed**, which is the whole difference
    /// MCU makes: the assignment is the protocol's, so there is no channel and
    /// no number to get wrong. There is a block, a control on it, and -- where
    /// the control is one of a run -- which of the run.
    fn mcu_trigger(
        &self,
        ctx: &Context<Self>,
        trigger: api::Trigger,
        mcu: api::McuControl,
    ) -> Html {
        let link = ctx.link();

        let groups = api::McuGroup::ALL
            .into_iter()
            .map(|group| Choice::new(group, self.l10n.text(mcu::group_key(group))))
            .collect::<Vec<_>>();

        let kinds = mcu
            .kind
            .group()
            .kinds()
            .map(|kind| Choice::new(kind, self.l10n.text(mcu::kind_key(kind))))
            .collect::<Vec<_>>();

        let strips = (0..mcu.kind.count())
            .map(|strip| {
                let label = match strip == api::McuControl::MASTER {
                    true => self.l10n.text("midi-mcu-master-strip").into(),
                    false => AttrValue::from((strip + 1).to_string()),
                };

                Choice::new(strip, label)
            })
            .collect::<Vec<_>>();

        let group_field = form::setting(
            &self.l10n,
            "midi-trigger-mcu-group",
            "midi-trigger-mcu-group-hint",
            html! {
                <Select<api::McuGroup>
                    current={mcu.kind.group()}
                    options={groups}
                    prompt={self.l10n.text("midi-trigger-mcu-group")}
                    test="midi-trigger-mcu-group"
                    onchange={link.callback(move |group: api::McuGroup| {
                        let kind = group.kinds().next().unwrap_or(mcu.kind);

                        Msg::SetTrigger(api::Trigger {
                            mcu: Some(mcu::clamped(api::McuControl { kind, ..mcu })),
                            ..trigger
                        })
                    })} />
            },
            None,
        );

        let kind_field = form::setting(
            &self.l10n,
            "midi-trigger-mcu-kind",
            "midi-trigger-mcu-kind-hint",
            html! {
                <Select<api::McuKind>
                    current={mcu.kind}
                    options={kinds}
                    prompt={self.l10n.text("midi-trigger-mcu-kind")}
                    test="midi-trigger-mcu-kind"
                    onchange={link.callback(move |kind| {
                        Msg::SetTrigger(api::Trigger {
                            mcu: Some(mcu::clamped(api::McuControl { kind, ..mcu })),
                            ..trigger
                        })
                    })} />
            },
            None,
        );

        let strip_field = mcu.numbered().then(|| {
            form::unmarked(
                &self.l10n,
                "midi-trigger-mcu-strip",
                html! {
                    <Select<u8>
                        current={mcu.strip}
                        options={strips}
                        prompt={self.l10n.text("midi-trigger-mcu-strip")}
                        test="midi-trigger-mcu-strip"
                        onchange={link.callback(move |strip| {
                            Msg::SetTrigger(api::Trigger {
                                mcu: Some(api::McuControl { strip, ..mcu }),
                                ..trigger
                            })
                        })} />
                },
            )
        });

        html! {
            <>
            {group_field}
            {kind_field}
            {strip_field}
            </>
        }
    }

    /// **What it listens for, by hand.** Learning needs the device in your hands
    /// and a control to arm on; somebody reading a controller's manual, or
    /// fixing a mapping that answers to the wrong thing, has neither.
    fn raw_trigger(
        &self,
        ctx: &Context<Self>,
        trigger: api::Trigger,
        controller: api::ControllerId,
    ) -> Html {
        let link = ctx.link();

        let kind_field = form::setting(
            &self.l10n,
            "midi-config-kind",
            "midi-trigger-note-hint",
            html! {
                <Select<bool>
                    current={trigger.note}
                    options={vec![
                        Choice::new(false, self.l10n.text("midi-trigger-controller")),
                        Choice::new(true, self.l10n.text("midi-trigger-note")),
                    ]}
                    prompt={self.l10n.text("midi-config-kind")}
                    test="midi-trigger-note"
                    onchange={link.callback(move |note: bool| {
                        Msg::SetTrigger(api::Trigger { note, ..trigger })
                    })} />
            },
            None,
        );

        let number = if trigger.note {
            html! {
                <Select<u8>
                    current={trigger.controller.min(127)}
                    options={(0..=127u8)
                        .map(|note| {
                            let choice = Choice::new(
                                note,
                                AttrValue::from(api::note_name(note)),
                            );

                            match self.sounding(controller, note) {
                                true => choice.live(),
                                false => choice,
                            }
                        })
                        .collect::<Vec<_>>()}
                    prompt={self.l10n.text("midi-config-note")}
                    test="midi-trigger-number"
                    onchange={link.callback(move |note: u8| {
                        Msg::SetTrigger(api::Trigger {
                            controller: note,
                            ..trigger
                        })
                    })} />
            }
        } else {
            html! {
                <NumberField<u8>
                    number={
                        Number::new(Some(trigger.controller), 0, 127)
                            .title(self.l10n.text("midi-trigger-number-hint"))
                            .test("midi-trigger-number")
                    }
                    on_commit={link.callback(move |number: u8| {
                        Msg::SetTrigger(api::Trigger {
                            controller: number,
                            ..trigger
                        })
                    })} />
            }
        };

        html! {
            <>
            {kind_field}

            {form::setting_with_mark(
                &self.l10n,
                match trigger.note {
                    true => "midi-config-channel-note",
                    false => "midi-config-channel-number",
                },
                trigger.note.then(|| html! {
                    <Help text={self.l10n.text("midi-trigger-note-number-hint")} />
                }),
                html! {
                    <span class={class::NUMBER_PAIR}>
                        <NumberField<u8>
                            number={
                                Number::new(Some(trigger.channel + 1), 1, 16)
                                    .title(self.l10n.text("midi-trigger-channel-hint"))
                                    .test("midi-trigger-channel")
                            }
                            on_commit={link.callback(move |channel: u8| {
                                Msg::SetTrigger(api::Trigger {
                                    channel: channel.saturating_sub(1),
                                    ..trigger
                                })
                            })} />
                        {number}
                    </span>
                },
                None,
            )}
            </>
        }
    }

    /// **How the number is read.** Learning cannot tell an endless encoder from
    /// a knob with a stop -- both send a controller message, and the difference
    /// is what the numbers *mean* -- so it assumes the commoner one and this is
    /// where that is corrected.
    fn reading(&self, ctx: &Context<Self>, mapping: &api::MidiMapping) -> Html {
        let link = ctx.link();

        let modes = api::MidiMode::ALL
            .into_iter()
            .map(|mode| {
                Choice::new(mode, self.l10n.text(midi_mappings::mode_key(mode)))
                    .hint(self.l10n.text(midi_mappings::mode_hint_key(mode)))
                    .key(mode.short())
            })
            .collect::<Vec<_>>();

        let takeovers = api::Takeover::ALL
            .into_iter()
            .map(|takeover| {
                Choice::new(
                    takeover,
                    self.l10n.text(midi_mappings::takeover_key(takeover)),
                )
                .key(takeover.short())
            })
            .collect::<Vec<_>>();

        let sweeping = mapping.mode.is_absolute();

        let takeover_field = sweeping.then(|| {
            form::setting(
                &self.l10n,
                "midi-takeover",
                "midi-takeover-hint",
                html! {
                    <Select<api::Takeover>
                        current={mapping.takeover}
                        options={takeovers}
                        prompt={self.l10n.text("midi-takeover")}
                        test="midi-takeover"
                        onchange={link.callback(Msg::SetTakeover)} />
                },
                None,
            )
        });

        html! {
            <>
            {form::heading(&self.l10n, "midi-config-reading", None)}

            {form::unmarked(
                &self.l10n,
                "midi-mode",
                html! {
                    <Select<api::MidiMode>
                        current={mapping.mode}
                        options={modes}
                        prompt={self.l10n.text("midi-mode")}
                        test="midi-mode"
                        onchange={link.callback(Msg::SetMode)} />
                },
            )}

            {takeover_field}
            </>
        }
    }

    /// **How much of the control's travel it reaches**, handed to the widget
    /// that draws the band, the ends and the two presses as one control.
    fn range(&self, ctx: &Context<Self>, mapping: &api::MidiMapping) -> Html {
        let link = ctx.link();

        let Some(reading) = mapping.control.read(&self.global, &self.l10n) else {
            return Html::default();
        };

        if reading.max.saturating_sub(reading.min) <= 1 {
            return Html::default();
        }

        html! {
            <MidiRangeField
                min={reading.min}
                max={reading.max}
                range={mapping.range}
                onchange={link.callback(Msg::SetRange)} />
        }
    }

    /// **The one word this window's own command stands under**, in the band its
    /// chrome leaves above the page.
    fn file_item(&self, ctx: &Context<Self>) -> RelatedItem {
        RelatedItem {
            test: "midi-config-file",
            icon: "document",
            tooltip: self.l10n.text("midi-config-file-hint").into(),
            label: Some(self.l10n.text("midi-config-file").into()),
            opens: true,
            node_ref: self.file_anchor.clone(),
            onpress: ctx.link().callback(|_: MouseEvent| Msg::FileMenu(true)),
            ..Default::default()
        }
    }

    /// Forgetting the mapping, which was a full-width danger button across the
    /// bottom of the form and is the same command the other windows keep under
    /// File.
    ///
    /// The band this stands in is drawn by the body, which a mapping that has
    /// been forgotten since the window was opened never reaches: the whole
    /// page is the line saying so instead. That is what keeps this from
    /// offering to forget a mapping twice.
    fn file_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.file_menu {
            return Html::default();
        }

        let link = ctx.link();

        html! {
            <ContextMenu
                icon="document"
                prompt={self.l10n.text("midi-config-file")}
                anchor={self.file_anchor.clone()}
                on_close={link.callback(|()| Msg::FileMenu(false))}
            >
                {MenuRow::new(
                    "midi-config-clear",
                    "trash",
                    self.l10n.text("midi-clear-cost"),
                    self.l10n.text("midi-clear"),
                    link.batch_callback(|_: MouseEvent| {
                        vec![Msg::FileMenu(false), Msg::ArmClear(true)]
                    }),
                ).danger().render()}
            </ContextMenu>
        }
    }

    /// The question the clear row arms, hung from the File button rather than
    /// from the row that armed it: the row goes away with the menu, and a
    /// prompt anchored to it would be left pointing at nothing.
    fn clear_confirm(&self, ctx: &Context<Self>) -> Html {
        if !self.confirm_clear {
            return Html::default();
        }

        let link = ctx.link();

        html! {
            <Confirm
                prompt={self.l10n.text("midi-clear")}
                cost={self.l10n.text("midi-clear-cost")}
                action={self.l10n.text("midi-clear-action")}
                anchor={self.file_anchor.clone()}
                test="midi-config-clear-confirm"
                onconfirm={link.callback(|()| Msg::Clear)}
                oncancel={link.callback(|()| Msg::ArmClear(false))} />
        }
    }
}

/// **What a mapping's control is called**, said the way the control menu heads
/// itself: what it is, then which strip or effect it is on.
pub(crate) fn control_name(
    global: &Global,
    address: ControlAddress,
    reading: &crate::components::control::Reading,
    l10n: &Phrases,
) -> AttrValue {
    let named = named(address, reading, l10n);

    let on = match address {
        ControlAddress::Param { host, plugin, .. } => global
            .plugins()
            .borrow()
            .chain(host)
            .iter()
            .find(|p| p.id == plugin)
            .map(|p| p.title(l10n).to_string()),
        _ => address.strip().map(|_| reading.label.clone()),
    };

    match on {
        Some(on) => AttrValue::from(l10n.msg(
            "control-subject",
            &args([("control", named.name.to_string()), ("strip", on)]),
        )),
        None => named.name,
    }
}

/// The window a control is looked at in, where there is one to open. A crossing
/// is the routing matrix, an effect and its parameters are the effect's own
/// window, and a lane is the track editor.
fn window_of(address: ControlAddress) -> Option<WindowKind> {
    Some(match address {
        ControlAddress::Route { .. } => WindowKind::Routing(Default::default()),
        ControlAddress::Track { .. } => WindowKind::Tracks,
        ControlAddress::Param { host, plugin, .. }
        | ControlAddress::Plugin { host, plugin, .. } => WindowKind::Plugin(host, plugin),
        ControlAddress::Strip { .. } | ControlAddress::Global { .. } => return None,
    })
}
