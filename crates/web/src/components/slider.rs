use std::borrow::Cow;
use std::rc::Rc;

use api::{ChainHost, Channel, ControlTarget, Insertion, PluginId, PluginKind, Style};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{Meter, Readout, Rotary, SampleSource};
use crate::gain;
use crate::knob::Knob;
use crate::l10n::{L10n, args};
use crate::ui::ContextMenu;
use crate::wheel::Notch;

const MAX_STRING: &str = "1000";
const MAX: u32 = 1000;

/// One notch of the wheel on a fader: a two-hundredth of its travel, which is
/// about a fifth of a decibel over the region a fader is ridden in. This is the
/// notch every other control here is scaled against.
const NOTCH: Notch = Notch::new(5);

pub(crate) enum Msg {
    SetInput(u32),
    SetTrim(i32),
    SetL10n(L10n),
    /// An effect in the rail was picked up, hovered over a gap, or let go of.
    ChainDragStart(PluginId),
    ChainDragEnd,
    ChainHoverDrop(Insertion, u32),
    ChainLeaveDrop(Insertion, u32),
    ChainDrop(Insertion, u32),
    /// Open or dismiss this strip's removal prompt.
    ArmRemove(bool),
    /// Remove this strip, having been asked twice.
    ConfirmRemove,
}

/// One effect of a strip's chain, as the strip itself shows it.
///
/// The strip does not read the chain: what it is given is already in signal
/// order and already says which side of the fader each effect sits on, because
/// the surface that hands it down is the one holding the model open.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChainSlot {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    pub(crate) enabled: bool,
    /// Whether it comes after the fader, which is where the fader marker goes.
    pub(crate) post_fader: bool,
}

