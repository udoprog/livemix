use api::{
    BusId, ConfigField, ControlTarget, ControllerId, DcaId, DcaTarget, Direction, GlobalId,
    Insertion, Kind, MidiProtocol, NodeId, Polarity, PortId, Style, TrackId, TrackTarget,
};

use sockel::{Align, ClusterProps, Gap, Justify};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlInputElement, InputEvent, MouseEvent};
use yew::prelude::*;

use crate::class;
use crate::components::graph::{self, Endpoints, Linked};
use crate::components::latency;
use crate::components::{
    BarHost, Block, Boundary, Channel, ChannelSelect, Choice, DcaConnect, Dcas, FIRST_VIEW,
    Feeding, Flow, Format, KindSelect, LayoutEditor, MidiFormat, MismatchPolicy, MixView,
    NameColour, Note, Number, NumberField, ProtocolSelect, RelatedItem, RelatedToolbar,
    SampleSource, Select, StripKey, StripLayoutConfig, TapSelect, TapSetSelect, TemplateView,
    Toggle, TrackPlayback, TrackSource, Wired, boundary_widths, capture_offers, channel_name,
    channel_short_name, controllers, form, nodes, player_feed_past_tap, strip, strip_source_name,
};
use crate::ctx::link_ctx;
use crate::error::{Error, ErrorSink, Message, import_message};
use crate::l10n::{Phrases, args};
use crate::state::{self, Change, GlobalSamples, Listener};
use crate::travel::Travel;
use crate::ui::{
    ContextMenu, Help, ManualHelp, MenuRow, OpenWindows, ProblemMark, RoutingAxis, RoutingEnd,
    RoutingFilter, RoutingKind, RoutingSignal, RulesFilter, SizeWatch, WindowKind,
};
use crate::{Global, gain};

/// What a [`Config`] configures. Reused wherever a bus link or a port is
/// referenced, so any view can open the same dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfigTarget {
    Port(PortId),
    BusInput(BusId, PortId),
    Bus(BusId),
    Dca(DcaId),
    Controller(ControllerId),
    Node(NodeId),
    Track(TrackId),
}

impl ConfigTarget {
    /// The word for what this target edits, as a message key.
    pub(crate) fn noun(self) -> &'static str {
        match self {
            ConfigTarget::Port(..) => "config-noun-port",
            ConfigTarget::BusInput(..) => "config-noun-send",
            ConfigTarget::Bus(..) => "config-noun-bus",
            ConfigTarget::Dca(..) => "config-noun-dca",
            ConfigTarget::Controller(..) => "config-noun-controller",
            ConfigTarget::Node(..) => "config-noun-node",
            ConfigTarget::Track(..) => "config-noun-track",
        }
    }

    /// The same target, as the thing a DCA rides, when it is one.
    #[inline]
    fn dca_target(self) -> Option<DcaTarget> {
        match self {
            ConfigTarget::Port(id) => Some(DcaTarget::Port { id }),
            ConfigTarget::Bus(id) => Some(DcaTarget::Bus { id }),
            ConfigTarget::BusInput(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..)
            | ConfigTarget::Track(..) => None,
        }
    }
}

