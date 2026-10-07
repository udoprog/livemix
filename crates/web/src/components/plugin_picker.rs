//! The menu that answers "which effect", and the gap that asks it.

use api::{ChainHost, ChainPorts, Insertion, PluginKind, TapTarget, TrackTarget};
use yew::prelude::*;

use crate::l10n::{L10n, args};
use crate::state::Global;
use crate::ui::{ContextMenu, MenuItem};

/// The icon standing for a kind of effect.
pub(crate) fn plugin_icon(kind: PluginKind) -> &'static str {
    match kind {
        PluginKind::Eq => "adjustments-horizontal",
        PluginKind::Compressor => "arrows-pointing-in",
        PluginKind::Expander => "arrows-pointing-out",
        PluginKind::Reverb => "cube-transparent",
        PluginKind::Generator => "signal",
        PluginKind::Limiter => "shield-check",
        PluginKind::Align => "arrows-right-left",
        PluginKind::Delay => "arrow-uturn-left",
        PluginKind::Chorus => "square-2-stack",
        PluginKind::Phaser => "arrow-path",
        PluginKind::Saturation => "fire",
        PluginKind::StereoWidth => "arrows-pointing-out",
        PluginKind::Transient => "bolt",
        PluginKind::DeEsser => "scissors",
        PluginKind::Voice => "microphone",
        PluginKind::Pitch => "arrows-up-down",
        PluginKind::Synth => "musical-note",
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) anchor: NodeRef,
    pub(crate) l10n: L10n,
    pub(crate) insertion: Insertion,
    pub(crate) sources_only: bool,
    /// Whether the strip has two channels, without which a stereo-only
    /// effect is not offered.
    pub(crate) stereo: bool,
    pub(crate) on_close: Callback<()>,
    pub(crate) on_pick: Callback<PluginKind>,
}

#[function_component(PluginPicker)]
pub(crate) fn plugin_picker(props: &Props) -> Html {
    let kinds = PluginKind::ALL
        .iter()
        .copied()
        .filter(|kind| !props.sources_only || dsp::descriptor(*kind).produces_audio(true))
        .filter(|kind| props.stereo || !dsp::descriptor(*kind).stereo_only)
        .map(|kind| {
            let on_pick = props.on_pick.clone();
            let onclick = Callback::from(move |_: MouseEvent| on_pick.emit(kind));

            html! {
                <MenuItem
                    key={kind.short()}
                    class="plugin-pick"
                    test="plugin-pick"
                    kind={kind.short()}
                    {onclick}
                >
                    <icon name={plugin_icon(kind)} class="menu-glyph" aria-hidden="true" />
                    <span>{props.l10n.text(kind.label())}</span>
                </MenuItem>
            }
        });

    html! {
        <ContextMenu
            icon="plus"
            class="plugin-picker"
            prompt={props.l10n.msg(
                "fx-add-title",
                &args([("side", props.l10n.text(props.insertion.label()).to_string())]),
            )}
            anchor={props.anchor.clone()}
            on_close={props.on_close.clone()}
        >
            { for kinds }
        </ContextMenu>
    }
}

/// **Whether `host` has two channels** for a stereo-only effect to work on.
/// A host this browser does not know keeps every choice, as
/// [`sources_only`] does.
pub(super) fn takes_stereo(global: &Global, host: ChainHost) -> bool {
    match host {
        ChainHost::Port { id } => global
            .ports()
            .borrow()
            .get(&id)
            .is_none_or(|port| port.kind.is_stereo()),
        ChainHost::Bus { id } => global
            .buses()
            .borrow()
            .get(&id)
            .is_none_or(|bus| bus.kind.is_stereo()),
    }
}