/// How a strip is taking part in drag-to-reorder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reorder {
    /// At rest, and available to be picked up by its name.
    Idle,
    /// The strip being dragged.
    Source,
    /// The strip the dragged one is over, and whose place it would take.
    Target,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) gain: f32,
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// What the strip is called: the port for an input or an output, the bus
    /// for a bus, and the source for a route feeding a bus.
    #[prop_or_default]
    pub(crate) name: String,
    /// The colours the name is drawn with, matching the ones this port or bus
    /// carries everywhere else.
    #[prop_or_default]
    pub(crate) style: Style,
    /// The bus this strip feeds, when it is a route into one. A route is named
    /// after its source, so it has to say so: the controls beneath the name are
    /// the send's, not the source's.
    #[prop_or_default]
    pub(crate) feeds: Option<String>,
    #[prop_or_default]
    pub(crate) channel: Channel,
    #[prop_or_default]
    pub(crate) sample_source: SampleSource,
    /// How many channels the target has, one meter each: a stereo port or bus
    /// route shows a pair of meters beside this single fader.
    #[prop_or(1)]
    pub(crate) channels: usize,
    #[prop_or_default]
    pub(crate) mute: bool,
    #[prop_or_default]
    pub(crate) solo: bool,
    /// Whether spectrum analysis is enabled for this slider's target.
    #[prop_or_default]
    pub(crate) analyze: bool,
    /// Whether a signal actually passes through this strip.
    ///
    /// A DCA is the one that none does: it moves other faders and carries
    /// nothing itself, so it has no channel to name, no level to meter and
    /// nothing to analyze. A control that cannot act is *removed* rather than
    /// drawn inert: a button that does nothing still asks to be read, and a row
    /// of strips is quicker to read across when what is on one is what it can
    /// do. Alignment is kept by the chain rail instead, which expands to take up
    /// whatever the missing controls would have, so every fader on the surface
    /// still starts and ends at the same height.
    #[prop_or(true)]
    pub(crate) signal: bool,
    /// The target's input trim, as a linear gain, when it has one. Only an
    /// input port does: trim is the head of a capture channel strip.
    #[prop_or_default]
    pub(crate) trim: Option<f32>,
    /// The target's balance, when it has one. Only a stereo target does.
    #[prop_or_default]
    pub(crate) balance: Option<f32>,
    #[prop_or_default]
    pub(crate) ongain: Callback<f32>,
    /// Fired when the trim knob moves, with the desired linear gain.
    #[prop_or_default]
    pub(crate) ontrim: Callback<f32>,
    /// Fired when the balance knob moves, with the desired balance.
    #[prop_or_default]
    pub(crate) onbalance: Callback<f32>,
    #[prop_or_default]
    pub(crate) onmute: Callback<bool>,
    #[prop_or_default]
    pub(crate) onsolo: Callback<bool>,
    /// Fired when the analysis toggle is clicked, with the desired state.
    #[prop_or_default]
    pub(crate) onanalyze: Callback<bool>,
    /// Fired when the configuration ("CFG") button is clicked.
    #[prop_or_default]
    pub(crate) onconfig: Callback<()>,
    /// The icon of the window this strip's routes button opens, or `None` for a
    /// strip with no wiring of its own to show. The window's own icon, handed
    /// down rather than chosen here: see the button it draws.
    #[prop_or_default]
    pub(crate) routes_icon: Option<&'static str>,
    /// Fired when the routes button is clicked.
    #[prop_or_default]
    pub(crate) onroutes: Callback<()>,
    /// Removes this strip, once the prompt has been answered. `None` for a strip
    /// that is not a thing to remove: a route through a bus is unrouted, not
    /// deleted, being the pairing of two things that outlive it.
    ///
    /// The button only appears while the surface is unlocked, which is what
    /// `reorder` already says.
    #[prop_or_default]
    pub(crate) onremove: Option<Callback<()>>,
    /// Whether the sources feeding this strip are on show, when it has any to
    /// show. A bus has its sends; a DCA has the strips it rides.
    #[prop_or_default]
    pub(crate) sources: Option<bool>,
    /// Fired when the sources button is clicked.
    #[prop_or_default]
    pub(crate) onsources: Callback<()>,
    /// Whether this strip is shown in the mixer it is drawn in, for the strips
    /// a view may hide. `None` for one that is not the view's to hide — a send
    /// is shown by the routing that made it, not by a choice about the surface.
    ///
    /// Only drawn while the surface is unlocked, and a hidden strip is drawn
    /// then too, marked: a strip nobody can see is a strip nobody can bring
    /// back.
    #[prop_or_default]
    pub(crate) shown: Option<bool>,
    /// Fired when the show/hide button is pressed, with what it should become.
    #[prop_or_default]
    pub(crate) onshown: Callback<bool>,
    /// Whether this strip is linked to whatever the mixer is currently showing
    /// the sends or assignments of, when that is a question about this strip.
    ///
    /// A bus's sends ask whether the input feeds it; a DCA's ask whether it
    /// rides the strip. Both are the same gesture from the surface's point of
    /// view, so both arrive here.
    #[prop_or_default]
    pub(crate) linked: Option<bool>,
    /// Fired when the link button is pressed, with what it should become.
    #[prop_or_default]
    pub(crate) onlinked: Callback<bool>,
    /// How the strip takes part in drag-to-reorder, when its position is its
    /// own to choose. A route feeding a bus has none: it follows the port that
    /// feeds it.
    #[prop_or_default]
    pub(crate) reorder: Option<Reorder>,
    /// Fired when the strip is picked up by its name.
    #[prop_or_default]
    pub(crate) ondragstart: Callback<()>,
    /// Fired when the drag ends, dropped or abandoned.
    #[prop_or_default]
    pub(crate) ondragend: Callback<()>,
    /// Fired while a drag is over this strip.
    #[prop_or_default]
    pub(crate) ondragover: Callback<()>,
    /// Fired when a drag is released over this strip.
    #[prop_or_default]
    pub(crate) ondrop: Callback<()>,
    /// The plugin chain this fader sits in the middle of, when it has one. A
    /// bus route does not: it is a signal on its way through, not a place
    /// processing can be inserted.
    #[prop_or_default]
    pub(crate) chain_host: Option<ChainHost>,
    /// Whether the plugin window for [`Self::chain_host`] is currently open.
    #[prop_or_default]
    pub(crate) plugins_open: bool,
    /// The strip's effects in signal order, listed under the FX button. Behind
    /// an `Rc` because every strip on the surface is handed one on every frame
    /// a meter moves.
    #[prop_or_default]
    pub(crate) chain: Rc<Vec<ChainSlot>>,
    /// Fired when one listed effect's inline power button is pressed, with the
    /// state it should take.
    #[prop_or_default]
    pub(crate) onpluginenabled: Callback<(PluginId, bool)>,
    /// Fired when an effect is dropped into a new place in the rail, with the
    /// side of the fader it landed on and its position within that side.
    #[prop_or_default]
    pub(crate) onpluginreorder: Callback<(PluginId, Insertion, u32)>,
    /// Number of effects currently engaged (not bypassed) on the chain host.
    #[prop_or_default]
    pub(crate) enabled_plugins: usize,
    /// Fired when the chain's settings should be opened: the FX button is
    /// clicked, or one listed effect is double-clicked. The effect named is the
    /// one the editor should open on.
    #[prop_or_default]
    pub(crate) onplugins: Callback<Option<PluginId>>,
    #[prop_or_default]
    pub(crate) control_target: Option<ControlTarget>,
}

/// Everything a strip is *drawn* from, as one comparable value.
///
/// This exists to answer `Slider::changed`, and it earns its keep by being
/// built from an exhaustive destructure of [`Props`]. What it replaced was a
/// hand-written list of the fields worth redrawing for, and the trouble with
/// such a list is that nothing makes you update it: a prop added later arrives,
/// the strip goes on showing the value it had, and it reads exactly like the
/// change having never been made — a button that does nothing.
///
/// Adding a field to `Props` now fails to compile here until it has been placed
/// on one side or the other: into the comparison, or named and dropped because
/// it is a callback.
#[derive(PartialEq)]
struct Look<'a> {
    gain: u32,
    fields: (
        &'a bool,
        &'a String,
        &'a Style,
        &'a Option<String>,
        &'a Channel,
        &'a SampleSource,
        &'a usize,
        &'a bool,
        &'a bool,
        &'a bool,
        &'a bool,
    ),
    more: (
        &'a Option<f32>,
        &'a Option<f32>,
        &'a Option<&'static str>,
        bool,
        &'a Option<bool>,
        &'a Option<bool>,
        &'a Option<bool>,
        &'a Option<Reorder>,
        &'a Option<ChainHost>,
        &'a bool,
        &'a Rc<Vec<ChainSlot>>,
        &'a usize,
    ),
    control_target: &'a Option<ControlTarget>,
}