pub(crate) enum Msg {
    Changed,
    /// A chain changed, which redraws the window only for its own strip's
    /// effect delay.
    PluginsChanged(Change<api::ChainHost>),
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
    SetMixView(MixView),
    /// Point the mixer at what feeds or is fed by the strip being edited; see
    /// [`Self::related`].
    ShowFeeding(Feeding),
    SetMeter(Insertion),
    SetMeters(api::MeterTaps),
    SetInsertion(Insertion),
    SetTrim(i32),
    SetOutputGain(i32),
    SetBalance(i32),
    SetPolarity(usize, bool),
    ClearPolarity,
    ToggleMute,
    ToggleSolo,
    ToggleAnalyze,
    ToggleRecord,
    CommitName(String),
    SetKind(Kind),
    SetChannel(api::Channel),
    SetStyle(Style),
    SetMonitor(bool),
    SetOutputDelay(u32),
    SetAutoOutputDelay(bool),
    SetReportLatency(Option<bool>),
    SetDesktop(bool),
    SetDevice(bool),
    SetConnected(bool),
    SetDisconnectable(bool),
    SetAppHold(api::AppHold),
    ToggleMidiEnabled,
    SetProtocol(MidiProtocol),
    SetFeedback(bool),
    SetAdvertise(bool),
    SetWidth(u32),
    SetLayout(StripLayoutConfig),
    SetTemplateView(TemplateView),
    SetFormWidth(f64),
    SetTrackTap(Insertion),
    ResetTrackPlayback,
    SetTrackAudioLayout(api::TrackAudioLayout),
    SetTrackCapture(api::TrackCapture),
    SetTrackFold(api::Fold),
    SetSamples(GlobalSamples),
    Import,
    Imported,
    ImportFailed(AttrValue),
    ImportSucceeded,
    FileMenu(bool),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: ConfigTarget,
    /// The remove command and the confirm it arms, when `target` is something
    /// removable at all. Built by the window manager, which alone knows the
    /// noun, the cost and whether removing it should also close the window --
    /// this only decides where it stands, which is [`Config::file_menu`].
    #[prop_or_default]
    pub(crate) remove: Option<RelatedItem>,
    #[prop_or_default]
    pub(crate) confirm: Option<Html>,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct Config {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _configs: Listener<Change<api::ConfigKey>>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    _tracks: Listener<Change<TrackId>>,
    _clock: Listener<()>,
    _player_feed: Listener<()>,
    _plugins: Listener<Change<api::ChainHost>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    view: MixView,
    _view_handle: Option<ContextHandle<MixView>>,
    templates: TemplateView,
    _templates_handle: Option<ContextHandle<TemplateView>>,
    samples: GlobalSamples,
    _samples_handle: Option<ContextHandle<GlobalSamples>>,
    errors: ErrorSink,
    _errors_handle: Option<ContextHandle<ErrorSink>>,
    root: NodeRef,
    size: SizeWatch,
    narrow: bool,
    import_input: NodeRef,
    import_problem: Option<AttrValue>,
    file_menu: bool,
    file_anchor: NodeRef,
}

impl Component for Config {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _configs = global.on_config(ctx.link().callback(|_| Msg::Changed));
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));
        let _dcas = global.on_dcas(ctx.link().callback(|_| Msg::Changed));
        let _tracks = global.on_tracks(ctx.link().callback(|_| Msg::Changed));
        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));
        let _player_feed = global.on_player_feed(ctx.link().callback(|()| Msg::Changed));
        let _plugins = global.on_plugins(ctx.link().callback(Msg::PluginsChanged));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        let (view, _view_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetMixView));

        let (templates, _templates_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetTemplateView));

        let (samples, _samples_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetSamples));

        let (errors, _errors_handle) = link_ctx::<Self, ErrorSink>(ctx.link(), Callback::noop());

        Self {
            global,
            _global_handle,
            _configs,
            _ports,
            _buses,
            _dcas,
            _tracks,
            _clock,
            _player_feed,
            _plugins,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            view,
            _view_handle,
            templates,
            _templates_handle,
            samples,
            _samples_handle,
            errors,
            _errors_handle,
            root: NodeRef::default(),
            size: SizeWatch::new(),
            narrow: false,
            import_input: NodeRef::default(),
            file_menu: false,
            file_anchor: NodeRef::default(),
            import_problem: None,
        }
    }

    fn changed(&mut self, _: &Context<Self>, _: &Self::Properties) -> bool {
        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.size
            .measure(&self.root, ctx.link().callback(Msg::SetFormWidth));
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.size.disconnect();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::SetMixView(view) => {
                self.view = view;
                false
            }
            Msg::ShowFeeding(feeding) => {
                self.view.set_config(
                    FIRST_VIEW,
                    self.view.config(FIRST_VIEW).with_feeding(feeding),
                );
                false
            }
            Msg::Changed => true,
            Msg::PluginsChanged(change) => match (change, ctx.props().target) {
                (Change::All, ConfigTarget::Port(_)) => true,
                (Change::One(api::ChainHost::Port { id }), ConfigTarget::Port(port_id)) => {
                    id == port_id
                }
                _ => false,
            },
            Msg::SetMeter(meter) => {
                if let ConfigTarget::BusInput(bus_id, from_port) = ctx.props().target {
                    self.global.set_bus_input_meter(bus_id, from_port, meter);
                }

                false
            }
            Msg::SetMeters(meters) => {
                match ctx.props().target {
                    ConfigTarget::Port(port_id) => self.global.set_port_meter(port_id, meters),
                    ConfigTarget::Bus(bus_id) => self.global.set_bus_meter(bus_id, meters),
                    _ => (),
                }

                false
            }
            Msg::SetTrim(knob) => {
                if let ConfigTarget::Port(port_id) = ctx.props().target {
                    self.global.set_port_trim(port_id, gain::trim_to_gain(knob));
                }

                false
            }
            Msg::SetOutputGain(knob) => {
                if let ConfigTarget::Port(port_id) = ctx.props().target {
                    self.global
                        .set_port_output_gain(port_id, gain::trim_to_gain(knob));
                }

                false
            }
            Msg::SetBalance(knob) => {
                let balance = gain::balance_to_value(knob);

                let target = ctx.props().target;
                match target {
                    ConfigTarget::Port(port_id) => {
                        self.global.set_port_balance(port_id, balance);
                    }
                    ConfigTarget::BusInput(bus_id, from_port) => {
                        self.global
                            .set_bus_input_balance(bus_id, from_port, balance);
                    }
                    ConfigTarget::Bus(bus_id) => self.global.set_bus_balance(bus_id, balance),
                    ConfigTarget::Dca(..)
                    | ConfigTarget::Controller(..)
                    | ConfigTarget::Node(..)
                    | ConfigTarget::Track(..) => {}
                }

                false
            }
            Msg::SetPolarity(channel, inverted) => {
                if let ConfigTarget::Port(port_id) = ctx.props().target {
                    self.global.set_port_polarity(port_id, channel, inverted);
                }

                false
            }
            Msg::ClearPolarity => {
                if let ConfigTarget::Port(port_id) = ctx.props().target {
                    self.global.clear_port_polarity(port_id);
                }

                false
            }
            Msg::ToggleMute => {
                if let Some((target, fader)) = self.riding(ctx) {
                    self.global
                        .update_state(target, fader.gain, !fader.mute, fader.solo);
                }

                false
            }
            Msg::ToggleSolo => {
                if let Some((target, fader)) = self.riding(ctx) {
                    self.global
                        .update_state(target, fader.gain, fader.mute, !fader.solo);
                }

                false
            }
            Msg::ToggleAnalyze => {
                let target = ctx.props().target;
                let analyze = !self.analyze(ctx);

                match target {
                    ConfigTarget::Port(port_id) => {
                        self.global.set_port_analyze(port_id, analyze);
                    }
                    ConfigTarget::BusInput(bus_id, from_port) => {
                        self.global
                            .set_bus_input_analyze(bus_id, from_port, analyze);
                    }
                    ConfigTarget::Bus(bus_id) => self.global.set_bus_analyze(bus_id, analyze),
                    ConfigTarget::Dca(..)
                    | ConfigTarget::Controller(..)
                    | ConfigTarget::Node(..)
                    | ConfigTarget::Track(..) => {}
                }

                false
            }
            Msg::ToggleRecord => {
                let record = self.record(ctx);
                let track = match ctx.props().target {
                    ConfigTarget::Port(id) => Some(TrackTarget::Port { id }),
                    ConfigTarget::Bus(id) => Some(TrackTarget::Bus { id }),
                    _ => None,
                };

                if let Some(track) = track {
                    self.global.set_strip_record(track, !record);
                }

                false
            }
            Msg::SetInsertion(insertion) => {
                if let ConfigTarget::BusInput(bus_id, from_port) = ctx.props().target {
                    self.global
                        .set_bus_input_insertion(bus_id, from_port, insertion);
                }

                false
            }
            Msg::CommitName(name) => {
                self.commit_name(ctx, name);
                false
            }
            Msg::SetKind(kind) => {
                self.set_kind(ctx, kind);
                false
            }
            Msg::SetChannel(channel) => {
                self.set_config(
                    ctx,
                    ConfigField::Channel,
                    channel.as_prop_value().into_owned(),
                );
                false
            }
            Msg::SetStyle(style) => {
                if let ConfigTarget::Node(id) = ctx.props().target {
                    nodes::set_color(&self.global, id, style.color);
                    nodes::set_text_color(&self.global, id, style.text_color);
                } else if let ConfigTarget::Controller(id) = ctx.props().target {
                    controllers::set_color(&self.global, id, style.color);
                    controllers::set_text_color(&self.global, id, style.text_color);
                } else {
                    self.set_config(ctx, ConfigField::Color, style.color.to_string());
                    self.set_config(ctx, ConfigField::TextColor, style.text_color.to_string());
                }

                false
            }
            Msg::SetMonitor(monitor) => {
                if let ConfigTarget::Port(port_id) = ctx.props().target {
                    self.global.set_port_monitor(port_id, monitor);
                }

                false
            }
            Msg::SetAutoOutputDelay(enabled) => {
                self.set_config_value(ctx, ConfigField::AutoOutputDelay, api::Value::from(enabled));
                false
            }
            Msg::SetOutputDelay(output_delay) => {
                if let ConfigTarget::Port(port_id) = ctx.props().target {
                    self.global.set_port_output_delay(port_id, output_delay);
                }

                false
            }
            Msg::SetReportLatency(report_latency) => {
                if let ConfigTarget::Port(port_id) = ctx.props().target {
                    self.global.set_port_report_latency(port_id, report_latency);
                }

                false
            }
            Msg::SetDesktop(desktop) => {
                self.set_config_value(ctx, ConfigField::Desktop, api::Value::from(desktop));
                false
            }
            Msg::SetDevice(device) => {
                self.set_config_value(ctx, ConfigField::Device, api::Value::from(device));
                false
            }
            Msg::SetConnected(connected) => {
                self.set_config_value(ctx, ConfigField::Connected, api::Value::from(connected));
                false
            }
            Msg::SetDisconnectable(disconnectable) => {
                self.set_config_value(
                    ctx,
                    ConfigField::Disconnectable,
                    api::Value::from(disconnectable),
                );
                false
            }
            Msg::SetAppHold(hold) => {
                self.set_config_value(ctx, ConfigField::AppHold, hold.to_value());
                false
            }
            Msg::SetWidth(width) => {
                let width = api::clamp_strip_units(width);
                self.set_config_value(ctx, ConfigField::Width, api::Value::i64(i64::from(width)));
                false
            }
            Msg::SetLayout(layout) => {
                if let Some(value) = layout.encode() {
                    self.set_config_value(ctx, ConfigField::StripLayout, value);
                }

                false
            }
            Msg::SetTemplateView(templates) => {
                self.templates = templates;
                true
            }
            Msg::SetSamples(samples) => {
                self.samples = samples;
                true
            }
            Msg::SetFormWidth(width) => {
                let narrow = width < form::NARROW_BELOW;

                if self.narrow == narrow {
                    return false;
                }

                self.narrow = narrow;
                true
            }
            Msg::SetTrackTap(insertion) => {
                let ConfigTarget::Track(track_id) = ctx.props().target else {
                    return false;
                };

                let Some((target, channels)) = self
                    .global
                    .tracks()
                    .borrow()
                    .get(&track_id)
                    .map(|t| (t.target, t.channels))
                else {
                    return false;
                };

                self.global
                    .set_track_tap(track_id, target, insertion, channels);
                false
            }
            Msg::SetTrackAudioLayout(layout) => {
                if let ConfigTarget::Track(track_id) = ctx.props().target {
                    self.global.set_track_config(
                        track_id,
                        ConfigField::AudioLayout.key(),
                        api::Value::i64(layout.to_stored()),
                    );
                }
                false
            }
            Msg::ResetTrackPlayback => {
                if let ConfigTarget::Track(track_id) = ctx.props().target {
                    self.global.set_track_feed(track_id, None);
                    self.global.set_track_config(
                        track_id,
                        ConfigField::PlaybackInsertion.key(),
                        api::Value::i64(Insertion::Unknown.to_stored()),
                    );
                }
                false
            }
            Msg::SetTrackFold(fold) => {
                if let ConfigTarget::Track(track_id) = ctx.props().target {
                    self.global.set_track_fold(track_id, fold);
                }
                false
            }
            Msg::SetTrackCapture(capture) => {
                if let ConfigTarget::Track(track_id) = ctx.props().target {
                    self.global.set_track_capture(track_id, capture);
                }
                false
            }
            Msg::Import => {
                if matches!(ctx.props().target, ConfigTarget::Track(_))
                    && let Some(input) = self.import_input.cast::<HtmlInputElement>()
                {
                    input.set_value("");
                    input.click();
                }
                false
            }
            Msg::Imported => {
                let ConfigTarget::Track(track_id) = ctx.props().target else {
                    return false;
                };

                let Some(input) = self.import_input.cast::<HtmlInputElement>() else {
                    return false;
                };

                let Some(file) = input.files().and_then(|files| files.get(0)) else {
                    return false;
                };

                let at = self.global.transport().borrow().transport.position;

                self.import(ctx, track_id, at, &file);
                false
            }
            Msg::ImportFailed(problem) => {
                set_import_problem(&mut self.import_problem, Some(problem));
                true
            }
            Msg::ImportSucceeded => {
                set_import_problem(&mut self.import_problem, None);
                true
            }
            Msg::FileMenu(open) => {
                self.file_menu = open;
                true
            }
            Msg::ToggleMidiEnabled => {
                if let Some(midi_enabled) = self.identity(ctx).and_then(|id| id.midi_enabled) {
                    self.set_config_value(
                        ctx,
                        ConfigField::MidiEnabled,
                        api::Value::from(!midi_enabled),
                    );
                }

                false
            }
            Msg::SetProtocol(protocol) => {
                if let ConfigTarget::Controller(id) = ctx.props().target {
                    controllers::set_protocol(&self.global, id, protocol);
                }

                false
            }
            Msg::SetFeedback(feedback) => {
                if let ConfigTarget::Controller(id) = ctx.props().target {
                    controllers::set_feedback(&self.global, id, feedback);
                }

                false
            }
            Msg::SetAdvertise(advertise) => {
                if let ConfigTarget::Controller(id) = ctx.props().target {
                    controllers::set_advertise(&self.global, id, advertise);
                }

                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let Current {
            meter,
            meters,
            insertion,
            trim,
            output_gain,
            balance,
            polarity,
            fader,
            analyze,
            record,
            usable,
        } = self.current(ctx);

        let on_meter = ctx.link().callback(Msg::SetMeter);

        let trim_field = trim.map(|trim| {
            let on_trim = ctx.link().callback(Msg::SetTrim);
            let mark = html! { <Help text={self.l10n.text("config-trim-hint")} /> };

            form::setting_with_mark(
                &self.l10n,
                "config-trim",
                Some(mark),
                trim_control(&self.l10n, trim, "config-trim-range", on_trim),
                None,
            )
        });

        let output_gain_field = output_gain.map(|output_gain| {
            let on_output_gain = ctx.link().callback(Msg::SetOutputGain);
            let mark = html! { <Help text={self.l10n.text("config-output-gain-hint")} /> };

            form::setting_with_mark(
                &self.l10n,
                "config-output-gain",
                Some(mark),
                trim_control(
                    &self.l10n,
                    output_gain,
                    "config-output-gain-range",
                    on_output_gain,
                ),
                None,
            )
        });

        let balance_field = balance.map(|balance| {
            let on_balance = ctx.link().callback(Msg::SetBalance);
            let mark = html! { <Help text={self.l10n.text("strip-balance")} /> };

            form::setting_with_mark(
                &self.l10n,
                "config-balance",
                Some(mark),
                balance_control(&self.l10n, gain::balance_from_value(balance), on_balance),
                None,
            )
        });

        let polarity_field = polarity.map(|(channels, polarity)| {
            let rows = (0..channels)
                .map(|channel| {
                    let inverted = polarity.inverted(channel);
                    let name = channel_name(channels, channel, &self.l10n);
                    let short = channel_short_name(channels, channel, &self.l10n);
                    let title = self
                        .l10n
                        .msg("control-polarity", &args([("channel", &*name)]));

                    html! {
                        <Toggle
                            active={inverted}
                            pressed={inverted}
                            test={format!("config-polarity-{channel}")}
                            title={title}
                            onclick={ctx
                                .link()
                                .callback(move |_: MouseEvent| Msg::SetPolarity(channel, !inverted))}
                        >
                            <icon name={if inverted {
                                "minus-circle"
                            } else {
                                "ellipsis-horizontal-circle"
                            }} />
                            <span>{short}</span>
                        </Toggle>
                    }
                })
                .collect::<Vec<_>>();

            self.setting(
                "config-polarity",
                self.l10n.text("control-polarity-hint").into(),
                html! {
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::JOINED, class::JOINED_TOGGLES)}>{for rows}</div>
                },
                ctx.link().callback(|()| Msg::ClearPolarity),
            )
        });

        let switch_buttons = fader.as_ref().map(|(_, fader)| {
            let mute = Block::new(class::MUTE, "config-mute", self.l10n.text("strip-mute"))
                .named()
                .body(html! { { self.l10n.text("strip-mute-label") } })
                .pressed(fader.mute)
                .onclick(ctx.link().callback(|_: MouseEvent| Msg::ToggleMute));

            let solo = Block::new(class::SOLO, "config-solo", self.l10n.text("strip-solo"))
                .named()
                .body(html! { { self.l10n.text("strip-solo-label") } })
                .pressed(fader.solo)
                .onclick(ctx.link().callback(|_: MouseEvent| Msg::ToggleSolo));

            [mute, solo]
        });

        let record_button = record.map(|record| {
            Block::new(
                class::RECORD,
                "config-record",
                self.l10n.text("strip-record"),
            )
            .named()
            .icon("record-circle")
            .pressed(record)
            .onclick(ctx.link().callback(|_: MouseEvent| Msg::ToggleRecord))
        });

        let transport_buttons = (switch_buttons.is_some() || record_button.is_some()).then(|| {
            let blocks = switch_buttons.into_iter().flatten().chain(record_button);

            html! {
                <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::FORM_WIDE)} data-test="config-transport-buttons">
                    <block-row class={classes!(class::SEGMENTED, class::STRIP_PRESS_ROW)} data-test="config-transport-switches">
                        {for blocks.map(Block::render)}
                    </block-row>
                </div>
            }
        });

        let analyze_field = analyze.map(|analyze| {
            let onclick = ctx.link().callback(move |_: MouseEvent| Msg::ToggleAnalyze);

            self.setting(
                "config-analyze",
                self.l10n.text("strip-analyze").into(),
                html! {
                    <Toggle
                        active={analyze}
                        pressed={analyze}
                        test="config-analyze"
                        title={self.l10n.text("config-analyze")}
                        {onclick}
                    >
                        <icon
                            name={if analyze { "chart-bar" } else { "no-symbol" }}
                            aria-hidden="true"
                        />
                    </Toggle>
                },
                ctx.link().callback(|()| Msg::ToggleAnalyze),
            )
        });

        let insertion_field = insertion.map(|insertion| {
            let onchange = ctx.link().callback(Msg::SetInsertion);
            let hint = self.l10n.text("config-insertion-hint");

            self.setting(
                "config-insertion",
                hint.into(),
                html! {
                    <TapSelect
                        current={insertion}
                        prompt={self.l10n.text("config-insertion")}
                        test="config-insertion"
                        disabled={!usable}
                        {onchange} />
                },
                ctx.link()
                    .callback(|()| Msg::SetInsertion(Insertion::PostFaderEffects)),
            )
        });

        let meter_field = if let Some(meters) = meters {
            Some(
                self.setting(
                    "config-meter",
                    self.l10n.text("config-meter-hint-effects").into(),
                    html! {
                        <TapSetSelect
                            current={meters}
                            prompt={self.l10n.text("config-meter")}
                            test="config-meter"
                            disabled={!usable}
                            onchange={ctx.link().callback(Msg::SetMeters)} />
                    },
                    ctx.link()
                        .callback(|()| Msg::SetMeters(api::MeterTaps::DEFAULT)),
                ),
            )
        } else {
            meter.map(|meter| {
                self.setting(
                    "config-meter",
                    self.l10n.text("config-meter-hint").into(),
                    html! {
                        <TapSelect
                            current={meter}
                            effects=false
                            prompt={self.l10n.text("config-meter")}
                            test="config-meter"
                            disabled={!usable}
                            onchange={on_meter.clone()} />
                    },
                    ctx.link()
                        .callback(|()| Msg::SetMeter(Insertion::PostFaderEffects)),
                )
            })
        };

        let signal_fields = (meter_field.is_some()
            || trim_field.is_some()
            || output_gain_field.is_some()
            || balance_field.is_some()
            || polarity_field.is_some()
            || analyze_field.is_some()
            || insertion_field.is_some())
        .then(|| {
            html! {
                <>
                    {form::heading(&self.l10n, "config-signal-title", None)}

                    {meter_field}
                    {trim_field}
                    {output_gain_field}
                    {balance_field}
                    {polarity_field}
                    {analyze_field}
                    {insertion_field}
                </>
            }
        });

        let identity = self.identity(ctx);

        let identity_fields = identity.clone().map(|id| {
            let name = id.name;

            let published = match ctx.props().target {
                ConfigTarget::Node(id) => nodes::held(&self.global, id).map(|held| held.node),
                ConfigTarget::Track(id) => self
                    .global
                    .tracks()
                    .borrow()
                    .get(&id)
                    .map(|track| strip_source_name(&self.global, &self.l10n, track.target)),
                _ => None,
            };

            let noun = self.l10n.text(id.noun);
            let hint = self
                .l10n
                .msg("config-name-hint", &args([("noun", noun.as_ref())]));
            let hint = match ctx.props().target {
                ConfigTarget::Node(..) => Some("config-node-name-hint"),
                ConfigTarget::Track(..) => Some("config-track-name-hint"),
                _ => None,
            }
            .filter(|_| published.is_some())
            .map(|key| format!("{hint} {}", self.l10n.text(key)))
            .unwrap_or_else(|| hint.to_string());
            let name_hint = Some(html! { <Help text={AttrValue::from(hint)} /> });

            let oncommit = ctx.link().callback(Msg::CommitName);

            let onkind = ctx.link().callback(Msg::SetKind);

            let layout_field = id.kind.map(|kind| {
                let layout_hint = match id.noun {
                    "config-noun-port" => "config-layout-hint-port",
                    _ => "config-layout-hint-bus",
                };

                form::setting(
                    &self.l10n,
                    "config-layout",
                    layout_hint,
                    html! { <KindSelect value={kind} onchange={onkind} allow_none=true /> },
                    None,
                )
            });

            let channel_field = id
                .port
                .filter(|_| id.kind.is_some_and(|kind| kind.channels() == 1))
                .map(|port| {
                    let onchannel = ctx.link().callback(Msg::SetChannel);

                    form::setting(
                        &self.l10n,
                        "config-channel",
                        "config-channel-hint",
                        html! {
                            <div class={ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Stretch, ..Default::default() }.classes()}>
                                <ChannelSelect class={sockel::class::BUTTON} value={port.channel} onchange={onchannel} />
                            </div>
                        },
                        None,
                    )
                });

            let monitor_field = id
                .port
                .filter(|port| matches!(port.direction, Direction::Output))
                .map(|port| {
                    let monitor = port.monitor;
                    let onclick = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::SetMonitor(!monitor));

                    self.setting(
                        "config-monitor",
                        self.l10n.text("config-monitor-hint").into(),
                        html! {
                            <Toggle
                                active={monitor}
                                pressed={monitor}
                                test="config-monitor"
                                {onclick}
                            >
                                <icon
                                    name={if monitor { "speaker-wave" } else { "speaker-x-mark" }}
                                />
                                <span>{self.l10n.text(if monitor { "config-monitor-on" } else { "config-monitor-off" })}</span>
                            </Toggle>
                        },
                        ctx.link().callback(|()| Msg::SetMonitor(false)),
                    )
                });

            let output = id
                .port
                .filter(|port| matches!(port.direction, Direction::Output));

            let delay_field = output.map(|port| {
                self.setting(
                    "config-output-delay",
                    self.l10n.text("config-output-delay-hint").into(),
                    html! {
                        <NumberField<u32>
                            number={
                                Number::new(Some(port.output_delay), 0, api::MAX_OUTPUT_DELAY_MS)
                                    .title(self.l10n.text("config-output-delay"))
                                    .unit(self.l10n.text("unit-ms"))
                                    .test("config-output-delay")
                            }
                            on_commit={ctx.link().callback(Msg::SetOutputDelay)}
                        />
                    },
                    ctx.link().callback(|()| Msg::SetOutputDelay(0)),
                )
            });

            let auto_delay_field = output.map(|port| {
                self.switched("config-auto-output-delay", self.l10n.text("latency-auto-delay-hint").into(),
                    html! { <sockel::Switch on={port.auto_output_delay} testid="config-auto-output-delay"
                        on_change={ctx.link().callback(Msg::SetAutoOutputDelay)} /> },
                    ctx.link().callback(|()| Msg::SetAutoOutputDelay(false)))
            });

            let latency_field = output.map(|port| {
                let follow = if self.compensates_latency() {
                    "config-report-latency-follow-on"
                } else {
                    "config-report-latency-follow-off"
                };

                self.setting(
                    "config-report-latency",
                    self.l10n.text("config-report-latency-hint").into(),
                    html! {
                        <Select<Option<bool>>
                            current={port.report_latency}
                            options={vec![
                                Choice::new(None, self.l10n.text(follow)).key("follow"),
                                Choice::new(Some(true), self.l10n.text("config-report-latency-on")).key("on"),
                                Choice::new(Some(false), self.l10n.text("config-report-latency-off")).key("off"),
                            ]}
                            prompt={self.l10n.text("config-report-latency")}
                            test="config-report-latency"
                            onchange={ctx.link().callback(Msg::SetReportLatency)} />
                    },
                    ctx.link().callback(|()| Msg::SetReportLatency(None)),
                )
            });

            let latency_readings = self.latency_readings(ctx);

            let midi_enabled = id.midi_enabled.map(|enabled| {
                form::setting(
                    &self.l10n,
                    "config-midi-enabled",
                    "config-midi-enabled-hint",
                    html! {
                        <Toggle
                            active={enabled}
                            pressed={enabled}
                            test="config-midi-enabled"
                            onclick={ctx.link().callback(|_: MouseEvent| Msg::ToggleMidiEnabled)}
                        >
                            <icon name="musical-note" />
                            <span>{self.l10n.text(if enabled {
                                "config-midi-enabled-on"
                            } else {
                                "config-midi-enabled-off"
                            })}</span>
                        </Toggle>
                    },
                    None,
                )
            });
            let onstyle = ctx.link().callback(Msg::SetStyle);


            let audio_fields = (layout_field.is_some()
                || channel_field.is_some()
                || monitor_field.is_some()
                || delay_field.is_some()
                || latency_field.is_some()
                || latency_readings.is_some())
            .then(|| {
                html! {
                    <>
                        {layout_field}
                        {channel_field}
                        {monitor_field}
                        {delay_field}
                        {auto_delay_field}
                        {latency_field}
                        {latency_readings}
                    </>
                }
            });

            let midi_fields = midi_enabled.map(|midi_enabled| {
                html! {
                    <>
                        {midi_enabled}
                    </>
                }
            });

            let carries_fields = (audio_fields.is_some() || midi_fields.is_some()).then(|| {
                html! {
                    <>
                        {form::heading_with_test(&self.l10n, "config-carries", "config-carries", None)}
                        {audio_fields}
                        {midi_fields}
                    </>
                }
            });

            html! {
                <>
                    {form::setting_with_mark(
                        &self.l10n,
                        "config-name",
                        name_hint,
                        html! {
                            <NameColour
                                key={format!("{:?}", ctx.props().target)}
                                test="config-name"
                                value={name}
                                placeholder={published.clone()}
                                onchange={oncommit}
                                onreset={published.is_some().then(|| ctx.link().callback(|()| Msg::CommitName(String::new())))}
                                reset_title={self.l10n.text("config-name-reset")}
                                style={id.style}
                                onstyle={onstyle}
                                colour_title={self.l10n.msg("config-colour-title", &args([("noun", noun.as_ref())]))} />
                        },
                        None,
                    )}

                    {carries_fields}
                </>
            }
        });

        let controller_fields = self.controller(ctx).map(|(controller, held)| {
            let protocol = self.setting(
                "config-protocol",
                self.l10n.text("config-protocol-hint").into(),
                html! {
                    <ProtocolSelect
                        value={held.protocol}
                        test="config-protocol"
                        onchange={ctx.link().callback(Msg::SetProtocol)} />
                },
                ctx.link()
                    .callback(|()| Msg::SetProtocol(MidiProtocol::default())),
            );

            let feedback = held.feedback;

            let feedback_field = self.switched(
                "config-feedback",
                self.l10n.text("config-feedback-hint").into(),
                html! {
                    <sockel::Switch
                        on={feedback}
                        testid="config-feedback"
                        on_change={ctx.link().callback(Msg::SetFeedback)}
                    />
                },
                ctx.link().callback(|()| Msg::SetFeedback(false)),
            );

            let advertise = held.advertise;

            let advertise_field = self.switched(
                "config-advertise",
                self.l10n.text("config-advertise-hint").into(),
                html! {
                    <sockel::Switch
                        on={advertise}
                        testid="config-advertise"
                        on_change={ctx.link().callback(Msg::SetAdvertise)}
                    />
                },
                ctx.link().callback(|()| Msg::SetAdvertise(false)),
            );

            let ports = self.global.ports().borrow();

            let side = |direction: Direction| {
                let id = controllers::side(&self.global, controller, direction)?;
                let port = ports.get(&id)?;

                let joined = self.joined_to(id, direction, port.endpoint_count());

                Some((id, joined, port.style))
            };

            let port_row = |label: &str,
                            hint: &str,
                            port: Option<(PortId, Vec<String>, Style)>,
                            test: &'static str,
                            ghost: &'static str,
                            wire: Option<Callback<MouseEvent>>| {
                let joined = port
                    .as_ref()
                    .map(|(_, joined, _)| joined)
                    .filter(|joined| !joined.is_empty())
                    .map(|joined| joined.join(", "));

                let control = html! {
                    if let (Some((id, _, style)), Some(name)) = (port, joined) {
                        <Channel
                            class={class::DATA_PORT}
                            {style}
                            source={SampleSource::Port(id)}
                            title={name.clone()}
                            data_test={test}
                        >{name}</Channel>
                    } else if let Some(wire) = wire {
                        <button
                            type="button"
                            class={class::ENTITY_GHOST}
                            data-test={ghost}
                            title={self.l10n.text(hint)}
                            onclick={wire}
                        >
                            <icon name="plus" />
                        </button>
                    } else {
                        <span class={class::DATA_VALUE} data-test={test}>
                            {self.l10n.text("config-controller-no-port")}
                        </span>
                    }
                };

                form::setting(&self.l10n, label, hint, control, None)
            };

            let wire = |direction: Direction| {
                let id = controllers::side(&self.global, controller, direction)?;
                let open_windows = self.open_windows.clone();

                Some(Callback::from(move |_: MouseEvent| {
                    let axis = match direction {
                        Direction::Input => RoutingAxis::To,
                        Direction::Output => RoutingAxis::From,
                    };

                    open_windows.show_routing(RoutingFilter::wiring(
                        axis,
                        RoutingEnd::port(id),
                        RoutingKind::Control(direction),
                        &[RoutingKind::Devices],
                        Some(RoutingSignal::Midi),
                    ));
                }))
            };

            let ports_field = html! {
                <>
                    {form::heading(&self.l10n, "config-controller-connections", None)}

                    {port_row(
                        "config-controller-control",
                        "config-controller-control-hint",
                        side(Direction::Input),
                        "config-controller-control",
                        "config-controller-add-control",
                        wire(Direction::Input),
                    )}
                    {feedback.then(|| port_row(
                        "config-controller-feedback",
                        "config-controller-feedback-hint",
                        side(Direction::Output),
                        "config-controller-feedback",
                        "config-controller-add-feedback",
                        wire(Direction::Output),
                    ))}
                </>
            };

            html! {
                <>
                    {form::heading(&self.l10n, "config-controller-title", None)}
                    {protocol}
                    {feedback_field}
                    {advertise_field}
                    {ports_field}
                </>
            }
        });

        let track_heading = matches!(ctx.props().target, ConfigTarget::Track(_))
            .then(|| form::heading(&self.l10n, "config-track-title", None));

        let track_point_fields = if let ConfigTarget::Track(track_id) = ctx.props().target {
            self.global.tracks().borrow().get(&track_id).cloned()
        } else {
            None
        }
        .map(|track| {
            let audio_layout = self.setting(
                "config-track-audio-layout",
                self.l10n.text("config-track-audio-layout-hint").into(),
                html! {
                    <Select<api::TrackAudioLayout>
                        current={track.audio_layout}
                        options={vec![
                            Choice::new(api::TrackAudioLayout::None, self.l10n.text("kind-none")).key("none"),
                            Choice::new(api::TrackAudioLayout::Mono, self.l10n.text("kind-mono")).key("mono"),
                            Choice::new(api::TrackAudioLayout::Stereo, self.l10n.text("kind-stereo")).key("stereo"),
                        ]}
                        prompt={self.l10n.text("config-track-audio-layout")}
                        test="config-track-audio-layout"
                        onchange={ctx.link().callback(Msg::SetTrackAudioLayout)} />
                },
                ctx.link().callback(|()| Msg::SetTrackAudioLayout(api::TrackAudioLayout::MISSING)),
            );

            let tap_hint = self
                .l10n
                .text(if player_feed_past_tap(&self.global, &track) {
                    "track-recording-deaf-hint"
                } else {
                    "track-recording-hint"
                });

            let tap = self.setting(
                "track-recording-source",
                tap_hint.into(),
                html! { <TrackSource track_id={track.id} target_test="config-track-source" point_test="config-track-tap" /> },
                ctx.link()
                    .callback(|()| Msg::SetTrackTap(Insertion::Unknown)),
            );

            let playback = self.setting(
                "track-playback-destination",
                self.l10n.text("track-playback-hint").into(),
                html! { <TrackPlayback track_id={track.id} target_test="config-track-feed" point_test="config-track-feed-point" /> },
                ctx.link().callback(|()| Msg::ResetTrackPlayback),
            );

            let mismatch = |boundary| boundary_widths(&self.global, &track, boundary).map(|(from, to)| html! {
                <MismatchPolicy {boundary} {from} {to} fold={track.fold} form=true onchange={ctx.link().callback(Msg::SetTrackFold)} />
            });
            html! {
                <>
                    {audio_layout}
                    {tap}
                    {mismatch(Boundary::Tap)}
                    {playback}
                    {mismatch(Boundary::Feed)}
                </>
            }
        });

        let track_capture_field = if let ConfigTarget::Track(track_id) = ctx.props().target {
            self.global.tracks().borrow().get(&track_id).cloned()
        } else {
            None
        }
        .map(|track| {
            let (audio, notes) = capture_offers(&self.global, &track);
            let taking = track.capture.on(audio, notes);

            let toggle = |choice: api::TrackCapture| {
                let (title, label, glyph, offered) = match choice {
                    api::TrackCapture::Both => (
                        "tracks-capture-both",
                        "tracks-capture-both-label",
                        "rectangle-stack",
                        audio && notes,
                    ),
                    api::TrackCapture::Audio => (
                        "tracks-capture-audio",
                        "tracks-capture-audio-label",
                        "speaker-wave",
                        audio,
                    ),
                    api::TrackCapture::Notes => (
                        "tracks-capture-notes",
                        "tracks-capture-notes-label",
                        "musical-note",
                        notes,
                    ),
                };

                let active = taking == (choice.audio(), choice.notes());

                html! {
                    <Toggle
                        active={active}
                        pressed={active}
                        disabled={!offered}
                        test="config-track-capture"
                        title={self.l10n.text(title)}
                        onclick={ctx.link().callback(move |_: MouseEvent| Msg::SetTrackCapture(choice))}
                    >
                        <icon name={glyph} />
                        <span>{self.l10n.text(label)}</span>
                    </Toggle>
                }
            };

            self.setting(
                "config-track-capture",
                self.l10n.text("config-track-capture-hint").into(),
                html! { <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::CHOICE_TRACK)}>{for api::TrackCapture::ALL.map(toggle)}</div> },
                ctx.link()
                    .callback(|()| Msg::SetTrackCapture(api::TrackCapture::Both)),
            )
        });

        let track_format_fields = if let ConfigTarget::Track(track_id) = ctx.props().target {
            self.global.tracks().borrow().get(&track_id).cloned()
        } else {
            None
        }
        .map(|track| {
            let channels = usize::from(track.audio_layout.channels());
            let (audio, notes) = capture_offers(&self.global, &track);
            let (audio, notes) = track.capture.on(audio, notes);
            let rate = self.samples.samples().borrow().sample_rate();

            let audio_reading = (audio && channels != 0).then(|| {
                form::reading(
                    &self.l10n,
                    "tracks-capture-audio-label",
                    html! {
                        <Format
                            {rate}
                            channels={channels.min(usize::from(u8::MAX)) as u8}
                            format={api::SampleFormat::Float32}
                            track=true
                            test="config-track-format-audio" />
                    },
                )
            });

            let midi_reading = notes.then(|| {
                form::reading(
                    &self.l10n,
                    "tracks-capture-notes-label",
                    html! { <MidiFormat {rate} track=true test="config-track-format-midi" /> },
                )
            });

            html! {
                <>
                    {audio_reading}
                    {midi_reading}
                </>
            }
        });

        let desktop_field = self.desktop(ctx).map(|desktop| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetDesktop(!desktop));

            self.setting(
                "config-desktop",
                self.l10n.text("config-desktop-hint").into(),
                html! {
                    <Toggle
                        active={desktop}
                        pressed={desktop}
                        test="config-desktop"
                        {onclick}
                    >
                        <icon name={if desktop { "computer-desktop" } else { "no-symbol" }} />
                        <span>{self.l10n.text(if desktop { "config-desktop-on" } else { "config-desktop-off" })}</span>
                    </Toggle>
                },
                ctx.link().callback(|()| Msg::SetDesktop(false)),
            )
        });

        let backend = self.global.clock().borrow().backend;

        let publishes_devices = backend
            .map(api::AudioBackendKind::capabilities)
            .is_none_or(|can| can.publishes_devices);

        let device_field = self.device(ctx).map(|device| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetDevice(!device));

            let hint = if publishes_devices {
                self.l10n.text("config-device-hint").into()
            } else {
                let backend = backend
                    .map(|kind| self.l10n.text(kind.title()).to_string())
                    .unwrap_or_default();

                AttrValue::from(
                    self.l10n
                        .msg("config-device-unsupported-hint", &args([("backend", backend)])),
                )
            };

            form::setting_with_mark(
                &self.l10n,
                "config-device",
                Some(html! { <ManualHelp text={hint} page="audio-system" /> }),
                html! {
                    <Toggle
                        active={device}
                        pressed={device}
                        disabled={!publishes_devices}
                        test="config-device"
                        {onclick}
                    >
                        <icon name={if device { "microphone" } else { "no-symbol" }} />
                        <span>{self.l10n.text(if device { "config-device-on" } else { "config-device-off" })}</span>
                    </Toggle>
                },
                Some(ctx.link().callback(|()| Msg::SetDevice(false))),
            )
        });

        let switch = self.connection_switch(ctx);

        let disconnectable_field = switch.map(|(disconnectable, _)| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetDisconnectable(!disconnectable));

            form::setting_with_mark(
                &self.l10n,
                "config-disconnectable",
                Some(html! {
                    <ManualHelp
                        text={self.l10n.text("config-disconnectable-hint")}
                        page="port-matching"
                    />
                }),
                html! {
                    <Toggle
                        active={disconnectable}
                        pressed={disconnectable}
                        test="config-disconnectable"
                        {onclick}
                    >
                        <icon name={if disconnectable { "link-slash" } else { "no-symbol" }} />
                        <span>{self.l10n.text(if disconnectable {
                            "config-disconnectable-on"
                        } else {
                            "config-disconnectable-off"
                        })}</span>
                    </Toggle>
                },
                Some(ctx.link().callback(|()| Msg::SetDisconnectable(false))),
            )
        });

        let connected_field =
            switch
                .filter(|&(disconnectable, _)| disconnectable)
                .map(|(_, connected)| {
                    let onclick = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::SetConnected(!connected));

                    self.setting(
                        "strip-connected",
                        self.l10n
                            .text(if connected {
                                "strip-connected-hint"
                            } else {
                                "strip-disconnected-hint"
                            })
                            .into(),
                        html! {
                            <Toggle
                                active={connected}
                                pressed={connected}
                                test="config-connected"
                                {onclick}
                            >
                                <icon name={if connected { "link" } else { "link-slash" }} />
                                <span>{self.l10n.text(if connected {
                                    "strip-connected"
                                } else {
                                    "strip-disconnected"
                                })}</span>
                            </Toggle>
                        },
                        ctx.link().callback(|()| Msg::SetConnected(true)),
                    )
                });

        let app_hold_field = self.app_hold(ctx).map(|hold| {
            let choice = |hold: api::AppHold, key: &'static str| {
                Choice::new(hold, self.l10n.text(key)).key(hold.as_str())
            };

            self.setting(
                "config-app-hold",
                self.l10n.text("config-app-hold-hint").into(),
                html! {
                    <Select<api::AppHold>
                        current={hold}
                        options={vec![
                            choice(api::AppHold::Suggest, "config-app-hold-suggest"),
                            choice(api::AppHold::Enforce, "config-app-hold-enforce"),
                            choice(api::AppHold::LinkDirectly, "config-app-hold-link"),
                        ]}
                        prompt={self.l10n.text("config-app-hold")}
                        test="config-app-hold"
                        onchange={ctx.link().callback(Msg::SetAppHold)} />
                },
                ctx.link()
                    .callback(|()| Msg::SetAppHold(api::AppHold::Suggest)),
            )
        });

        let external_fields = (desktop_field.is_some() || device_field.is_some()).then(|| {
            html! {
                <>
                    {form::heading(&self.l10n, "config-external-title", None)}

                    {desktop_field}
                    {device_field}
                    {disconnectable_field}
                    {app_hold_field}
                </>
            }
        });

        let width_field = self.width(ctx).map(|width| {
            self.setting(
                "config-width",
                self.l10n.text("config-width-hint").into(),
                html! {
                    <NumberField<u32>
                        number={
                            Number::new(Some(width), api::STRIP_UNITS_MIN, api::STRIP_UNITS_MAX)
                                .title(self.l10n.text("config-width"))
                                .unit(self.l10n.text("unit-units"))
                                .test("config-width")
                        }
                        on_commit={ctx.link().callback(Msg::SetWidth)}
                    />
                },
                ctx.link().callback(|()| Msg::SetWidth(api::STRIP_UNITS)),
            )
        });

        let layout_fields = self.layout(ctx).map(|layout| {
            let options = Some(Choice::new(None, self.l10n.text("config-layout-own")).key("own"))
                .into_iter()
                .chain(self.templates.templates().ids().into_iter().map(|id| {
                    Choice::new(Some(id), self.templates.name_of(id, &self.l10n))
                        .key(id.to_string())
                }))
                .collect::<Vec<_>>();

            let source = {
                let chosen = layout.clone();
                let cleared = layout.clone();

                self.setting(
                    "config-layout-source",
                    self.l10n.text("config-layout-source-hint").into(),
                    html! {
                        <Select<Option<api::StripTemplateId>>
                            current={layout.template()}
                            {options}
                            prompt={self.l10n.text("config-layout-source")}
                            menu_headed=false
                            test="config-layout-source"
                            onchange={ctx.link().callback(move |template| {
                                Msg::SetLayout(chosen.with_template(template))
                            })}
                        />
                    },
                    ctx.link()
                        .callback(move |()| Msg::SetLayout(cleared.with_template(None))),
                )
            };

            let editor = layout.template().is_none().then(|| {
                let held = layout.clone();

                html! {
                    <LayoutEditor
                        test="config-layout"
                        layout={layout.custom().clone()}
                        onchange={ctx.link().callback(move |rows| {
                            Msg::SetLayout(held.with_custom(rows))
                        })}
                    />
                }
            });

            html! {
                <>
                    {source}
                    {editor}
                </>
            }
        });

        let dcas_field = ctx.props().target.dca_target().map(|target| {
            html! {
                <>
                    {form::heading(&self.l10n, "config-dcas", Some(html! {
                        <Help text={self.l10n.text("config-dcas-hint")} />
                    }))}

                    <Dcas {target} />
                </>
            }
        });

        let connect_field = matches!(ctx.props().target, ConfigTarget::Dca(_)).then(|| {
            let ConfigTarget::Dca(dca_id) = ctx.props().target else {
                return Html::default();
            };

            form::setting(
                &self.l10n,
                "config-dca-connect",
                "config-dca-connect-hint",
                html! { <DcaConnect {dca_id} /> },
                None,
            )
        });

        let mut related = Vec::from_iter(self.file_item(ctx));
        related.extend(self.related(ctx));

        html! {
            <div ref={self.root.clone()} class={form::class(self.narrow)}>
                <input
                    ref={self.import_input.clone()}
                    type="file"
                    class={class::OFFSCREEN}
                    accept="audio/wav,audio/x-wav,.wav,audio/flac,.flac,.lmid"
                    data-test="import-file"
                    onchange={ctx.link().callback(|_: Event| Msg::Imported)}
                />
                <RelatedToolbar
                    label={self.l10n.text("config-related-label")}
                    host={ctx.props().menus.clone()}
                    items={related}
                />
                {self.file_menu(ctx)}
                {ctx.props().confirm.clone()}
                {connected_field}
                {transport_buttons}
                {identity_fields}
                {controller_fields}
                {track_heading}
                {track_point_fields}
                {track_capture_field}
                {track_format_fields}
                {self.import_problem.as_ref().map(|message| html! {
                    <ProblemMark message={message.clone()} test="config-import-problem" />
                })}
                {signal_fields}
                {external_fields}
                {connect_field}
                {dcas_field}

                if width_field.is_some() {
                    {form::heading(&self.l10n, "config-strip-title", None)}
                    <Note
                        text={self.l10n.text("config-strip-hint")}
                        detail={self.l10n.text("config-strip-hint-detail")}
                    />
                }

                {width_field}
                {layout_fields}
            </div>
        }
    }
}

