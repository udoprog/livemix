//! The menu that answers "which effect", and the gap that asks it.

use api::{ChainHost, ChainPorts, Insertion, PluginKind, TapTarget, TrackTarget};
use sockel::{Gap, stack};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlElement, HtmlInputElement, ScrollIntoViewOptions, ScrollLogicalPosition};
use yew::prelude::*;

use crate::class;
use crate::components::{Choice, ChoiceBar};
use crate::l10n::{Phrases, args};
use crate::state::Global;
use crate::ui::ContextMenu;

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
        PluginKind::Position => "map-pin",
        PluginKind::Transient => "bolt",
        PluginKind::DeEsser => "scissors",
        PluginKind::Amplifier => "speaker-wave",
        PluginKind::Voice => "microphone",
        PluginKind::Pitch => "arrows-up-down",
        PluginKind::Synth => "musical-note",
    }
}

/// A family of effects, which the picker narrows its list to and heads its
/// sections with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Category {
    Dynamics,
    Tone,
    Space,
    Modulation,
    Sources,
}

impl Category {
    /// Every family, in the order the picker shows them.
    pub(crate) const ALL: [Category; 5] = [
        Category::Dynamics,
        Category::Tone,
        Category::Space,
        Category::Modulation,
        Category::Sources,
    ];

    fn id(self) -> &'static str {
        match self {
            Category::Dynamics => "dynamics",
            Category::Tone => "tone",
            Category::Space => "space",
            Category::Modulation => "modulation",
            Category::Sources => "sources",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Category::Dynamics => "fx-category-dynamics",
            Category::Tone => "fx-category-tone",
            Category::Space => "fx-category-space",
            Category::Modulation => "fx-category-modulation",
            Category::Sources => "fx-category-sources",
        }
    }
}

/// The family a kind of effect is listed under.
pub(crate) fn category(kind: PluginKind) -> Category {
    match kind {
        PluginKind::Compressor
        | PluginKind::Expander
        | PluginKind::Limiter
        | PluginKind::Transient
        | PluginKind::DeEsser
        | PluginKind::Amplifier => Category::Dynamics,
        PluginKind::Eq | PluginKind::Saturation | PluginKind::Voice | PluginKind::Pitch => {
            Category::Tone
        }
        PluginKind::Reverb
        | PluginKind::Delay
        | PluginKind::Align
        | PluginKind::StereoWidth
        | PluginKind::Position => Category::Space,
        PluginKind::Chorus | PluginKind::Phaser => Category::Modulation,
        PluginKind::Synth | PluginKind::Generator => Category::Sources,
    }
}

/// Words a search should also find `kind` by, where its name alone misses
/// the obvious ones.
fn keywords(kind: PluginKind) -> Option<&'static str> {
    match kind {
        PluginKind::Eq => Some("fx-kind-eq-words"),
        PluginKind::Expander => Some("fx-kind-expander-words"),
        PluginKind::Limiter => Some("fx-kind-limiter-words"),
        PluginKind::Reverb => Some("fx-kind-reverb-words"),
        PluginKind::Delay => Some("fx-kind-delay-words"),
        PluginKind::Align => Some("fx-kind-align-words"),
        PluginKind::Saturation => Some("fx-kind-saturation-words"),
        PluginKind::StereoWidth => Some("fx-kind-stereo-width-words"),
        PluginKind::Position => Some("fx-kind-position-words"),
        PluginKind::Transient => Some("fx-kind-transient-words"),
        PluginKind::DeEsser => Some("fx-kind-de-esser-words"),
        PluginKind::Amplifier => Some("fx-kind-amplifier-words"),
        PluginKind::Voice => Some("fx-kind-voice-words"),
        PluginKind::Pitch => Some("fx-kind-pitch-words"),
        PluginKind::Synth => Some("fx-kind-synth-words"),
        PluginKind::Generator => Some("fx-kind-generator-words"),
        PluginKind::Compressor | PluginKind::Chorus | PluginKind::Phaser => None,
    }
}