impl<'a> Look<'a> {
    fn of(props: &'a Props) -> Self {
        // Exhaustive on purpose: no `..`.
        let Props {
            gain,
            disabled,
            name,
            style,
            feeds,
            channel,
            sample_source,
            channels,
            mute,
            solo,
            analyze,
            signal,
            trim,
            balance,
            routes_icon,
            onremove,
            sources,
            shown,
            linked,
            reorder,
            chain_host,
            plugins_open,
            chain,
            enabled_plugins,
            control_target,
            // Rebuilt every render, so never equal, so never a reason to redraw.
            ongain: _,
            ontrim: _,
            onbalance: _,
            onmute: _,
            onsolo: _,
            onanalyze: _,
            onconfig: _,
            onroutes: _,
            onsources: _,
            onshown: _,
            onlinked: _,
            ondragstart: _,
            ondragend: _,
            ondragover: _,
            ondrop: _,
            onpluginenabled: _,
            onpluginreorder: _,
            onplugins: _,
        } = props;

        Self {
            // Compared by bits: the fader's own position is what `offer` above
            // decides, and this is only here so that a gain arriving while the
            // knob is not owned still counts as a change.
            gain: gain.to_bits(),
            fields: (
                disabled,
                name,
                style,
                feeds,
                channel,
                sample_source,
                channels,
                mute,
                solo,
                analyze,
                signal,
            ),
            more: (
                trim,
                balance,
                routes_icon,
                // Only whether there is one: the callback inside it is not
                // something to redraw for.
                onremove.is_some(),
                sources,
                shown,
                linked,
                reorder,
                chain_host,
                plugins_open,
                chain,
                enabled_plugins,
            ),
            control_target,
        }
    }
}

pub(crate) struct Slider {
    node: NodeRef,
    /// The fader position under the hand. It answers to the pointer first and
    /// to the server second; see [`Knob`]. The knobs beside it own theirs the
    /// same way, so there is nothing of theirs here.
    gain: Knob<u32>,
    /// The effect being carried up or down the rail, and the gap it is over.
    /// Local because it is a gesture, not a fact about the mix, nothing outside
    /// this strip has any use for it until it is dropped.
    chain_drag: Option<PluginId>,
    chain_over: Option<(Insertion, u32)>,
    /// Whether this strip is asking whether to remove it. Local, and the prompt
    /// is drawn here too, because it hangs off *this* strip's own button — a
    /// menu owned by the surface would need a handle on every button on it to
    /// know where to put itself.
    confirm_remove: bool,
    remove_anchor: NodeRef,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
}