fn set_import_problem(slot: &mut Option<AttrValue>, problem: Option<AttrValue>) -> bool {
    if *slot == problem {
        false
    } else {
        *slot = problem;
        true
    }
}

/// What a target *is*, as opposed to how it is metered: the fields the ports and
/// buses pages used to own, which now live in this dialog.
#[derive(Clone, PartialEq)]
struct Identity {
    name: String,
    kind: Option<Kind>,
    /// Whether the target takes messages, for the targets that answer the
    /// question at all. A port and a bus both do; a DCA, a controller and a
    /// graph node have no endpoints of their own to enable.
    midi_enabled: Option<bool>,
    style: Style,
    port: Option<PortIdentity>,
    noun: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
struct PortIdentity {
    channel: api::Channel,
    direction: Direction,
    monitor: bool,
    output_delay: u32,
    report_latency: Option<bool>,
    auto_output_delay: bool,
}

impl Config {
    /// The target's identity as the model currently holds it.
    /// **What one of this desk's ports is joined to out in the machine.**
    fn joined_to(&self, port: PortId, direction: Direction, channels: usize) -> Vec<String> {
        let graph_ports = self.global.graph_ports().borrow();
        let graph_nodes = self.global.graph_nodes().borrow();
        let links = self.global.graph_links().borrow();
        let foreign = self.global.foreign_links().borrow();

        let mut out = Vec::new();

        for (id, node) in graph_nodes.iter() {
            let endpoints = graph::endpoints(
                &graph_ports,
                &graph_nodes,
                Endpoints::Node { id: *id },
                direction,
            );

            if endpoints.is_empty() {
                continue;
            }

            let linked = graph::cell_over(
                &graph_ports,
                &links,
                &foreign,
                &endpoints,
                port,
                None,
                channels,
            );

            if matches!(linked, Linked::Open) {
                continue;
            }

            let published = node.name().unwrap_or_default();
            out.push(nodes::label(&self.global, published, &node.label()));
        }

        out
    }