/// What a search looks through for `kind`: its name and its extra words.
fn searched(l10n: &Phrases, kind: PluginKind) -> String {
    let mut text = l10n.text(kind.label()).to_string();
    if let Some(words) = keywords(kind) {
        text.push(' ');
        text.push_str(&l10n.text(words));
    }
    text
}

/// Whether every word of `query` appears somewhere in `text`, ignoring case.
/// An empty query finds everything.
pub(crate) fn finds(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| text.contains(word))
}

/// The kinds the strip can take at this gap, before any search.
fn offered(sources_only: bool, stereo: bool) -> Vec<PluginKind> {
    PluginKind::ALL
        .iter()
        .copied()
        .filter(|kind| !sources_only || dsp::descriptor(*kind).produces_audio(true))
        .filter(|kind| stereo || !dsp::descriptor(*kind).stereo_only)
        .collect()
}

/// The families that hold at least one of `offered`.
pub(crate) fn families(offered: &[PluginKind]) -> Vec<Category> {
    Category::ALL
        .into_iter()
        .filter(|family| offered.iter().any(|kind| category(*kind) == *family))
        .collect()
}

/// The kinds to list, in the order they are listed: `offered` narrowed to
/// `family` and to what `query` finds in `text`, grouped by family.
pub(crate) fn listed(
    offered: &[PluginKind],
    family: Option<Category>,
    query: &str,
    text: impl Fn(PluginKind) -> String,
) -> Vec<PluginKind> {
    Category::ALL
        .into_iter()
        .filter(|each| family.is_none_or(|family| family == *each))
        .flat_map(|each| {
            offered
                .iter()
                .copied()
                .filter(move |kind| category(*kind) == each)
        })
        .filter(|kind| finds(query, &text(*kind)))
        .collect()
}

/// **Focus the search field once the menu has been placed, and hold the menu
/// at the size it opened at** so that narrowing the list does not move it
/// away from the gap it was opened from. A menu stays hidden until placed,
/// and a hidden field cannot take focus, hence the wait.
fn settle(field: NodeRef) {
    let Some(window) = web_sys::window() else {
        return;
    };

    let later = Closure::once_into_js(move || {
        let Some(field) = field.cast::<HtmlInputElement>() else {
            return;
        };
        _ = field.focus();

        let Some(menu) = field
            .closest("menu")
            .ok()
            .flatten()
            .and_then(|menu| menu.dyn_into::<HtmlElement>().ok())
        else {
            return;
        };
        let rect = menu.get_bounding_client_rect();
        let style = menu.style();
        _ = style.set_property("min-width", &format!("{}px", rect.width()));
        _ = style.set_property("min-height", &format!("{}px", rect.height()));
    });

    _ = window.set_timeout_with_callback(later.unchecked_ref());
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) anchor: NodeRef,
    pub(crate) l10n: Phrases,
    pub(crate) insertion: Insertion,
    pub(crate) sources_only: bool,
    /// Whether the strip has two channels, without which a stereo-only
    /// effect is not offered.
    pub(crate) stereo: bool,
    pub(crate) on_close: Callback<()>,
    pub(crate) on_pick: Callback<PluginKind>,
}