impl Component for Slider {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        Self {
            node: NodeRef::default(),
            gain: Knob::new(gain::from_gain(ctx.props().gain, &gain::SLIDER_STEPS)),
            chain_drag: None,
            chain_over: None,
            confirm_remove: false,
            remove_anchor: NodeRef::default(),
            l10n,
            _l10n_handle,
        }
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetInput(input) => {
                let input = input.min(MAX);

                if !self.gain.set(input) {
                    return false;
                }

                ctx.props()
                    .ongain
                    .emit(gain::to_gain(input, &gain::SLIDER_STEPS));
                // The dB readout follows the fader rather than the server, so
                // it is redrawn here rather than when the change comes back.
                true
            }
            Msg::SetTrim(knob) => {
                // The knob has already moved itself and holds its own position
                // until the server catches up, so there is nothing to redraw.
                ctx.props().ontrim.emit(gain::trim_to_gain(
                    knob.clamp(gain::TRIM_MIN, gain::TRIM_MAX),
                ));
                false
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::ChainDragStart(plugin_id) => {
                self.chain_drag = Some(plugin_id);
                self.chain_over = None;
                true
            }
            Msg::ChainDragEnd => {
                let carried = self.chain_drag.take().is_some();
                let hovered = self.chain_over.take().is_some();
                carried || hovered
            }
            Msg::ChainHoverDrop(insertion, position) => {
                if self.chain_drag.is_none() {
                    return false;
                }

                let target = Some((insertion.to_chain(), position));

                if self.chain_over == target {
                    return false;
                }

                self.chain_over = target;
                true
            }
            Msg::ChainLeaveDrop(insertion, position) => {
                if self.chain_over != Some((insertion.to_chain(), position)) {
                    return false;
                }

                self.chain_over = None;
                true
            }
            Msg::ChainDrop(insertion, position) => {
                // A gap can be dropped on by a strip being dragged past it as
                // well, which is not a move of anything in this rail.
                let Some(plugin_id) = self.chain_drag.take() else {
                    return false;
                };

                self.chain_over = None;
                ctx.props()
                    .onpluginreorder
                    .emit((plugin_id, insertion, position));
                true
            }
            Msg::ArmRemove(armed) => {
                self.confirm_remove = armed;
                true
            }
            Msg::ConfirmRemove => {
                self.confirm_remove = false;

                if let Some(onremove) = &ctx.props().onremove {
                    onremove.emit(());
                }

                true
            }
        }
    }

    #[inline]
    /// The fader answers to the pointer first, so a gain arriving from the model
    /// is *offered* rather than applied; everything else decides a redraw.
    ///
    /// The callbacks are deliberately left out: they are rebuilt on every render
    /// of the surface and so never compare equal, and a strip that redrew
    /// whenever its surface did would redraw on every tick of a fader drag —
    /// which is the one moment a mixer cannot afford it.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        let gain_moved = self
            .gain
            .offer(gain::from_gain(ctx.props().gain, &gain::SLIDER_STEPS));

        gain_moved || Look::of(ctx.props()) != Look::of(old)
    }

    #[inline]
    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        sync(&self.node, self.gain.get());
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let oninput = Callback::from({
            let link = link.clone();

            move |e: InputEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();

                let Ok(value) = str::parse::<u32>(&input.value()) else {
                    return;
                };

                e.prevent_default();
                link.send_message(Msg::SetInput(value));
            }
        });

        let onchange = Callback::from({
            let link = link.clone();

            move |e: Event| {
                let input: HtmlInputElement = e.target_unchecked_into();

                let Ok(value) = str::parse::<u32>(&input.value()) else {
                    return;
                };

                e.prevent_default();
                link.send_message(Msg::SetInput(value));
            }
        });

        let onwheel = {
            let value = self.gain.get();

            link.batch_callback(move |e: WheelEvent| {
                let steps = NOTCH.steps(&e)?;
                Some(Msg::SetInput(value.saturating_add_signed(steps).min(MAX)))
            })
        };

        let mute = ctx.props().mute;
        let solo = ctx.props().solo;
        let analyze = ctx.props().analyze;
        let signal = ctx.props().signal;

        let mute_classes = classes!(mute.then_some("active"));
        let solo_classes = classes!(solo.then_some("active"));
        let analyze_classes = classes!(
            analyze.then_some("active"),
            (!signal).then_some("unavailable")
        );

        let onmute = ctx.props().onmute.reform(move |_: MouseEvent| !mute);
        let onsolo = ctx.props().onsolo.reform(move |_: MouseEvent| !solo);
        let onanalyze = ctx.props().onanalyze.reform(move |_: MouseEvent| !analyze);

        let onconfig = ctx.props().onconfig.reform(|_: MouseEvent| ());

        // The same icon the global settings dialog is opened with, so "this
        // opens settings" looks the same wherever it appears.
        let config = html! {
            <config data-test="config" title={self.l10n.text("strip-config")} onclick={onconfig}>
                <span class="icon adjustments-vertical" />
            </config>
        };

        // Where this strip is wired, beside what it is. The icon is the one the
        // window that opens wears — an input's own patchbay, an output's, or the
        // routing matrix for a bus — because a button and the thing it produces
        // wearing different pictures is the button lying about itself. Which of
        // the three it is is the surface's to decide, so it arrives as the icon
        // rather than being worked out again here.
        let routes = ctx.props().routes_icon.map(|icon| {
            let onroutes = ctx.props().onroutes.reform(|_: MouseEvent| ());

            html! {
                <routes
                    data-test="routes"
                    title={self.l10n.text("strip-routes")}
                    onclick={onroutes}
                >
                    <span class={classes!("icon", icon)} />
                </routes>
            }
        });

        // The strips feeding a bus are revealed from the bus they are all
        // summed into, which is the only strip with anything to reveal. Every
        // other strip keeps the slot so the row of controls lines up across the
        // surface.
        let sources = match ctx.props().sources {
            Some(shown) => {
                let onsources = ctx.props().onsources.reform(|_: MouseEvent| ());
                let classes = classes!(shown.then_some("active"));

                let title = self.l10n.text(if shown {
                    "strip-sources-hide"
                } else {
                    "strip-sources-show"
                });

                html! {
                    <sources class={classes} data-test="sources" {title} onclick={onsources}>
                        <span class="icon view-columns" />
                    </sources>
                }
            }
            // Only a bus has sources, so on anything else there is no button.
            None => html!(),
        };

        // A fader with no chain host has no inserts to open: a bus route is a
        // signal passing through, not somewhere processing can sit.
        let plugins = match ctx.props().chain_host {
            Some(_) => {
                let onplugins = ctx.props().onplugins.reform(|_: MouseEvent| None);

                let classes = classes!(
                    "plugin-toggle",
                    ctx.props().plugins_open.then_some("active"),
                );
                let count = ctx.props().enabled_plugins;
                let title = self.l10n.msg("strip-fx", &args([("count", count)]));

                html! {
                    <plugins class={classes} data-test="plugins" {title} onclick={onplugins}>
                        <span>{"FX"}</span>
                        <span class="plugin-count">{count}</span>
                    </plugins>
                }
            }
            None => html!(),
        };

        // What a strip's signal runs through, in the order it runs through it.
        // Always on show: an effect nobody can see is one nobody remembers is
        // on, and the count on the FX button says how many without saying
        // which.
        //
        // A strip with nowhere to put an effect still has the rail, empty. It is
        // what takes up the room the controls this strip does not have would
        // otherwise have filled, so a DCA beside a port ends up with its fader
        // at the same height rather than riding six pixels above it. It offers
        // no drop zones, because there is nothing to drop into.
        let chain = if ctx.props().chain_host.is_none() {
            html! { <chain class="empty" /> }
        } else {
            let slot = |plugin: &ChainSlot| {
                let id = plugin.id;
                let enabled = plugin.enabled;

                // The power button is the whole of what a click on it means, so
                // it does not also select the effect it belongs to.
                let onpower = ctx.props().onpluginenabled.reform(move |e: MouseEvent| {
                    e.stop_propagation();
                    (id, !enabled)
                });

                let onopen = ctx.props().onplugins.reform(move |_: MouseEvent| Some(id));

                let title = self.l10n.msg(
                    if enabled {
                        "strip-chain-slot-engaged"
                    } else {
                        "strip-chain-slot-bypassed"
                    },
                    &args([("effect", plugin.kind.label())]),
                );

                // Which side of the fader an effect sits on is marked the same
                // way the editor marks it, because it is the same fact: a slot
                // that is red here is the slot that is red there.
                let side = if plugin.post_fader {
                    "post-fader"
                } else {
                    "pre-fader"
                };

                let ondragstart = link.callback(move |event: DragEvent| {
                    // A drag that carries nothing never starts in Firefox.
                    if let Some(transfer) = event.data_transfer() {
                        transfer.set_effect_allowed("move");
                        _ = transfer.set_data("text/plain", "effect");
                    }

                    Msg::ChainDragStart(id)
                });

                let ondragend = link.callback(|_: DragEvent| Msg::ChainDragEnd);

                html! {
                    <chain-slot
                        key={format!("{id}")}
                        class={classes!(
                            side,
                            (!enabled).then_some("bypassed"),
                            (self.chain_drag == Some(id)).then_some("dragging"),
                        )}
                        {title}
                        draggable="true"
                        onclick={onopen}
                        {ondragstart}
                        {ondragend}
                    >
                        <span class="chain-power icon power" onclick={onpower} />
                        <span class="chain-name">{plugin.kind.tag()}</span>
                    </chain-slot>
                }
            };

            // One addressable gap in the rail. Closed to a hairline until
            // something is being carried, then opening under the pointer, the
            // same gesture the editor's chain uses, in the width a strip has.
            let zone = |insertion: Insertion, position: u32| {
                let link = link;

                let ondragover = link.callback(move |event: DragEvent| {
                    // Without this the browser refuses the drop outright; and
                    // without stopping it the strip beneath would take the
                    // hover as an offer to reorder the whole strip.
                    event.prevent_default();
                    event.stop_propagation();

                    if let Some(transfer) = event.data_transfer() {
                        transfer.set_drop_effect("move");
                    }

                    Msg::ChainHoverDrop(insertion, position)
                });

                let ondragleave =
                    link.callback(move |_: DragEvent| Msg::ChainLeaveDrop(insertion, position));

                let ondrop = link.callback(move |event: DragEvent| {
                    event.prevent_default();
                    event.stop_propagation();
                    Msg::ChainDrop(insertion, position)
                });

                html! {
                    <chain-drop
                        class={classes!(
                            if insertion.is_post_fader() { "post-fader" } else { "pre-fader" },
                            (self.chain_over == Some((insertion.to_chain(), position)))
                                .then_some("target"),
                        )}
                        {ondragover}
                        {ondragleave}
                        {ondrop}
                    />
                }
            };

            // The fader is drawn where it sits in the signal, so a chain reads
            // top to bottom as the audio runs through it. A route has no chain
            // to sit in the middle of, and the rail is then just the marker,
            // which is still true, and still leaves every strip on the surface
            // with its fader at the same height.
            let fader = html! {
                <chain-slot class="chain-fader" title={self.l10n.text("strip-chain-fader-hint")}>
                    <span class="icon adjustments-vertical" />
                    <span class="chain-name">{self.l10n.text("strip-chain-fader")}</span>
                </chain-slot>
            };

            // Each side of the fader is its own run, and a gap either end of
            // every slot in it: dropping into the gap below the last pre-fader
            // slot and into the one above the first post-fader slot are two
            // different moves, so the fader has one on each side of it.
            let mut rail = Vec::new();

            for (insertion, post_fader) in
                [(Insertion::PreFader, false), (Insertion::PostFader, true)]
            {
                if post_fader {
                    rail.push(fader.clone());
                }

                let mut position = 0;

                for plugin in ctx
                    .props()
                    .chain
                    .iter()
                    .filter(|p| p.post_fader == post_fader)
                {
                    rail.push(zone(insertion, position));
                    rail.push(slot(plugin));
                    position += 1;
                }

                rail.push(zone(insertion, position));
            }

            html! {
                <chain class={classes!(self.chain_drag.is_some().then_some("dragging"))}>
                    { for rail }
                </chain>
            }
        };

        // Generate data-test attributes for slider root based on control target
        let data_target_type = match ctx.props().control_target {
            Some(ControlTarget::Port { .. }) => "port",
            Some(ControlTarget::BusInput { .. }) => "bus-input",
            Some(ControlTarget::Bus { .. }) => "bus",
            Some(ControlTarget::Dca { .. }) => "dca",
            _ => "unknown",
        };

        // A bus is the one strip in its group that everything else in the group
        // passes through, so it is tinted apart from them rather than being
        // told apart by reading the labels. A DCA is tinted for the opposite
        // reason: nothing passes through it at all.
        let classes = classes!(
            format!("slider-{}", ctx.props().channels),
            match ctx.props().reorder {
                Some(Reorder::Source) => Some("slider-dragging"),
                Some(Reorder::Target) => Some("slider-drop"),
                Some(Reorder::Idle) | None => None,
            }
        );

        let onmousedown = Callback::from({
            let link = link.clone();

            move |e: MouseEvent| {
                const LIMIT: f32 = 30.0;

                let slider: HtmlInputElement = e.target_unchecked_into();

                // The two fader positions worth hitting exactly are unity and
                // silence, and neither is easy to drag onto. A modifier click
                // jumps straight to one: shift for unity, ctrl to silence. Both
                // suppress the drag the click would otherwise begin.
                let snap = if e.shift_key() {
                    Some(gain::UNARY)
                } else if e.ctrl_key() {
                    Some(0)
                } else {
                    None
                };

                if let Some(value) = snap {
                    e.prevent_default();
                    link.send_message(Msg::SetInput(value));
                    return;
                }

                let value = slider.value();
                let min = slider.min();
                let max = slider.max();

                let (Ok(value), Ok(min), Ok(max)) = (
                    str::parse::<f32>(&value),
                    str::parse::<f32>(&min),
                    str::parse::<f32>(&max),
                ) else {
                    return;
                };

                let client_height = slider.client_height() as f32;
                let offset_y = client_height - e.offset_y() as f32;
                let at = client_height * (value - min) / (max - min);

                if offset_y > at + LIMIT {
                    e.prevent_default();
                }
            }
        });

        // One name per strip, and it is the name of the thing being worked: the
        // port for an input or an output, the bus for a bus strip. A route
        // feeding a bus is named after its source, which is the only case where
        // the name alone is ambiguous, so that one is marked and says what it
        // is.
        //
        // The name doubles as the strip's drag handle. It is the one part of a
        // strip that is not itself a control, so a drag started here cannot be
        // confused with a drag of the fader or a knob.
        let ports = {
            let name = ctx.props().name.clone();

            let mut title = match &ctx.props().feeds {
                Some(bus) => self.l10n.msg(
                    "strip-name-feeding",
                    &args([("name", name.as_str()), ("bus", bus.as_str())]),
                ),
                None => name.clone(),
            };

            // Only a surface that has been unlocked can be rearranged, so the
            // name only offers it when it is actually a handle.
            let movable = ctx.props().reorder.is_some();

            if movable {
                title.push_str(&self.l10n.text("strip-name-drag"));
            }

            let draggable = movable.then_some("true");

            let ondragstart = {
                let ondragstart = ctx.props().ondragstart.clone();
                let name = name.clone();

                Callback::from(move |e: DragEvent| {
                    // A drag that carries nothing never starts in Firefox, so
                    // the strip puts its name on the transfer. The drop is
                    // resolved from what the mixer knows rather than read back
                    // off this, which is only here to make the drag legal.
                    if let Some(data) = e.data_transfer() {
                        data.set_effect_allowed("move");
                        _ = data.set_data("text/plain", &name);
                    }

                    ondragstart.emit(());
                })
            };

            let ondragend = ctx.props().ondragend.reform(|_: DragEvent| ());

            html! {
                <port {title} {draggable} {ondragstart} {ondragend} style={ctx.props().style.port_style()}>
                    if ctx.props().feeds.is_some() {
                        <span class="icon arrow-down-circle" style={ctx.props().style.icon_style()} />
                    }

                    <span>{name}</span>
                </port>
            }
        };

        // A strip is a drop target over its whole area, not just its handle:
        // the name is a small thing to aim a drag at, and the strip beneath it
        // is unambiguously the place being pointed to. A strip that cannot be
        // reordered takes no listeners at all, so the browser refuses a drop on
        // it rather than swallowing one, and neither does one whose own rail is
        // mid-drag, or carrying an effect across the strip would read as an
        // offer to move the strip.
        let (ondragover, ondrop) = match ctx.props().reorder.filter(|_| self.chain_drag.is_none()) {
            Some(_) => {
                let ondragover = {
                    let ondragover = ctx.props().ondragover.clone();

                    Callback::from(move |e: DragEvent| {
                        // Without this the browser refuses the drop outright.
                        e.prevent_default();

                        if let Some(data) = e.data_transfer() {
                            data.set_drop_effect("move");
                        }

                        ondragover.emit(());
                    })
                };

                let ondrop = {
                    let ondrop = ctx.props().ondrop.clone();

                    Callback::from(move |e: DragEvent| {
                        e.prevent_default();
                        ondrop.emit(());
                    })
                };

                (Some(ondragover), Some(ondrop))
            }
            None => (None, None),
        };

        // Pressing the readout and double-clicking the fader are the same
        // gesture: put it back to unity. The fader carries it because that is
        // where the hand already is, and because every other console offers it
        // there. The first click of the pair has moved the fader by then, so
        // what the second one undoes is its own overshoot as much as the
        // original position.
        let unary_gain = ctx
            .link()
            .callback(|_: MouseEvent| Msg::SetInput(gain::UNARY));
        let gain_display = format!(
            "{} dB",
            gain::to_db(gain::to_gain(self.gain.get(), &gain::SLIDER_STEPS))
        );

        // Trim exists only at the head of an input port's strip, and balance
        // only where there are two channels to sit between. A knob that does not
        // apply is not drawn: see `signal` on the props for why alignment is the
        // rail's job rather than every control's.
        let trim = ctx.props().trim.map(|value| {
            html! {
                <Rotary
                    name={self.l10n.text("strip-trim")}
                    label={self.l10n.text("strip-trim-label")}
                    readout={Readout::TrimDb}
                    value={gain::trim_from_gain(value)}
                    min={gain::TRIM_MIN}
                    max={gain::TRIM_MAX}
                    // A tenth of a dB per notch is too fine to aim with, so the
                    // wheel steps whole dB, and two tenths on the fine pass.
                    step={10}
                    disabled={ctx.props().disabled}
                    onchange={link.callback(Msg::SetTrim)} />
            }
        });

        let balance = ctx.props().balance.map(|value| {
            html! {
                <Rotary
                    name={self.l10n.text("strip-balance")}
                    label={self.l10n.text("strip-balance-label")}
                    readout={Readout::Balance}
                    value={gain::balance_from_value(value)}
                    min={gain::BALANCE_MIN}
                    max={gain::BALANCE_MAX}
                    disabled={ctx.props().disabled}
                    onchange={ctx.props().onbalance.reform(gain::balance_to_value)} />
            }
        });

        // The row goes with them: two knobs, one knob, or nothing at all.
        let knobs = (trim.is_some() || balance.is_some()).then(|| {
            html! {
                <knobs>
                    {trim}
                    {balance}
                </knobs>
            }
        });

        // Which groups a strip is in and which DCAs ride it are *settings*, and
        // are read in the strip's own edit window with everything else that is
        // decided once. They sat here, one row each, costing every strip on the
        // surface that height for a reminder that only matters while the
        // assignment is being made.
        //
        // Only while the surface is unlocked, which is what `reorder` says: the
        // same state that lets a strip be dragged out of its place lets it be
        // taken off the surface entirely. At the very top, above the name, so
        // that a row of strips has its destructive control in one line well away
        // from the faders and the mutes underneath.
        let remove = ctx
            .props()
            .onremove
            .as_ref()
            .filter(|_| ctx.props().reorder.is_some())
            .map(|_| {
                let name = ctx.props().name.clone();

                html! {
                    <remove
                        ref={self.remove_anchor.clone()}
                        data-test="strip-remove"
                        class={classes!(self.confirm_remove.then_some("active"))}
                        title={self.l10n.msg(
                            "strip-remove-hint",
                            &args([("name", name.as_str())]),
                        )}
                        onclick={link.callback(|_: MouseEvent| Msg::ArmRemove(true))}
                    >
                        <span class="icon trash" />
                    </remove>
                }
            });

        // Whether this view draws the strip at all. Sits beside the remove
        // button rather than above it: the same shape `states` gives mute and
        // solo, and for the same reason — two presses about whether this strip
        // is on the surface at all belong on one row, not on one each.
        let visibility = ctx.props().shown.map(|shown| {
            let onshown = ctx.props().onshown.reform(move |_: MouseEvent| !shown);

            html! {
                <strip-shown
                    data-test="strip-shown"
                    class={classes!((!shown).then_some("hidden"))}
                    title={self.l10n.text(if shown {
                        "strip-hide-hint"
                    } else {
                        "strip-show-hint"
                    })}
                    aria-pressed={shown.to_string()}
                    onclick={onshown}
                >
                    <span class={classes!("icon", if shown { "eye" } else { "eye-slash" })} />
                </strip-shown>
            }
        });

        // Taking the strip off the surface and taking it out of this view are
        // one row, and it is absent entirely when the strip offers neither.
        let tools = (visibility.is_some() || remove.is_some()).then(|| {
            html! {
                <strip-tools>
                    {visibility}
                    {remove}
                </strip-tools>
            }
        });

        let link_button = ctx.props().linked.map(|linked| {
            let onlinked = ctx.props().onlinked.reform(move |_: MouseEvent| !linked);

            html! {
                <strip-link
                    data-test="strip-link"
                    class={classes!(linked.then_some("active"))}
                    title={self.l10n.text(if linked {
                        "strip-unlink-hint"
                    } else {
                        "strip-link-hint"
                    })}
                    aria-pressed={linked.to_string()}
                    onclick={onlinked}
                >
                    <span class={classes!("icon", if linked { "check" } else { "plus" })} />
                </strip-link>
            }
        });

        let confirm = self.confirm_remove.then(|| {
            let name = ctx.props().name.clone();

            html! {
                <ContextMenu
                    icon="trash"
                    prompt={self.l10n.text("strip-remove-prompt")}
                    anchor={self.remove_anchor.clone()}
                    on_close={link.callback(|()| Msg::ArmRemove(false))}
                >
                    <p class="form-hint">
                        {self.l10n.msg(
                            "strip-remove-cascade",
                            &args([("name", name.as_str())]),
                        )}
                    </p>
                    <button
                        class="btn btn-danger"
                        data-test="strip-remove-confirm"
                        onclick={link.callback(|_: MouseEvent| Msg::ConfirmRemove)}
                    >
                        <span class="icon trash" />
                        <span>{self.l10n.text("strip-remove")}</span>
                    </button>
                </ContextMenu>
            }
        });

        html! {
            <>
            <slider data-test="slider" data-target-type={data_target_type} class={classes} {ondragover} {ondrop}>
                {ports}
                {link_button}
                {tools}

                // What the strip *is* and where it is *wired*, as a pair. Both
                // open a window about this strip, so they are read together and
                // drawn together — a row each would be two rows spent saying the
                // same thing twice.
                <windows>
                    {config}
                    {routes}
                </windows>

                {sources}
                {plugins}
                {chain}

                // Two knobs on one row rather than two labelled sliders on
                // four.
                {knobs}

                // Mute and solo are one decision each and are read as a pair,
                // so they sit as a pair, initialled.
                <states>
                    <mute
                        class={mute_classes}
                        data-test="mute"
                        title={self.l10n.text("strip-mute")}
                        onclick={onmute}
                    >
                        {self.l10n.text("strip-mute-label")}
                    </mute>
                    <solo
                        class={solo_classes}
                        data-test="solo"
                        title={self.l10n.text("strip-solo")}
                        onclick={onsolo}
                    >
                        {self.l10n.text("strip-solo-label")}
                    </solo>
                </states>

                <span
                    class="gain-value clickable"
                    title={self.l10n.text("strip-gain-unity")}
                    onclick={unary_gain.clone()}
                >
                    {gain_display}
                </span>

                <controls>
                    // The meter stays even on a strip with nothing passing
                    // through it, dimmed. It is a reading rather than a control:
                    // removing it would take the fader's own scale with it, and
                    // a fader is read against its meter.
                    <Meter
                        sample_source={ctx.props().sample_source}
                        channel={0}
                        class={classes!((!signal).then_some("unavailable"))} />

                    <input
                        ref={&self.node}
                        class="thumb"
                        type="range"
                        min="0"
                        max={MAX_STRING}
                        disabled={ctx.props().disabled}
                        ondblclick={unary_gain}
                        {onwheel}
                        {oninput}
                        {onchange}
                        {onmousedown} />

                    if ctx.props().channels > 1 {
                        <Meter sample_source={ctx.props().sample_source} channel={1} />
                    }
                </controls>

                // The analyzer reads what the meter beside the fader reads, so
                // its toggle sits under them rather than up among the controls
                // that shape the signal on the way in.
                if signal {
                    <analyze
                        class={analyze_classes}
                        data-test="analyze"
                        title={self.l10n.text("strip-analyze")}
                        onclick={onanalyze}
                    >
                        <span class="icon chart-bar" />
                    </analyze>
                } else {
                    <analyze class="unavailable">
                        <span class="icon chart-bar" />
                    </analyze>
                }
            </slider>

            {confirm}
            </>
        }
    }
}

/// Push an owned position into a range element.
///
/// A range input's DOM value does not follow its `value` attribute once the
/// user has touched it, so every control on the strip is driven imperatively.
fn sync(node: &NodeRef, value: impl ToString) {
    let Some(input) = node.cast::<HtmlInputElement>() else {
        return;
    };

    let value = value.to_string();

    // Writing a value the element already holds is not free: it moves the
    // thumb, and doing that under a pointer that is dragging it interrupts the
    // drag.
    if input.value() != value {
        input.set_value(&value);
    }
}