    fn identity(&self, ctx: &Context<Self>) -> Option<Identity> {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();
                let p = ports.get(&port_id)?;

                Some(Identity {
                    name: p.name.clone(),
                    kind: Some(p.kind),
                    midi_enabled: Some(p.midi_enabled),
                    style: p.style,
                    port: Some(PortIdentity {
                        channel: p.channel,
                        direction: p.direction,
                        monitor: p.monitor,
                        output_delay: p.output_delay,
                        report_latency: p.report_latency,
                        auto_output_delay: p.auto_output_delay,
                    }),
                    noun: "config-noun-port",
                })
            }
            ConfigTarget::Bus(bus_id) => {
                let buses = self.global.buses().borrow();
                let b = buses.get(&bus_id)?;

                Some(Identity {
                    name: b.name.clone(),
                    kind: Some(b.kind),
                    midi_enabled: Some(b.midi_enabled),
                    style: b.style,
                    port: None,
                    noun: "config-noun-bus",
                })
            }
            ConfigTarget::Dca(dca_id) => {
                let dcas = self.global.dcas().borrow();
                let d = dcas.get(&dca_id)?;

                Some(Identity {
                    name: d.name.clone(),
                    kind: None,
                    midi_enabled: None,
                    style: d.style,
                    port: None,
                    noun: "config-noun-dca",
                })
            }
            ConfigTarget::Controller(id) => {
                let held = controllers::held(&self.global, id)?;

                Some(Identity {
                    name: held.name.clone().unwrap_or_default(),
                    kind: None,
                    midi_enabled: None,
                    style: held.style(),
                    port: None,
                    noun: "config-noun-controller",
                })
            }
            ConfigTarget::Node(id) => {
                let held = nodes::held(&self.global, id)?;

                Some(Identity {
                    name: held.name.clone().unwrap_or_default(),
                    kind: None,
                    midi_enabled: None,
                    style: held.style(),
                    port: None,
                    noun: "config-noun-node",
                })
            }
            ConfigTarget::Track(id) => {
                let tracks = self.global.tracks().borrow();
                let t = tracks.get(&id)?;

                Some(Identity {
                    name: t.name.clone(),
                    kind: None,
                    midi_enabled: None,
                    style: t.style,
                    port: None,
                    noun: "config-noun-track",
                })
            }
            ConfigTarget::BusInput(..) => None,
        }
    }

    /// What a controller is that a strip is not: how it is read, whether it is
    /// told, and whether another machine may listen.
    fn controller(&self, ctx: &Context<Self>) -> Option<(ControllerId, api::Controller)> {
        let ConfigTarget::Controller(id) = ctx.props().target else {
            return None;
        };

        Some((id, controllers::held(&self.global, id)?))
    }

    /// **The run of squares at the top of the window**, one per window most
    /// nearly about the thing being edited: the same destinations the strip's
    /// own context menu offers, standing here where the settings are read.
    ///
    /// The squares say what the thing being edited is, not what this window is:
    /// a bus's window offers a mixer of what it receives and one of where it
    /// sends, a DCA's offers a mixer of its assignments, and a controller's
    /// offers its wiring. A square stands only where the thing actually has the
    /// related thing - an output port is not offered a watch, a bus is not
    /// offered rules - so no square on the row can press into nothing.
    /// Whether the thing being edited is one audio can be imported into. Only
    /// a track holds takes, and [`Msg::Import`] checks the same thing again
    /// before it reaches for the file input.
    fn imports(&self, ctx: &Context<Self>) -> bool {
        matches!(ctx.props().target, ConfigTarget::Track(_))
    }

    /// **Where a prompt opened from the File menu stands.**
    ///
    /// The window manager hands its remove item a node of its own to hang the
    /// confirmation from, and that node has to be the File button rather than
    /// the row inside the menu: the row goes away with the menu it was pressed
    /// in, and a prompt anchored to it would be left pointing at nothing.
    /// Where nothing removable is being edited there is no confirmation
    /// either, and the page's own node does.
    fn file_anchor(&self, ctx: &Context<Self>) -> NodeRef {
        match &ctx.props().remove {
            Some(remove) => remove.node_ref.clone(),
            None => self.file_anchor.clone(),
        }
    }

    /// **The one word the window's own commands stand under**, in the band its
    /// chrome leaves above the page.
    ///
    /// Importing audio and removing the thing being edited are both about the
    /// whole subject of the window, not about a field of it, and they used to
    /// read as whatever they happened to stand beside: remove as a danger
    /// square on the run of destinations, import as an ordinary form field two
    /// thirds of the way down the body.
    ///
    /// Withheld entirely where neither is offered, so a window that edits
    /// something it cannot remove and cannot import into does not grow an
    /// empty menu.
    fn file_item(&self, ctx: &Context<Self>) -> Option<RelatedItem> {
        // The hint names the rows the menu actually holds, rather than every
        // row the menu can ever hold: only a track imports, so on everything
        // else the removal stands alone and the button says what that one row
        // says. Taking the row's own words rather than a noun of its own is
        // what keeps the two from drifting apart.
        let tooltip = match (self.imports(ctx), ctx.props().remove.as_ref()) {
            (true, _) => self.l10n.text("config-file-import-remove-hint").into(),
            (false, Some(remove)) => remove.tooltip.clone(),
            (false, None) => return None,
        };

        Some(RelatedItem {
            test: "config-file",
            icon: "document",
            tooltip,
            label: Some(self.l10n.text("config-file").into()),
            opens: true,
            node_ref: self.file_anchor(ctx),
            onpress: ctx.link().callback(|_: MouseEvent| Msg::FileMenu(true)),
            ..Default::default()
        })
    }

    /// **What the window can do to its subject as a whole.**
    ///
    /// Remove keeps everything the square it replaces carried: the noun in its
    /// hint, the dimming while the track is recording, and the arming that
    /// only puts the question up. The row emits the window manager's own press
    /// and then closes this menu, so the confirmation arms exactly as it did
    /// and finds the File button still standing.
    fn file_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.file_menu {
            return Html::default();
        }

        let link = ctx.link();

        let import = self.imports(ctx).then(|| {
            html! {
                <menu-group>
                    {MenuRow::new(
                        "config-track-import",
                        "arrow-up-tray",
                        self.l10n.text("tracks-import"),
                        self.l10n.text("config-track-import"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::Import]
                        }),
                    ).render()}
                </menu-group>
            }
        });

        let remove = ctx.props().remove.as_ref().map(|remove| {
            let onpress = remove.onpress.clone();

            let row = MenuRow::new(
                remove.test,
                remove.icon,
                remove.tooltip.clone(),
                self.l10n.text("config-remove"),
                link.callback(move |e: MouseEvent| {
                    onpress.emit(e);
                    Msg::FileMenu(false)
                }),
            )
            .disabled(remove.disabled);

            let row = if remove.danger { row.danger() } else { row };

            html! { <menu-group>{row.render()}</menu-group> }
        });

        let split = import.is_some().then(|| html! { <separator /> });

        html! {
            <ContextMenu
                icon="document"
                prompt={self.l10n.text("config-file")}
                anchor={self.file_anchor(ctx)}
                on_close={link.callback(|()| Msg::FileMenu(false))}
            >
                {import}
                {split}
                {remove}
            </ContextMenu>
        }
    }

    /// `Identity::noun` is a message key, so the tooltips below resolve it to a
    /// word before passing it as `$noun`. A key handed straight to `msg` is
    /// printed verbatim and no key-coverage audit can see it: the key is asked
    /// for and defined, just consumed as data rather than as text.
    fn related(&self, ctx: &Context<Self>) -> Vec<RelatedItem> {
        let noun = self.l10n.text(
            self.identity(ctx)
                .map(|id| id.noun)
                .unwrap_or("config-noun-port"),
        );

        let show_feeding = |key: StripKey, flow: Flow| {
            ctx.link()
                .callback(move |_: MouseEvent| Msg::ShowFeeding(Feeding::Routes(key, flow)))
        };

        let routing = |filter: RoutingFilter, test: &'static str, hint: &'static str| {
            let open_windows = self.open_windows.clone();

            RelatedItem {
                test,
                icon: WindowKind::Routing(filter).icon(),
                tooltip: self.l10n.msg(hint, &args([("noun", noun.as_ref())])).into(),
                onpress: Callback::from(move |_: MouseEvent| {
                    open_windows.show(WindowKind::Routing(filter));
                }),
                ..Default::default()
            }
        };

        // The noun is whose payload the press opens, which is not always the
        // noun of this window: a send window stands a square for the send
        // rather than for either end of it.
        let raw_hint = |opens: &str| -> AttrValue {
            let opens = self.l10n.text(opens);

            self.l10n
                .msg("config-related-raw-hint", &args([("noun", opens.as_ref())]))
                .into()
        };

        // The window's own stored row is the last square everywhere, so it
        // keeps the plain name and the raw window's own glyph. A window
        // standing a second one -- a controller, which is heard on a port with
        // a row of its own -- gives that one a name, a glyph and a sentence of
        // its own, because two squares alike but for a word mid-hover are two
        // presses a reader cannot choose between.
        let raw = |target: api::RawTarget, test: &'static str, tooltip: AttrValue| {
            let open_windows = self.open_windows.clone();
            let window = WindowKind::Raw(target);

            RelatedItem {
                test,
                icon: window.icon(),
                tooltip,
                onpress: Callback::from(move |_: MouseEvent| open_windows.show(window)),
                ..Default::default()
            }
        };

        let watch = |watching: api::MidiWatchTarget| {
            let global = self.global.clone();
            let open_windows = self.open_windows.clone();
            let watched = self
                .global
                .configs()
                .borrow()
                .get(&api::MidiWatch::key(watching))
                .and_then(api::MidiWatch::decode)
                .is_some();

            RelatedItem {
                test: "config-related-watch",
                icon: WindowKind::MidiMonitor(None).icon(),
                tooltip: self.l10n.text(strip::watch_hint(watching)).into(),
                onpress: Callback::from(move |_: MouseEvent| {
                    let key = api::MidiWatch::key(watching);

                    if watched {
                        global.remove_config(key, api::MidiWatch::SCOPE);
                    } else if let Some(payload) = api::MidiWatch.encode() {
                        global.set_config(key, payload, api::MidiWatch::SCOPE);
                        open_windows.show(WindowKind::MidiMonitor(None));
                    }
                }),
                ..Default::default()
            }
        };

        let feeds = |key: StripKey, flow: Flow, test, hint| RelatedItem {
            test,
            icon: "adjustments-vertical",
            tooltip: self.l10n.text(hint).into(),
            onpress: show_feeding(key, flow),
            ..Default::default()
        };

        // The noun is the one the button OPENS, not the one this window is
        // about: a send's two edit squares stand side by side and are told
        // apart only by which thing each names.
        let edit = |target: ConfigTarget, opens: &str, test, icon| {
            let open_windows = self.open_windows.clone();
            let opens = self.l10n.text(opens);

            RelatedItem {
                test,
                icon,
                tooltip: self
                    .l10n
                    .msg(
                        "config-related-edit-hint",
                        &args([("noun", opens.as_ref())]),
                    )
                    .into(),
                onpress: Callback::from(move |_: MouseEvent| open_windows.edit(target)),
                ..Default::default()
            }
        };

        let rules = |filter: RulesFilter| {
            let open_windows = self.open_windows.clone();
            let window = WindowKind::Rules(filter);

            RelatedItem {
                test: "config-related-rules",
                icon: window.icon(),
                tooltip: self
                    .l10n
                    .msg(
                        "config-related-rules-hint",
                        &args([("noun", noun.as_ref())]),
                    )
                    .into(),
                onpress: Callback::from(move |_: MouseEvent| open_windows.show(window)),
                ..Default::default()
            }
        };

        let inspect = |id: GlobalId| {
            let open_windows = self.open_windows.clone();

            RelatedItem {
                test: "config-related-inspect",
                icon: WindowKind::Inspector.icon(),
                tooltip: self.l10n.text("window-inspector-open").into(),
                onpress: Callback::from(move |_: MouseEvent| open_windows.inspect(id)),
                ..Default::default()
            }
        };

        // Only a controller window stands this, so it says controller. The
        // watch toggle above shares its sentence with the strip menu, which
        // names a channel or a bus; see `strip::watch_hint`.
        let monitor = |subject: api::MidiSubject| {
            let open_windows = self.open_windows.clone();
            let window = WindowKind::MidiMonitor(Some(subject));

            RelatedItem {
                test: "config-related-monitor",
                icon: window.icon(),
                tooltip: self.l10n.text("config-related-monitor-hint").into(),
                onpress: Callback::from(move |_: MouseEvent| open_windows.show(window)),
                ..Default::default()
            }
        };

        match ctx.props().target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();
                let Some(port) = ports.get(&port_id) else {
                    return Vec::new();
                };

                let direction = port.direction;
                let capabilities = port.capabilities();
                let wired = Wired::Port(direction, port_id);
                let key = StripKey::Port(direction, port_id);

                let mut items = Vec::new();

                // An input is fed by whatever routes into it; an output is
                // asked where it sends. This is the same one-flow answer the
                // strip's own mixers group gives.
                if direction == Direction::Input {
                    items.push(feeds(
                        key,
                        Flow::Receives,
                        "config-related-feeds",
                        "config-related-feeds-hint",
                    ));
                } else {
                    items.push(feeds(
                        key,
                        Flow::Sends,
                        "config-related-sends",
                        "config-related-sends-hint",
                    ));
                }

                items.push(routing(
                    wired.matrix(RoutingAxis::To, capabilities),
                    "config-routes-in",
                    "config-routes-in-hint",
                ));
                items.push(routing(
                    wired.matrix(RoutingAxis::From, capabilities),
                    "config-routes-out",
                    "config-routes-out-hint",
                ));

                // Rules are per input port; see [`StripTarget::rules`].
                if direction == Direction::Input {
                    items.push(rules(RulesFilter::port(port_id)));
                }

                if direction == Direction::Input && port.midi_enabled {
                    items.push(watch(api::MidiWatchTarget::Port { id: port_id }));
                }

                items.push(raw(
                    api::RawTarget::Port { id: port_id },
                    "config-related-raw",
                    raw_hint("config-noun-port"),
                ));

                items
            }
            ConfigTarget::Bus(bus_id) => {
                let buses = self.global.buses().borrow();
                let Some(bus) = buses.get(&bus_id) else {
                    return Vec::new();
                };

                let capabilities = bus.capabilities();
                let wired = Wired::Bus(bus_id);
                let key = StripKey::Bus(bus_id);

                let mut items = vec![
                    feeds(
                        key,
                        Flow::Receives,
                        "config-related-feeds",
                        "config-related-feeds-hint",
                    ),
                    feeds(
                        key,
                        Flow::Sends,
                        "config-related-sends",
                        "config-related-sends-hint",
                    ),
                    routing(
                        wired.matrix(RoutingAxis::To, capabilities),
                        "config-routes-in",
                        "config-routes-in-hint",
                    ),
                    routing(
                        wired.matrix(RoutingAxis::From, capabilities),
                        "config-routes-out",
                        "config-routes-out-hint",
                    ),
                ];

                // A bus is offered the watch on what reaches it, not on its
                // MIDI flag; see [`StripTarget::watchable`].
                if bus.carries.events {
                    items.push(watch(api::MidiWatchTarget::Bus { id: bus_id }));
                }

                items.push(raw(
                    api::RawTarget::Bus { id: bus_id },
                    "config-related-raw",
                    raw_hint("config-noun-bus"),
                ));

                items
            }
            ConfigTarget::BusInput(bus_id, port_id) => {
                let mut items = vec![
                    edit(
                        ConfigTarget::Bus(bus_id),
                        "config-noun-bus",
                        "config-related-bus",
                        "rectangle-stack",
                    ),
                    edit(
                        ConfigTarget::Port(port_id),
                        "config-noun-port",
                        "config-related-source",
                        "arrow-right-end-on-rectangle",
                    ),
                    feeds(
                        StripKey::Port(Direction::Input, port_id),
                        Flow::Receives,
                        "config-related-feeds",
                        "config-related-feeds-hint",
                    ),
                ];

                let watchable = {
                    let ports = self.global.ports().borrow();

                    ports
                        .get(&port_id)
                        .is_some_and(|port| port.direction == Direction::Input && port.midi_enabled)
                };

                if watchable {
                    items.push(watch(api::MidiWatchTarget::Port { id: port_id }));
                }

                items.push(raw(
                    api::RawTarget::Send {
                        bus: bus_id,
                        port: port_id,
                    },
                    "config-related-raw",
                    raw_hint("config-noun-send"),
                ));

                items
            }
            ConfigTarget::Dca(dca_id) => vec![RelatedItem {
                test: "config-related-feeds",
                icon: "adjustments-vertical",
                tooltip: self.l10n.text("strip-connect-show").into(),
                onpress: ctx
                    .link()
                    .callback(move |_: MouseEvent| Msg::ShowFeeding(Feeding::Dca(dca_id))),
                ..Default::default()
            }],
            ConfigTarget::Controller(id) => {
                let mut items = Vec::new();

                for (direction, test, hint) in [
                    (
                        Direction::Input,
                        "config-related-wiring-in",
                        "config-routes-in-hint",
                    ),
                    (
                        Direction::Output,
                        "config-related-wiring-out",
                        "config-routes-out-hint",
                    ),
                ] {
                    if let Some(port) = controllers::side(&self.global, id, direction) {
                        let axis = match direction {
                            Direction::Input => RoutingAxis::To,
                            Direction::Output => RoutingAxis::From,
                        };

                        items.push(routing(
                            RoutingFilter::wiring(
                                axis,
                                RoutingEnd::port(port),
                                RoutingKind::Control(direction),
                                &[RoutingKind::Devices],
                                Some(RoutingSignal::Midi),
                            ),
                            test,
                            hint,
                        ));
                    }
                }

                let mappings = {
                    let open_windows = self.open_windows.clone();
                    let window = WindowKind::Midi(Some(id));

                    RelatedItem {
                        test: "config-related-mappings",
                        icon: window.icon(),
                        tooltip: self.l10n.text("config-related-mappings-hint").into(),
                        onpress: Callback::from(move |_: MouseEvent| open_windows.show(window)),
                        ..Default::default()
                    }
                };

                items.push(mappings);
                items.push(monitor(api::MidiSubject::Controller { id }));

                // Two stored rows are reachable from here and they are
                // different rows: the port's holds what the desk knows about
                // the socket, the controller's holds what the controller is.
                // The port's stands only where there is a port to stand for.
                //
                // It wears a list rather than the raw window's own store,
                // which is a judgement made by looking: two stores side by
                // side read as one square twice over however different they
                // are drawn. A list is what the window it opens actually
                // shows. The port glyph the controllers window uses was the
                // other candidate and is worse than ambiguous -- there it
                // wires the control device, so the same glyph would promise a
                // different press.
                if let Some(port) = controllers::side(&self.global, id, Direction::Input) {
                    let mut heard_on = raw(
                        api::RawTarget::Port { id: port },
                        "config-related-raw-port",
                        self.l10n.text("config-related-raw-port-hint").into(),
                    );

                    heard_on.icon = "queue-list";
                    items.push(heard_on);
                }

                items.push(raw(
                    api::RawTarget::Controller { id },
                    "config-related-raw",
                    raw_hint("config-noun-controller"),
                ));

                items
            }
            ConfigTarget::Node(node_id) => {
                let Some(held) = nodes::held(&self.global, node_id) else {
                    return Vec::new();
                };

                // The device is named, not identified: the graph publishes it
                // under its `node.name`, which is what [`nodes::held`] keeps.
                let graphs = self.global.graph_nodes().borrow();
                let Some(node) = graphs
                    .values()
                    .find(|node| node.name() == Some(held.node.as_str()))
                else {
                    return Vec::new();
                };
                let id = node.id;

                vec![rules(RulesFilter::Device(id)), inspect(id)]
            }
            ConfigTarget::Track(..) => Vec::new(),
        }
    }

    /// One named field, put back to its default by a double-click anywhere in
    /// it.
    fn setting(&self, label: &str, hint: AttrValue, control: Html, reset: Callback<()>) -> Html {
        form::setting_with_mark(
            &self.l10n,
            label,
            Some(html! { <Help text={hint} /> }),
            control,
            Some(reset),
        )
    }

    /// [`Self::setting`] for an on/off [`sockel::Switch`].
    fn switched(&self, label: &str, hint: AttrValue, control: Html, reset: Callback<()>) -> Html {
        form::switched_with_mark(
            &self.l10n,
            label,
            Some(html! { <Help text={hint} /> }),
            control,
            Some(reset),
        )
    }

    /// What the graph reports of a port's latency: for an output, what its
    /// devices report and what apps playing through it are told; for an input,
    /// what apps playing into it are told.
    fn latency_readings(&self, ctx: &Context<Self>) -> Option<Html> {
        let ConfigTarget::Port(port_id) = ctx.props().target else {
            return None;
        };

        let port = self
            .global
            .ports()
            .borrow()
            .get(&port_id)
            .map(latency::Strip::of)?;
        let told = latency::told_text(&self.global, &self.l10n, &port);

        let device = matches!(port.direction(), Direction::Output).then(|| {
            form::reading(
                &self.l10n,
                "config-latency-device",
                html! {
                    <span class={class::FORM_VALUE} data-test="config-latency-device">
                        {latency::device_text(&self.global, &self.l10n, port_id)}
                    </span>
                },
            )
        });

        let effects = latency::effects_text(&self.global, &self.l10n, port_id).map(|effects| {
            form::reading(
                &self.l10n,
                "config-latency-effects",
                html! {
                    <span class={class::FORM_VALUE} data-test="config-latency-effects">{effects}</span>
                },
            )
        });

        Some(html! {
            <>
                {device}
                {form::reading(
                    &self.l10n,
                    "config-latency-told",
                    html! {
                        <span class={class::FORM_VALUE} data-test="config-latency-told">{told}</span>
                    },
                )}
                {effects}
            </>
        })
    }

    /// Whether the desk hands its outputs' latency back, which is what an
    /// output that follows it does.
    fn compensates_latency(&self) -> bool {
        self.global
            .configs()
            .borrow()
            .get(&api::GraphConfig::KEY)
            .and_then(api::GraphConfig::decode)
            .unwrap_or_default()
            .compensates_latency()
    }

    /// Whether the desktop offers this strip in its volume panel.
    fn desktop(&self, ctx: &Context<Self>) -> Option<bool> {
        match ctx.props().target {
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.desktop),
            ConfigTarget::Bus(id) => Some(self.global.buses().borrow().get(&id)?.desktop),
            ConfigTarget::Dca(id) => Some(self.global.dcas().borrow().get(&id)?.desktop),
            ConfigTarget::BusInput(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..)
            | ConfigTarget::Track(..) => None,
        }
    }

    /// Whether this port offers to be disconnected, and whether it is
    /// connected. A bus or DCA has nothing to disconnect.
    fn connection_switch(&self, ctx: &Context<Self>) -> Option<(bool, bool)> {
        match ctx.props().target {
            ConfigTarget::Port(id) => {
                let ports = self.global.ports().borrow();
                let port = ports.get(&id)?;
                Some((port.disconnectable, port.connected))
            }
            _ => None,
        }
    }

    /// How firmly this port holds the apps its rules match.
    fn app_hold(&self, ctx: &Context<Self>) -> Option<api::AppHold> {
        match ctx.props().target {
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.app_hold),
            ConfigTarget::Bus(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::BusInput(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..)
            | ConfigTarget::Track(..) => None,
        }
    }

    /// Whether this port stands in the graph as a node of its own.
    fn device(&self, ctx: &Context<Self>) -> Option<bool> {
        match ctx.props().target {
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.device),
            ConfigTarget::Bus(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::BusInput(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..)
            | ConfigTarget::Track(..) => None,
        }
    }

    /// How wide this strip stands, in units.
    fn width(&self, ctx: &Context<Self>) -> Option<u32> {
        match ctx.props().target {
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.width),
            ConfigTarget::Bus(id) => Some(self.global.buses().borrow().get(&id)?.width),
            ConfigTarget::Dca(id) => Some(self.global.dcas().borrow().get(&id)?.width),
            ConfigTarget::BusInput(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..)
            | ConfigTarget::Track(..) => None,
        }
    }

    /// What this strip is built out of: the template it borrows, or the rows it
    /// says itself. A strip that has never said reads the arrangement livemix
    /// ships, which is what the editor then opens on.
    fn layout(&self, ctx: &Context<Self>) -> Option<StripLayoutConfig> {
        let stored = match ctx.props().target {
            ConfigTarget::Port(id) => self.global.ports().borrow().get(&id)?.layout.clone(),
            ConfigTarget::Bus(id) => self.global.buses().borrow().get(&id)?.layout.clone(),
            ConfigTarget::Dca(id) => self.global.dcas().borrow().get(&id)?.layout.clone(),
            ConfigTarget::BusInput(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..)
            | ConfigTarget::Track(..) => {
                return None;
            }
        };

        Some(stored.unwrap_or_default())
    }

    /// Store one configuration value against the target.
    fn set_config(&mut self, ctx: &Context<Self>, field: ConfigField, value: String) {
        self.set_config_value(ctx, field, api::Value::from(value));
    }

    /// The same, for a setting that is not text: `desktop` is a toggle, stored
    /// as the integer every other toggle in a keyed table is.
    fn set_config_value(&mut self, ctx: &Context<Self>, field: ConfigField, value: api::Value) {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => self.global.set_port_config(port_id, field.key(), value),
            ConfigTarget::Bus(bus_id) => self.global.set_bus_config(bus_id, field.key(), value),
            ConfigTarget::Dca(dca_id) => self.global.set_dca_config(dca_id, field.key(), value),
            ConfigTarget::Track(track_id) => {
                self.global.set_track_config(track_id, field.key(), value)
            }
            ConfigTarget::Node(..) => (),
            ConfigTarget::BusInput(..) | ConfigTarget::Controller(..) => (),
        }
    }

    /// Commit what the name field was left holding.
    fn commit_name(&mut self, ctx: &Context<Self>, name: String) {
        if let ConfigTarget::Node(id) = ctx.props().target {
            nodes::set_name(&self.global, id, &name);
            return;
        }

        if let ConfigTarget::Controller(id) = ctx.props().target {
            controllers::set_name(&self.global, id, controllers::trimmed(name));
            return;
        }

        self.set_config(ctx, ConfigField::Name, name);
    }

    /// Set the target's channel layout, which is a column rather than a
    /// configuration value.
    fn set_kind(&mut self, ctx: &Context<Self>, kind: Kind) {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => self.global.set_port_kind(port_id, kind),
            ConfigTarget::Bus(bus_id) => self.global.set_bus_kind(bus_id, kind),
            ConfigTarget::BusInput(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..)
            | ConfigTarget::Track(..) => (),
        }
    }

    /// Send a file to the server, to become a take on `track_id` at `at`.
    fn import(&self, ctx: &Context<Self>, track_id: TrackId, at: u64, file: &web_sys::File) {
        let request = match web_sys::XmlHttpRequest::new() {
            Ok(request) => request,
            Err(error) => {
                self.errors
                    .emit(Error::new(Message::Importing, format!("{error:?}")));
                ctx.link().send_message(Msg::ImportFailed(
                    self.l10n.text("err-import-failed").into(),
                ));
                return;
            }
        };

        let url = format!(
            "/tracks/import?track={track_id}&at={at}&name={}",
            js_sys::encode_uri_component(&file.name()),
        );

        if let Err(error) = request.open_with_async("POST", &url, true) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
            ctx.link().send_message(Msg::ImportFailed(
                self.l10n.text("err-import-failed").into(),
            ));
            return;
        }

        let link = ctx.link().clone();
        let l10n = self.l10n.clone();
        let errors = self.errors.clone();
        let watching = request.clone();

        let onload = Closure::<dyn FnMut()>::new(move || {
            if !(200..300).contains(&watching.status().unwrap_or(0)) {
                let reason = import_message(watching.status().unwrap_or(0));
                errors.emit(Error::bare(reason));
                link.send_message(Msg::ImportFailed(l10n.text(reason.key()).into()));
            } else {
                link.send_message(Msg::ImportSucceeded);
            }
        });

        request.set_onload(Some(onload.as_ref().unchecked_ref()));

        onload.forget();

        if let Err(error) = request.send_with_opt_blob(Some(file)) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
            ctx.link().send_message(Msg::ImportFailed(
                self.l10n.text("err-import-failed").into(),
            ));
        }
    }
}