/// Restrict only a MIDI-preset bus with plain notes-only routes and a simple
/// chain. Unknown paths keep every choice: this is a picker hint, not a second
/// model of the engine's signal flow. In
/// particular, a bus's published audio reading includes its *later* plugins
/// and cannot establish what reaches the gap being picked.
pub(super) fn sources_only(
    global: &Global,
    host: ChainHost,
    insertion: Insertion,
    position: u32,
) -> bool {
    let ChainHost::Bus { id } = host else {
        return false;
    };
    let buses = global.buses().borrow();
    let Some(bus) = buses.get(&id) else {
        return false;
    };
    if bus.kind.channels() != 0 || !bus.midi_enabled {
        return false;
    }

    let ports = global.ports().borrow();
    if bus.inputs.iter().any(|(id, send)| {
        send.enabled && ports.get(id).is_none_or(|port| port.kind.channels() != 0)
    }) {
        return false;
    }
    // Even a currently empty/muted lane may play an imported audio take.
    if global.tracks().borrow().values().any(|track| {
        track
            .feeds()
            .is_some_and(|(target, _)| target == TrackTarget::Bus { id })
    }) {
        return false;
    }

    let plugins = global.plugins().borrow();
    if plugins.all().any(|(_, chain)| {
        chain.iter().any(|plugin| {
            plugin
                .taps
                .iter()
                .any(|tap| tap.to == TapTarget::Bus { id })
        })
    }) {
        return false;
    }
    let chain = plugins.chain(host);
    if chain.iter().any(|plugin| {
        let desc = dsp::descriptor(plugin.kind);
        let defaults = ChainPorts::DEFAULT.trim(desc.inputs.len(), desc.outputs.len());
        let ports = plugin.ports.trim(desc.inputs.len(), desc.outputs.len());
        !plugin.keys.is_empty()
            || plugin.width != api::PluginWidth::FOLLOW
            || ports.inputs != defaults.inputs
            || (ports.outputs != 0 && ports.outputs != defaults.outputs)
            || ports.input_channels != defaults.input_channels
            || ports.output_channels != defaults.output_channels
    }) {
        return false;
    }

    let post = insertion.is_post_fader();
    let mut on_side = 0;
    for plugin in chain {
        let plugin_post = plugin.insertion.is_post_fader();
        let before = if plugin_post == post {
            let before = on_side < position;
            on_side += 1;
            before
        } else {
            post && !plugin_post
        };
        let desc = dsp::descriptor(plugin.kind);
        if before
            && plugin.enabled
            && plugin
                .ports
                .trim(desc.inputs.len(), desc.outputs.len())
                .outputs
                != 0
            && desc.produces_audio(true)
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorSink;
    use crate::state::{Bus, BusInput, Entry, Plugin, Port, Track};
    use api::{BusId, ChannelMap, Direction, Kind, PluginId, PortId, TrackId};

    const BUS: BusId = BusId::new(1);
    const PORT: PortId = PortId::new(2);
    const HOST: ChainHost = ChainHost::Bus { id: BUS };

    fn desk() -> Global {
        let global = Global::new(ErrorSink::new(Callback::noop()));
        if let Entry::Vacant(entry) = global.buses().borrow_mut().entry(BUS) {
            entry.insert(Bus {
                id: BUS,
                order: 0,
                name: "Notes".into(),
                style: Default::default(),
                kind: Kind::None,
                midi_enabled: true,
                carries: Default::default(),
                analyze: false,
                meter: Insertion::PreFader,
                balance: 0.0,
                fader: Default::default(),
                record: false,
                desktop: false,
                width: api::STRIP_UNITS,
                layout: None,
                inputs: [(
                    PORT,
                    BusInput {
                        enabled: true,
                        ..Default::default()
                    },
                )]
                .into(),
                outputs: Default::default(),
            });
        }
        if let Entry::Vacant(entry) = global.ports().borrow_mut().entry(PORT) {
            entry.insert(Port {
                id: PORT,
                direction: Direction::Input,
                order: 0,
                name: "Keys".into(),
                channel: Default::default(),
                kind: Kind::None,
                midi_enabled: true,
                carries: Default::default(),
                style: Default::default(),
                controllers: Vec::new(),
                analyze: false,
                meter: Insertion::PreFader,
                trim: 1.0,
                output_gain: 1.0,
                output_delay: 0,
                report_latency: None,
                auto_output_delay: false,
                polarity: Default::default(),
                balance: 0.0,
                monitor: false,
                record: false,
                desktop: false,
                device: false,
                width: api::STRIP_UNITS,
                layout: None,
                fader: Default::default(),
                outputs: Default::default(),
            });
        }
        global
    }

    fn plugin(id: u64, kind: PluginKind, insertion: Insertion) -> Plugin {
        let desc = dsp::descriptor(kind);
        Plugin {
            id: PluginId::new(id),
            kind,
            name: String::new(),
            insertion,
            order: id as u32,
            enabled: true,
            width: api::PluginWidth::FOLLOW,
            settings: Default::default(),
            keys: Vec::new(),
            ports: ChainPorts::DEFAULT.trim(desc.inputs.len(), desc.outputs.len()),
            taps: Vec::new(),
        }
    }

    /// **A stereo-only effect is offered only to a strip with two channels.**
    #[test]
    fn a_stereo_only_effect_needs_a_stereo_strip() {
        let global = desk();
        let port = ChainHost::Port { id: PORT };

        assert!(!takes_stereo(&global, HOST));
        assert!(!takes_stereo(&global, port));

        if let Some(bus) = global.buses().borrow_mut().get_mut(&BUS) {
            bus.kind = Kind::Stereo;
        }

        assert!(takes_stereo(&global, HOST));
        assert!(takes_stereo(&global, ChainHost::Bus { id: BusId::new(99) }));
    }

    #[test]
    fn the_gap_sees_only_preceding_enabled_sources_joined_to_the_chain() {
        let global = desk();
        assert!(sources_only(&global, HOST, Insertion::PreFader, 0));
        for &kind in PluginKind::ALL {
            assert_eq!(
                dsp::descriptor(kind).produces_audio(true),
                matches!(kind, PluginKind::Synth | PluginKind::Generator)
            );
        }
        let mut synth = plugin(1, PluginKind::Synth, Insertion::PreFader);
        global.plugins().borrow_mut().update(HOST, synth.clone());
        assert!(sources_only(&global, HOST, Insertion::PreFader, 0));
        assert!(!sources_only(&global, HOST, Insertion::PreFader, 1));
        assert!(!sources_only(&global, HOST, Insertion::PostFader, 0));

        synth.insertion = Insertion::PostFader;
        global.plugins().borrow_mut().update(HOST, synth.clone());
        global
            .plugins()
            .borrow_mut()
            .update(HOST, plugin(2, PluginKind::Eq, Insertion::PreFader));
        assert!(
            sources_only(&global, HOST, Insertion::PreFader, 1),
            "a later post-fader source cannot feed this gap"
        );
        assert!(sources_only(&global, HOST, Insertion::PostFader, 0));
        assert!(!sources_only(&global, HOST, Insertion::PostFader, 1));

        synth.enabled = false;
        global.plugins().borrow_mut().update(HOST, synth.clone());
        assert!(sources_only(&global, HOST, Insertion::PostFader, 1));
        synth.enabled = true;
        synth.ports.outputs = 0;
        global.plugins().borrow_mut().update(HOST, synth.clone());
        assert!(
            sources_only(&global, HOST, Insertion::PostFader, 1),
            "a send-only synth does not feed downstream effects"
        );
        synth.ports.outputs = 0x80;
        global.plugins().borrow_mut().update(HOST, synth.clone());
        assert!(
            sources_only(&global, HOST, Insertion::PostFader, 1),
            "a nonexistent output cannot carry audio"
        );
        synth.kind = PluginKind::Generator;
        synth.ports.outputs = 1;
        global.plugins().borrow_mut().update(HOST, synth);
        assert!(!sources_only(&global, HOST, Insertion::PostFader, 1));
    }

    #[test]
    fn uncertain_paths_keep_every_processing_choice() {
        for case in [
            "send",
            "missing-send",
            "tap",
            "playback",
            "tap-playback",
            "key",
            "input",
            "output",
            "map",
            "width",
            "audio-bus",
        ] {
            let global = desk();
            let mut effect = plugin(1, PluginKind::Reverb, Insertion::PreFader);
            match case {
                "send" => global.ports().borrow_mut().get_mut(&PORT).unwrap().kind = Kind::Stereo,
                "missing-send" => global.ports().borrow_mut().clear(),
                "tap" => {
                    let mut source = plugin(3, PluginKind::Generator, Insertion::PreFader);
                    source.taps.push(api::PluginTap::new(
                        0,
                        TapTarget::Bus { id: BUS },
                        ChannelMap::AUTO,
                    ));
                    global
                        .plugins()
                        .borrow_mut()
                        .update(ChainHost::Port { id: PORT }, source);
                }
                "playback" | "tap-playback" => {
                    let target = TrackTarget::Bus { id: BUS };
                    let id = TrackId::new(4);
                    if let Entry::Vacant(entry) = global.tracks().borrow_mut().entry(id) {
                        entry.insert(Track {
                            id,
                            order: 0,
                            name: String::new(),
                            style: Default::default(),
                            target: (case == "tap-playback").then_some(target),
                            insertion: Insertion::PostFaderEffects,
                            playback_insertion: Insertion::PostFaderEffects,
                            audio_layout: api::TrackAudioLayout::MISSING,
                            channels: ChannelMap::AUTO,
                            feed: (case == "playback").then_some(api::TrackFeed {
                                target,
                                insertion: Insertion::PostFaderEffects,
                            }),
                            fold: Default::default(),
                            capture: Default::default(),
                            armed: false,
                            gain: 1.0,
                            muted: true,
                            soloed: false,
                            height: 80,
                            snippets: Default::default(),
                        });
                    }
                }
                "key" => effect.keys.push(api::PluginKey::new(
                    0,
                    PORT,
                    Insertion::PreFader,
                    ChannelMap::AUTO,
                )),
                "input" => effect.ports.inputs = 0,
                "output" => effect.ports.outputs = 2,
                "map" => effect.ports.output_channels[0] = ChannelMap::NONE,
                "width" => effect.width = api::PluginWidth::fixed(1),
                "audio-bus" => {
                    global.buses().borrow_mut().get_mut(&BUS).unwrap().kind = Kind::Stereo
                }
                _ => unreachable!(),
            }
            global.plugins().borrow_mut().update(HOST, effect);
            assert!(
                !sources_only(&global, HOST, Insertion::PreFader, 0),
                "{case} must retain all choices"
            );
        }
        assert!(!sources_only(
            &desk(),
            ChainHost::Port { id: PORT },
            Insertion::PreFader,
            0
        ));
    }
}