/// **The menu of effects a gap in the chain can take**, with a search field
/// that narrows it as it is typed into and a row of families to narrow it to
/// one of them. The arrows walk the matches, Enter adds the highlighted one,
/// and Escape empties the search before it closes the menu.
#[function_component(PluginPicker)]
pub(crate) fn plugin_picker(props: &Props) -> Html {
    let query = use_state(String::new);
    let family = use_state(|| None::<Category>);
    let highlight = use_state(|| 0usize);
    let field = use_node_ref();
    let lit = use_node_ref();

    {
        let field = field.clone();
        use_effect_with((), move |()| settle(field));
    }

    let offered = offered(props.sources_only, props.stereo);
    let families = families(&offered);
    let narrowed = (*family).filter(|family| families.contains(family));
    let l10n = &props.l10n;
    let listed = listed(&offered, narrowed, &query, |kind| searched(l10n, kind));
    let at = (*highlight).min(listed.len().saturating_sub(1));

    {
        let lit = lit.clone();
        use_effect_with(at, move |_| {
            if let Some(row) = lit.cast::<web_sys::Element>() {
                let options = ScrollIntoViewOptions::new();
                options.set_block(ScrollLogicalPosition::Nearest);
                row.scroll_into_view_with_scroll_into_view_options(&options);
            }
        });
    }

    let oninput = {
        let query = query.clone();
        let highlight = highlight.clone();
        Callback::from(move |e: InputEvent| {
            query.set(e.target_unchecked_into::<HtmlInputElement>().value());
            highlight.set(0);
        })
    };

    let onkeydown = {
        let query = query.clone();
        let highlight = highlight.clone();
        let on_pick = props.on_pick.clone();
        let listed = listed.clone();
        Callback::from(move |e: KeyboardEvent| {
            let count = listed.len();
            match e.key().as_str() {
                "ArrowDown" if count > 0 => highlight.set((at + 1) % count),
                "ArrowUp" if count > 0 => highlight.set((at + count - 1) % count),
                "Enter" => {
                    if let Some(kind) = listed.get(at) {
                        on_pick.emit(*kind);
                    }
                }
                "Escape" if !query.is_empty() => {
                    e.stop_propagation();
                    query.set(String::new());
                    highlight.set(0);
                }
                _ => return,
            }
            e.prevent_default();
        })
    };

    let onfamily = {
        let family = family.clone();
        let highlight = highlight.clone();
        let field = field.clone();
        Callback::from(move |chosen: Option<Category>| {
            family.set(chosen);
            highlight.set(0);
            if let Some(field) = field.cast::<HtmlInputElement>() {
                _ = field.focus();
            }
        })
    };

    let choices =
        std::iter::once(Choice::new(None, l10n.text("fx-category-all")).key("all"))
            .chain(families.iter().map(|family| {
                Choice::new(Some(*family), l10n.text(family.label())).key(family.id())
            }))
            .collect::<Vec<_>>();

    let mut rows = Vec::with_capacity(listed.len() + Category::ALL.len());
    let mut heading = None;
    for (n, &kind) in listed.iter().enumerate() {
        let family = category(kind);
        if narrowed.is_none() && heading != Some(family) {
            heading = Some(family);
            rows.push(html! {
                <menu-label key={family.id()} data-test="plugin-family" data-family={family.id()}>
                    {l10n.text(family.label())}
                </menu-label>
            });
        }

        let on_pick = props.on_pick.clone();
        let onclick = Callback::from(move |_: MouseEvent| on_pick.emit(kind));
        let highlighted = n == at;

        rows.push(html! {
            <sockel::MenuItem
                key={kind.short()}
                node_ref={if highlighted { lit.clone() } else { NodeRef::default() }}
                class={classes!(class::PLUGIN_PICK, highlighted.then_some(class::HIGHLIGHTED))}
                testid="plugin-pick"
                data={vec![("data-kind", AttrValue::from(kind.short()))]}
                icon={html! { <icon name={plugin_icon(kind)} /> }}
                {onclick}
            >
                {l10n.text(kind.label())}
            </sockel::MenuItem>
        });
    }

    let search = l10n.text("fx-search");

    html! {
        <ContextMenu
            icon="plus"
            class={class::PLUGIN_PICKER}
            prompt={l10n.msg(
                "fx-add-title",
                &args([("side", l10n.text(props.insertion.label()).to_string())]),
            )}
            anchor={props.anchor.clone()}
            on_close={props.on_close.clone()}
        >
            <div class={classes!(stack(Gap::Snug), class::PLUGIN_FIND)}>
                <input
                    ref={field}
                    class={classes!(class::INPUT_TEXT, class::PLUGIN_SEARCH)}
                    type="search"
                    data-test="plugin-search"
                    placeholder={search.clone()}
                    aria-label={search}
                    value={(*query).clone()}
                    {oninput}
                    {onkeydown}
                />
                if families.len() > 1 {
                    <ChoiceBar<Option<Category>>
                        current={narrowed}
                        options={choices}
                        prompt={l10n.text("fx-categories")}
                        class={classes!(class::CHOICE_TRACK, class::PLUGIN_FAMILIES)}
                        test="plugin-families"
                        onchange={onfamily}
                    />
                }
            </div>
            if listed.is_empty() {
                <p class={classes!(class::EMPTY_NOTE, class::PLUGIN_NONE)} data-test="plugin-none">
                    {l10n.text("fx-search-none")}
                </p>
            } else {
                { for rows }
            }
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
                meter: api::MeterTaps::single(Insertion::PreFader),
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
                meter: api::MeterTaps::single(Insertion::PreFader),
                trim: 1.0,
                output_gain: 1.0,
                output_delay: 0,
                report_latency: None,
                auto_output_delay: false,
                polarity: Default::default(),
                balance: 0.0,
                monitor: false,
                connected: true,
                disconnectable: false,
                record: false,
                desktop: false,
                device: false,
                app_hold: api::AppHold::Suggest,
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

    fn english(kind: PluginKind) -> String {
        searched(&crate::l10n::phrases(crate::l10n::Locale::EN_US), kind)
    }

    /// **A search finds an effect by any part of its name or its extra words,
    /// whatever the case, and needs every word typed.**
    #[test]
    fn a_search_finds_names_and_extra_words() {
        let find = |query| listed(PluginKind::ALL, None, query, english);

        assert_eq!(find("").len(), PluginKind::ALL.len());
        assert_eq!(find("  "), find(""));
        assert_eq!(find("EQ"), [PluginKind::Eq]);
        assert_eq!(find("filter"), [PluginKind::Eq]);
        assert_eq!(find("gate"), [PluginKind::Expander]);
        assert_eq!(find("stereo w"), [PluginKind::StereoWidth]);
        assert_eq!(find("flanger"), [PluginKind::Chorus]);
        assert_eq!(find("trim"), [PluginKind::Amplifier]);
        assert_eq!(find("3d"), [PluginKind::Position]);
        assert_eq!(find("stereo echo"), []);
        assert!(finds("De-ESS", "De-esser"));
        assert!(!finds("x", ""));
    }

    /// **Every kind has a family, families come in their own order, and a
    /// family is offered only when the gap can take one of its kinds.**
    #[test]
    fn families_group_and_narrow_the_list() {
        let all = listed(PluginKind::ALL, None, "", english);
        assert!(all.is_sorted_by_key(|kind| {
            Category::ALL
                .iter()
                .position(|family| *family == category(*kind))
        }));
        assert_eq!(&all[..2], [PluginKind::Compressor, PluginKind::Expander]);

        assert_eq!(
            listed(PluginKind::ALL, Some(Category::Modulation), "", english),
            [PluginKind::Chorus, PluginKind::Phaser]
        );
        assert_eq!(
            listed(PluginKind::ALL, Some(Category::Dynamics), "phase", english),
            []
        );
        assert_eq!(
            listed(PluginKind::ALL, Some(Category::Space), "phase", english),
            [PluginKind::Align]
        );

        assert_eq!(families(PluginKind::ALL), Category::ALL);
        let sources = offered(true, true);
        assert_eq!(families(&sources), [Category::Sources]);
        let mono = offered(false, false);
        assert!(!mono.contains(&PluginKind::StereoWidth));
        assert!(!mono.contains(&PluginKind::Position));
        assert_eq!(
            listed(&mono, None, "wide", english),
            [],
            "the strip's own limits apply before the search"
        );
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