/// The settings the dialog shows for whatever it was opened on.
///
/// `usable` is the same answer a strip greys on: whether the channel is set up
/// to carry anything at all. It greys the tap points rather than removing them,
/// because a channel that carries nothing is one being set up and there has to
/// be somewhere to have set the tap from. The strip's own menu greys the same
/// picker on the same reading, and this dialog is the second door to it.
struct Current {
    meter: Option<Insertion>,
    meters: Option<api::MeterTaps>,
    insertion: Option<Insertion>,
    trim: Option<f32>,
    /// An output port's gain on the way to its device, where this is one.
    output_gain: Option<f32>,
    /// The balance this strip is set to, where it is stereo.
    balance: Option<f32>,
    /// The channels a polarity switch stands for, and how each sits now.
    polarity: Option<(usize, Polarity)>,
    /// The fader this strip rides, and the target it is asked through.
    fader: Option<(ControlTarget, state::Fader)>,
    /// The analyzer switch, where the strip carries one.
    analyze: Option<bool>,
    /// The record-arm switch, where the strip can be armed.
    record: Option<bool>,
    usable: bool,
}

impl Config {
    /// Look up the target's current settings.
    fn current(&self, ctx: &Context<Self>) -> Current {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();

                let Some(p) = ports.get(&port_id) else {
                    return Current {
                        meter: None,
                        meters: Some(api::MeterTaps::DEFAULT),
                        insertion: None,
                        trim: None,
                        output_gain: None,
                        balance: None,
                        polarity: None,
                        fader: None,
                        analyze: None,
                        record: None,
                        usable: true,
                    };
                };

                let usable = !p.capabilities().is_empty();
                let channels = p.kind.channels();
                let direction = p.direction;

                Current {
                    meter: None,
                    meters: Some(p.meter),
                    insertion: None,
                    trim: matches!(direction, Direction::Input).then_some(p.trim),
                    output_gain: matches!(direction, Direction::Output).then_some(p.output_gain),
                    balance: p.kind.is_stereo().then_some(p.balance),
                    polarity: (matches!(direction, Direction::Input) && usable)
                        .then_some((channels, p.polarity)),
                    fader: Some((ControlTarget::Port { id: port_id }, p.fader)),
                    analyze: usable.then_some(p.analyze),
                    record: usable.then_some(p.record),
                    usable,
                }
            }
            ConfigTarget::BusInput(bus_id, from_port) => {
                let buses = self.global.buses().borrow();
                let bi = buses.get(&bus_id).and_then(|b| b.inputs.get(&from_port));
                let ports = self.global.ports().borrow();
                let bus = buses.get(&bus_id);

                Current {
                    meter: Some(bi.map(|l| l.meter).unwrap_or(Insertion::PostFaderEffects)),
                    meters: None,
                    insertion: Some(
                        bi.map(|l| l.insertion)
                            .unwrap_or(Insertion::PostFaderEffects),
                    ),
                    trim: None,
                    output_gain: None,
                    balance: bus
                        .is_some_and(|b| b.kind.is_stereo())
                        .then(|| bi.map(|l| l.balance).unwrap_or_default()),
                    polarity: None,
                    fader: bi.map(|l| {
                        (
                            api::ControlTarget::BusInput {
                                bus: bus_id,
                                port: from_port,
                            },
                            l.fader,
                        )
                    }),
                    analyze: bi.map(|l| l.analyze),
                    record: None,
                    usable: ports
                        .get(&from_port)
                        .is_some_and(|p| !p.capabilities().is_empty()),
                }
            }
            ConfigTarget::Bus(bus_id) => {
                let buses = self.global.buses().borrow();
                let b = buses.get(&bus_id);

                Current {
                    meter: None,
                    meters: Some(b.map(|b| b.meter).unwrap_or_default()),
                    insertion: None,
                    trim: None,
                    output_gain: None,
                    balance: b
                        .is_some_and(|b| b.kind.is_stereo())
                        .then(|| b.map(|b| b.balance).unwrap_or_default()),
                    polarity: None,
                    fader: b.map(|b| (ControlTarget::Bus { id: bus_id }, b.fader)),
                    analyze: b.map(|b| b.analyze),
                    record: b.map(|b| b.record),
                    usable: b.is_some_and(|b| !b.capabilities().is_empty()),
                }
            }
            ConfigTarget::Dca(dca_id) => {
                let dcas = self.global.dcas().borrow();
                let d = dcas.get(&dca_id);

                Current {
                    meter: None,
                    meters: None,
                    insertion: None,
                    trim: None,
                    output_gain: None,
                    balance: None,
                    polarity: None,
                    fader: d.map(|d| (api::ControlTarget::Dca { id: dca_id }, d.fader)),
                    analyze: None,
                    record: None,
                    usable: true,
                }
            }
            ConfigTarget::Controller(..) | ConfigTarget::Node(..) | ConfigTarget::Track(..) => {
                Current {
                    meter: None,
                    meters: None,
                    insertion: None,
                    trim: None,
                    output_gain: None,
                    balance: None,
                    polarity: None,
                    fader: None,
                    analyze: None,
                    record: None,
                    usable: true,
                }
            }
        }
    }

    /// The fader this target rides, as [`api::UpdateStateRequest`] names it,
    /// with the state it holds now.
    fn riding(&self, ctx: &Context<Self>) -> Option<(ControlTarget, state::Fader)> {
        self.current(ctx).fader
    }

    /// Whether the target's analyzer is on, as `Msg::ToggleAnalyze` asks.
    fn analyze(&self, ctx: &Context<Self>) -> bool {
        match ctx.props().target {
            ConfigTarget::Port(id) => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .is_some_and(|p| p.analyze),
            ConfigTarget::BusInput(bus, port) => self
                .global
                .buses()
                .borrow()
                .get(&bus)
                .and_then(|b| b.inputs.get(&port))
                .is_some_and(|i| i.analyze),
            ConfigTarget::Bus(id) => self
                .global
                .buses()
                .borrow()
                .get(&id)
                .is_some_and(|b| b.analyze),
            ConfigTarget::Dca(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..)
            | ConfigTarget::Track(..) => false,
        }
    }

    /// Whether the target is armed for recording, as `Msg::ToggleRecord` asks.
    fn record(&self, ctx: &Context<Self>) -> bool {
        match ctx.props().target {
            ConfigTarget::Port(id) => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .is_some_and(|p| p.record),
            ConfigTarget::Bus(id) => self
                .global
                .buses()
                .borrow()
                .get(&id)
                .is_some_and(|b| b.record),
            _ => false,
        }
    }
}

/// A balance slider spanning the supported range, with a readout that resets to
/// the centre when clicked.
fn balance_control(l10n: &Phrases, knob: i32, on_change: Callback<i32>) -> Html {
    let oninput = on_change.reform(|e: InputEvent| {
        let input: HtmlInputElement = e.target_unchecked_into();
        str::parse::<i32>(&input.value()).unwrap_or(0)
    });

    let onreset = on_change.reform(|_: MouseEvent| 0);
    let travel = Travel::new(knob, gain::BALANCE_MIN, gain::BALANCE_MAX, 0);

    html! {
        <div class={ClusterProps { gap: Gap::Medium, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()}>
            <input
                class={classes!(class::FORM_RANGE_INPUT, class::BANDED, class::BIPOLAR)}
                type="range"
                data-test="config-balance-range"
                style={format!("--range-from:{:.2}%;--range-to:{:.2}%", travel.from * 100.0, travel.to * 100.0)}
                min={gain::BALANCE_MIN.to_string()}
                max={gain::BALANCE_MAX.to_string()}
                value={knob.to_string()}
                {oninput} />
            <button
                type="button"
                class={classes!(class::FORM_RANGE_VALUE, class::CLICKABLE)}
                title={l10n.text("config-balance-reset")}
                onclick={onreset}
            >
                {gain::to_balance_label(knob).to_string()}
            </button>
        </div>
    }
}

/// A trim slider spanning the supported range, with a readout that resets to
/// unity when clicked. Serves an input port's trim and an output port's gain
/// alike, which is why the caller names the row it is in.
fn trim_control(l10n: &Phrases, trim: f32, test: &'static str, on_change: Callback<i32>) -> Html {
    let oninput = on_change.reform(|e: InputEvent| {
        let input: HtmlInputElement = e.target_unchecked_into();
        str::parse::<i32>(&input.value()).unwrap_or(0)
    });

    let onreset = on_change.reform(|_: MouseEvent| 0);
    let knob = gain::trim_from_gain(trim);
    let travel = Travel::new(knob, gain::TRIM_MIN, gain::TRIM_MAX, 0);

    html! {
        <div class={ClusterProps { gap: Gap::Medium, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()}>
            <input
                class={classes!(class::FORM_RANGE_INPUT, class::BANDED, class::BIPOLAR)}
                type="range"
                data-test={test}
                style={format!("--range-from:{:.2}%;--range-to:{:.2}%", travel.from * 100.0, travel.to * 100.0)}
                min={gain::TRIM_MIN.to_string()}
                max={gain::TRIM_MAX.to_string()}
                value={knob.to_string()}
                {oninput} />
            <button
                type="button"
                class={classes!(class::FORM_RANGE_VALUE, class::CLICKABLE)}
                title={l10n.text("config-trim-reset")}
                onclick={onreset}
            >
                {format!("{} dB", gain::to_trim_db(knob))}
            </button>
        </div>
    }
}

/// The glyph for one tap point: the strip drawn as a fader with a star for that
/// side's effects, and a caret marking where the meter reads.
pub(crate) fn tap_glyph(insertion: Insertion) -> Html {
    let name = insertion.to_tap().short();

    html! {
        <span class={classes!(class::TAP, class::BODY_TAP, format!("livemix-{name}"))} />
    }
}

/// The same glyph as [`tap_glyph`], as a menu wears it: how tall it stands is
/// the row or header it is in, said through `--menu-glyph`.
pub(crate) fn menu_tap_glyph(insertion: Insertion) -> Html {
    let name = insertion.to_tap().short();

    html! { <span class={classes!(class::TAP, class::MENU_TAP, format!("livemix-{name}"))} /> }
}

/// The tap points `all` names, each drawn with its own glyph. `Insertion` names
/// itself with a message key, so the word comes from `l10n` here.
pub(crate) fn insertion_choices(
    l10n: &Phrases,
    all: impl IntoIterator<Item = Insertion>,
) -> Vec<Choice<Insertion>> {
    all.into_iter()
        .map(|insertion| {
            Choice::new(insertion, l10n.text(insertion.label()))
                .glyph(menu_tap_glyph(insertion))
                .key(insertion.short())
        })
        .collect()
}

#[cfg(test)]
mod import_feedback_tests {
    use super::*;

    #[test]
    fn config_import_failure_is_retained_until_success() {
        let mut problem = None;
        assert!(set_import_problem(
            &mut problem,
            Some(AttrValue::from("Import failed"))
        ));
        assert_eq!(problem.as_deref(), Some("Import failed"));
        assert!(set_import_problem(&mut problem, None));
        assert!(problem.is_none());
    }

    #[test]
    fn repeated_config_import_failure_does_not_duplicate_state() {
        let mut problem = None;
        let message = AttrValue::from("Import failed");
        assert!(set_import_problem(&mut problem, Some(message.clone())));
        assert!(!set_import_problem(&mut problem, Some(message)));
        assert_eq!(problem.as_deref(), Some("Import failed"));
    }
}
