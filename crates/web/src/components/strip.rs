use std::rc::Rc;

use api::{ChainHost, ControlTarget, Insertion, PluginId, PluginKind, Polarity, Style, Transfer};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{
    Meter, PluginPicker, Readout, Rotary, SampleSource, fader_toggle, insertion_toggle, tap_glyph,
};
use crate::gain;
use crate::knob::Knob;
use crate::l10n::{L10n, args};
use crate::ui::{Carried, Carry, ContextMenu, Over};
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
    /// The carry itself is shared (see [`Carry`]); what a gap is *over* is not,
    /// because only the rail under the pointer redraws for it.
    ChainDragStart(PluginId),
    ChainDragEnd,
    ChainHoverDrop(Over),
    ChainLeaveDrop(Insertion, u32),
    ChainDrop(Over),
    /// The shared carry changed: something was picked up or put down, anywhere.
    SetCarry(Carry),
    /// Ask which effect goes in one of the rail's gaps, or drop the question.
    /// The gap is the answer to *where* — asked and answered by the same press,
    /// which is what a `+` sitting in the gap means.
    OpenAdd(Option<(Insertion, u32)>),
    /// Put the picked effect wherever [`Msg::OpenAdd`] was aimed.
    Add(PluginKind),
    /// Open or dismiss this strip's removal prompt.
    ArmRemove(bool),
    /// Remove this strip, having been asked twice.
    ConfirmRemove,
    /// Open or dismiss the menu of points this strip's meter can read at.
    OpenMeter(bool),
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
    pub(crate) sample_source: SampleSource,
    /// How many channels the target has, one meter each: a stereo port or bus
    /// route shows a pair of meters beside this single fader.
    #[prop_or(1)]
    pub(crate) channels: usize,
    #[prop_or_default]
    pub(crate) mute: bool,
    #[prop_or_default]
    pub(crate) solo: bool,
    /// Whether spectrum analysis is enabled for this strip's target.
    #[prop_or_default]
    pub(crate) analyze: bool,
    /// Whether a signal actually passes through this strip.
    ///
    /// A DCA is the one that none does: it moves other faders and carries
    /// nothing itself, so it has no level to meter and nothing to analyze. A
    /// control that cannot act is *removed* rather than drawn inert: a button
    /// that does nothing still asks to be read, and a row of strips is quicker
    /// to read across when what is on one is what it can do. Alignment is kept
    /// by the chain rail instead, which expands to take up whatever the missing
    /// controls would have, so every fader on the surface still starts and ends
    /// at the same height.
    #[prop_or(true)]
    pub(crate) signal: bool,
    /// The target's input trim, as a linear gain, when it has one. Only an
    /// input port does: trim is the head of a capture channel strip.
    #[prop_or_default]
    pub(crate) trim: Option<f32>,
    /// The target's balance, when it has one. Only a stereo target does.
    #[prop_or_default]
    pub(crate) balance: Option<f32>,
    /// Which of the target's channels are inverted, when it is something that
    /// can invert them. Only an input port is: polarity sits at the head of a
    /// capture strip beside the trim, and nothing else here has a head.
    #[prop_or_default]
    pub(crate) polarity: Option<Polarity>,
    #[prop_or_default]
    pub(crate) ongain: Callback<f32>,
    /// Fired when the trim knob moves, with the desired linear gain.
    #[prop_or_default]
    pub(crate) ontrim: Callback<f32>,
    /// Fired when the balance knob moves, with the desired balance.
    #[prop_or_default]
    pub(crate) onbalance: Callback<f32>,
    /// Fired when a polarity button is pressed, with the channel and whether it
    /// should now be inverted.
    #[prop_or_default]
    pub(crate) onpolarity: Callback<(usize, bool)>,
    #[prop_or_default]
    pub(crate) onmute: Callback<bool>,
    #[prop_or_default]
    pub(crate) onsolo: Callback<bool>,
    /// Fired when the analysis toggle is clicked, with the desired state.
    #[prop_or_default]
    pub(crate) onanalyze: Callback<bool>,
    /// Where this strip's meter and analyzer tap its signal, when it has one to
    /// place. `None` for a strip with nothing passing through it to be read at
    /// any point — a DCA — where the button is removed rather than drawn inert.
    ///
    /// It is set here as well as in the strip's own edit window, because it is
    /// read here: the point a meter taps is the difference between a fader that
    /// looks right and one that looks wrong, so being able to move it without
    /// leaving the surface is being able to answer that question where it is
    /// asked.
    #[prop_or_default]
    pub(crate) meter: Option<Insertion>,
    /// Whether this strip has chains for a tap to sit either side of, and so
    /// whether it offers four points or the two fader-relative ones. A send has
    /// no chain of its own; see [`crate::components::insertion_toggle`].
    #[prop_or_default]
    pub(crate) meter_effects: bool,
    /// Fired when a point is picked from the meter menu.
    #[prop_or_default]
    pub(crate) onmeter: Callback<Insertion>,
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
    /// Fired when an effect is dropped into this rail: what was carried and
    /// where it came from, the side of the fader it landed on, its position
    /// within that side, and whether it moves or is copied.
    ///
    /// Where it *lands* is this strip's own host, so it is not restated here.
    #[prop_or_default]
    pub(crate) onpluginplace: Callback<(Carried, Insertion, u32, Transfer)>,
    /// Fired when an effect is to be added to one of the rail's gaps, named the
    /// same way a drop names one.
    #[prop_or_default]
    pub(crate) onpluginadd: Callback<(PluginKind, Insertion, u32)>,
    /// Whether the surface this strip is on is unlocked.
    ///
    /// The rail shows where an effect could go only while it is, for the reason
    /// everything else behind that lock is behind it: it is a change nobody
    /// makes mid-mix, and the gaps opening to hold a `+` move every slot below
    /// them — on a surface that is otherwise only *read*, a rail that changes
    /// shape is a rail that cannot be read across. Dragging an effect already
    /// in the chain is not gated: that is a gesture, and it says what it is
    /// doing while it is happening.
    #[prop_or_default]
    pub(crate) editing: bool,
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
/// This exists to answer `Strip::changed`, and it earns its keep by being built
/// from an exhaustive destructure of [`Props`]. What it replaced was a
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
    /// Where the meter reads, how many points it may be moved to, whether the
    /// surface is unlocked, and which channels are inverted. A group of its own
    /// rather than more members of `more`: the standard library stops
    /// implementing `PartialEq` for tuples at twelve, so the one above is full.
    tap: (
        &'a Option<Insertion>,
        &'a bool,
        &'a bool,
        &'a Option<Polarity>,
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
            sample_source,
            channels,
            mute,
            solo,
            analyze,
            signal,
            trim,
            balance,
            polarity,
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
            editing,
            meter,
            meter_effects,
            control_target,
            // Rebuilt every render, so never equal, so never a reason to redraw.
            ongain: _,
            onmeter: _,
            ontrim: _,
            onbalance: _,
            onpolarity: _,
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
            onpluginplace: _,
            onpluginadd: _,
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
            tap: (meter, meter_effects, editing, polarity),
            control_target,
        }
    }
}

/// One pressable block on a strip, and the whole of what one is.
///
/// Every button here is the same object — a block an input tall, centred,
/// rounded, and tinted by what it does. What differs between the config button,
/// the mute, the removal and the rest is a colour and a glyph, so that is all
/// each one states: the `purpose` class is what the stylesheet tints from, and
/// the shape is written once. Ten separate elements said the same geometry ten
/// times and could disagree about it in nine ways.
struct Block {
    /// The class the stylesheet tints and the reader tells them apart by.
    purpose: &'static str,
    /// The `data-test` a browser test finds it with. The class would do, but a
    /// class is a styling decision and can be restyled out from under a test.
    test: &'static str,
    title: AttrValue,
    /// The glyph, for a button whose whole label is one. `None` for the three
    /// that spell themselves out: mute, solo, and FX with its count.
    icon: Option<&'static str>,
    /// Whatever is inside it, for the buttons that are not a bare glyph.
    body: Html,
    /// Lit, because what it switches is on.
    active: bool,
    /// Whether being lit means being *pressed*, which is a narrower thing: a
    /// button that switches something says so to a screen reader, and one that
    /// opens a window or arms a prompt does not, however it is drawn.
    toggle: bool,
    /// Present but with nothing to act on, so drawn and not pressable.
    unavailable: bool,
    /// Pressed only when there is something behind it. Absent for the marker
    /// that is only ever read.
    onclick: Option<Callback<MouseEvent>>,
    /// Set when the block itself needs holding onto — the removal prompt hangs
    /// off its own button.
    anchor: Option<NodeRef>,
    /// A class beyond the purpose and the states above, for the one button
    /// whose glyph carries its own colour.
    extra: Option<&'static str>,
}

impl Block {
    fn new(purpose: &'static str, test: &'static str, title: impl Into<AttrValue>) -> Self {
        Self {
            purpose,
            test,
            title: title.into(),
            icon: None,
            body: Html::default(),
            active: false,
            toggle: false,
            unavailable: false,
            onclick: None,
            anchor: None,
            extra: None,
        }
    }

    fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    fn body(mut self, body: Html) -> Self {
        self.body = body;
        self
    }

    /// Lit, without claiming to be a switch. The removal button uses this: it
    /// stays lit while its prompt is up, which is not the same as being on.
    fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Lit, and a switch: drawn the same and said aloud as pressed.
    fn pressed(mut self, pressed: bool) -> Self {
        self.active = pressed;
        self.toggle = true;
        self
    }

    fn unavailable(mut self, unavailable: bool) -> Self {
        self.unavailable = unavailable;
        self
    }

    fn onclick(mut self, onclick: Callback<MouseEvent>) -> Self {
        self.onclick = Some(onclick);
        self
    }

    fn anchor(mut self, anchor: NodeRef) -> Self {
        self.anchor = Some(anchor);
        self
    }

    fn extra(mut self, extra: &'static str) -> Self {
        self.extra = Some(extra);
        self
    }

    fn render(self) -> Html {
        let Self {
            purpose,
            test,
            title,
            icon,
            body,
            active,
            toggle,
            unavailable,
            onclick,
            anchor,
            extra,
        } = self;

        html! {
            <block
                ref={anchor.unwrap_or_default()}
                class={classes!(
                    purpose,
                    extra,
                    active.then_some("active"),
                    unavailable.then_some("unavailable"),
                )}
                data-test={test}
                aria-pressed={toggle.then(|| active.to_string())}
                {title}
                {onclick}
            >
                if let Some(icon) = icon {
                    <span class={classes!("icon", icon)} />
                }
                {body}
            </block>
        }
    }
}

/// A run of blocks across one line of a strip.
///
/// Every row on a strip is the same row: the blocks in it share the width
/// between them, whether there are two of them or one. It is a row even for a
/// single block so that a strip carrying one is exactly as tall there as a
/// strip carrying two, which is the whole reason a row of strips can be read
/// across at all.
fn row(blocks: impl IntoIterator<Item = Block>) -> Html {
    let blocks = blocks.into_iter().map(Block::render).collect::<Vec<_>>();

    if blocks.is_empty() {
        return Html::default();
    }

    html! {
        <row>{for blocks}</row>
    }
}

pub(crate) struct Strip {
    node: NodeRef,
    /// The fader position under the hand. It answers to the pointer first and
    /// to the server second; see [`Knob`]. The knobs beside it own theirs the
    /// same way, so there is nothing of theirs here.
    gain: Knob<u32>,
    /// What is being carried, anywhere on the surface, and which of *this*
    /// rail's gaps it is over.
    ///
    /// The carry is shared because a drop lands on the destination and only the
    /// source knows what was picked up; see [`Carry`]. What it is over stays
    /// here, because the pointer is over one rail and that is the only one with
    /// anything to redraw.
    carry: Carry,
    _carry_handle: ContextHandle<Carry>,
    chain_over: Option<Over>,
    /// The gap an effect is being picked for, and the element the menu hangs
    /// off — one anchor, because one gap is ever being added to and the ref is
    /// on that gap for as long as that holds. Local for the same reason the
    /// removal prompt is: the menu belongs to *this* strip's own rail.
    chain_add: Option<(Insertion, u32)>,
    add_anchor: NodeRef,
    /// Whether this strip is asking whether to remove it. Local, and the prompt
    /// is drawn here too, because it hangs off *this* strip's own button — a
    /// menu owned by the surface would need a handle on every button on it to
    /// know where to put itself.
    confirm_remove: bool,
    remove_anchor: NodeRef,
    /// Whether the meter's tap-point menu is up, and the button it hangs off.
    /// Local for the same reason the removal prompt is: it belongs to *this*
    /// strip's own button, and nothing outside the strip can say where that is.
    meter_open: bool,
    meter_anchor: NodeRef,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
}

impl Component for Strip {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (carry, _carry_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetCarry))
            .expect_throw("missing carry");

        Self {
            node: NodeRef::default(),
            gain: Knob::new(gain::from_gain(ctx.props().gain, &gain::FADER_STEPS)),
            carry,
            _carry_handle,
            chain_over: None,
            chain_add: None,
            add_anchor: NodeRef::default(),
            confirm_remove: false,
            remove_anchor: NodeRef::default(),
            meter_open: false,
            meter_anchor: NodeRef::default(),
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
                    .emit(gain::to_gain(input, &gain::FADER_STEPS));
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
            Msg::SetCarry(carry) => {
                // A carry that has ended takes this rail's hover with it: the
                // gap was only ever marked because something was over it, and
                // `dragleave` does not fire on the rail a drop landed in.
                if !carry.is_carrying() {
                    self.chain_over = None;
                }

                self.carry = carry;
                true
            }
            Msg::ChainDragStart(plugin_id) => {
                let Some(host) = ctx.props().chain_host else {
                    return false;
                };

                self.chain_over = None;
                self.carry.take_up(host, plugin_id);
                // The carry comes back as a context update, which is what
                // redraws this rail and every other.
                false
            }
            Msg::OpenAdd(gap) => {
                let gap = gap.map(|(insertion, position)| (insertion.to_chain(), position));

                if self.chain_add == gap {
                    return false;
                }

                self.chain_add = gap;
                true
            }
            Msg::Add(kind) => {
                let Some((insertion, position)) = self.chain_add.take() else {
                    return false;
                };

                ctx.props().onpluginadd.emit((kind, insertion, position));
                true
            }
            Msg::ChainDragEnd => {
                // Fires whether the drag was dropped or abandoned, so it is
                // what puts the carry down in either case.
                self.chain_over = None;
                self.carry.put_down();
                false
            }
            Msg::ChainHoverDrop(over) => {
                if !self.carry.is_carrying() {
                    return false;
                }

                if self.chain_over == Some(over) {
                    return false;
                }

                self.chain_over = Some(over);
                true
            }
            Msg::ChainLeaveDrop(insertion, position) => {
                let left = self
                    .chain_over
                    .is_some_and(|over| over.is_at(insertion, position));

                if !left {
                    return false;
                }

                self.chain_over = None;
                true
            }
            Msg::ChainDrop(over) => {
                // A gap can be dropped on by a *strip* being dragged past it as
                // well, which is not a move of anything in any rail.
                let Some(carried) = self.carry.get() else {
                    return false;
                };

                self.chain_over = None;
                self.carry.put_down();
                ctx.props().onpluginplace.emit((
                    carried,
                    over.insertion,
                    over.position,
                    over.transfer,
                ));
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
            Msg::OpenMeter(open) => {
                self.meter_open = open;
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
            .offer(gain::from_gain(ctx.props().gain, &gain::FADER_STEPS));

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

        let signal = ctx.props().signal;

        // Whether this view draws the strip at all, and whether the strip is
        // wired to whatever the mixer is showing the sends of. Both are about
        // the surface rather than the sound, so both sit above the name with the
        // removal button.
        let link_row = ctx.props().linked.map(|linked| {
            let onlinked = ctx.props().onlinked.reform(move |_: MouseEvent| !linked);

            Block::new(
                "link",
                "strip-link",
                self.l10n.text(if linked {
                    "strip-unlink-hint"
                } else {
                    "strip-link-hint"
                }),
            )
            .icon(if linked { "link" } else { "plus" })
            .pressed(linked)
            .onclick(onlinked)
        });

        let visibility = ctx.props().shown.map(|shown| {
            let onshown = ctx.props().onshown.reform(move |_: MouseEvent| !shown);

            let block = Block::new(
                "shown",
                "strip-shown",
                self.l10n.text(if shown {
                    "strip-hide-hint"
                } else {
                    "strip-show-hint"
                }),
            )
            .icon(if shown { "eye" } else { "eye-slash" })
            .pressed(shown)
            .onclick(onshown);

            // The eye of a hidden strip carries the warning colour itself rather
            // than the block being tinted: the strip beside it is already faded,
            // and tinting the button too would read as the button being the
            // thing that is wrong.
            if shown { block } else { block.extra("hidden") }
        });

        // Taking the strip off the surface. Only while the surface is unlocked,
        // which is what `reorder` says: the same state that lets a strip be
        // dragged out of its place lets it be taken off the surface entirely. At
        // the very top, above the name, so that a row of strips has its
        // destructive control in one line well away from the faders and the
        // mutes underneath.
        let remove = ctx
            .props()
            .onremove
            .as_ref()
            .filter(|_| ctx.props().reorder.is_some())
            .map(|_| {
                Block::new(
                    "remove",
                    "strip-remove",
                    self.l10n.msg(
                        "strip-remove-hint",
                        &args([("name", ctx.props().name.as_str())]),
                    ),
                )
                .icon("trash")
                .active(self.confirm_remove)
                .anchor(self.remove_anchor.clone())
                .onclick(link.callback(|_: MouseEvent| Msg::ArmRemove(true)))
            });

        // What the strip *is* and where it is *wired*, as a pair. Both open a
        // window about this strip, so they are read together and drawn together
        // — a row each would be two rows spent saying the same thing twice.
        //
        // The cog is the same icon the settings window is opened with, so "this
        // opens settings" looks the same wherever it appears. The routes button
        // wears the icon of the window it opens — an input's own patchbay, an
        // output's, or the routing matrix for a bus — because a button and the
        // thing it produces wearing different pictures is the button lying about
        // itself. Which of the three it is is the surface's to decide, so it
        // arrives as the icon rather than being worked out again here.
        let config = Block::new("config", "config", self.l10n.text("strip-config"))
            .icon("adjustments-vertical")
            .onclick(ctx.props().onconfig.reform(|_: MouseEvent| ()));

        let routes = ctx.props().routes_icon.map(|icon| {
            Block::new("routes", "routes", self.l10n.text("strip-routes"))
                .icon(icon)
                .onclick(ctx.props().onroutes.reform(|_: MouseEvent| ()))
        });

        // What feeds this strip, revealed where the inputs are. A bus has the
        // sends summed into it; a DCA has the strips it rides. Both are the same
        // press and the same place, but they are not the same sentence, so the
        // button says which it is — the DCA was describing itself as a bus.
        let sources = ctx.props().sources.map(|shown| {
            let dca = matches!(ctx.props().control_target, Some(ControlTarget::Dca { .. }));

            let title = self.l10n.text(match (dca, shown) {
                (true, true) => "strip-rides-hide",
                (true, false) => "strip-rides-show",
                (false, true) => "strip-sources-hide",
                (false, false) => "strip-sources-show",
            });

            Block::new("sources", "sources", title)
                .icon("view-columns")
                .pressed(shown)
                .onclick(ctx.props().onsources.reform(|_: MouseEvent| ()))
        });

        // A fader with no chain host has no inserts to open: a bus route is a
        // signal passing through, not somewhere processing can sit.
        let plugins = ctx.props().chain_host.map(|_| {
            let count = ctx.props().enabled_plugins;

            Block::new(
                "plugins",
                "plugins",
                self.l10n.msg("strip-fx", &args([("count", count)])),
            )
            .body(html! {
                <>
                    <span>{"FX"}</span>
                    <span class="plugin-count">{count}</span>
                </>
            })
            .pressed(ctx.props().plugins_open)
            .onclick(ctx.props().onplugins.reform(|_: MouseEvent| None))
        });

        // Mute and solo are one decision each and are read as a pair, so they
        // sit as a pair, initialled.
        let mute = ctx.props().mute;
        let solo = ctx.props().solo;

        let mute = Block::new("mute", "mute", self.l10n.text("strip-mute"))
            .body(html! { { self.l10n.text("strip-mute-label") } })
            .pressed(mute)
            .onclick(ctx.props().onmute.reform(move |_: MouseEvent| !mute));

        let solo = Block::new("solo", "solo", self.l10n.text("strip-solo"))
            .body(html! { { self.l10n.text("strip-solo-label") } })
            .pressed(solo)
            .onclick(ctx.props().onsolo.reform(move |_: MouseEvent| !solo));

        // The analyzer reads what the meter beside the fader reads, so its
        // toggle sits under them rather than up among the controls that shape
        // the signal on the way in. A strip nothing passes through keeps it,
        // unpressable, because the meter beside it is kept for the same reason.
        let analyze = ctx.props().analyze;

        let analyze = {
            let block = Block::new("analyze", "analyze", self.l10n.text("strip-analyze"))
                .icon("chart-bar")
                .pressed(analyze && signal)
                .unavailable(!signal);

            if signal {
                block.onclick(ctx.props().onanalyze.reform(move |_: MouseEvent| !analyze))
            } else {
                block
            }
        };

        // Where the meter and the analyzer beside it read. A strip with nothing
        // passing through it has no point to place, so the button is absent
        // rather than there and inert — the same rule every other control on a
        // strip follows.
        //
        // The glyph *is* the answer: each of the four draws the same strip —
        // fader, a star for that side's effects — and differs only in where the
        // caret marking the tap sits. So the button says where it currently
        // reads without being pressed, and the menu it opens is the same four
        // pictures with one of them lit.
        let meter = ctx.props().meter.map(|meter| {
            Block::new(
                "meter-tap",
                "meter-tap",
                self.l10n.msg(
                    "strip-meter-tap",
                    &args([("point", meter.label().to_owned())]),
                ),
            )
            .body(tap_glyph(meter))
            .active(self.meter_open)
            .anchor(self.meter_anchor.clone())
            .onclick(link.callback({
                let open = self.meter_open;
                move |_: MouseEvent| Msg::OpenMeter(!open)
            }))
        });

        // What a strip's signal runs through, in the order it runs through it.
        // Always on show: an effect nobody can see is one nobody remembers is
        // on, and the count on the FX button says how many without saying
        // which.
        let chain = if let Some(host) = ctx.props().chain_host {
            // The one being carried, if it came out of *this* rail. A copy is
            // not taken out of anything, so nothing is dimmed for one.
            let carried = self.carry.get();
            let lifted = carried.filter(|c| c.from == host).map(|c| c.plugin_id);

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
                    // `copyMove` rather than `move`, because holding shift over
                    // a gap is what turns this into a copy and the browser will
                    // not offer an effect the drag did not allow.
                    if let Some(transfer) = event.data_transfer() {
                        transfer.set_effect_allowed("copyMove");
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
                            (lifted == Some(id)).then_some("dragging"),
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
            //
            // It is also where an effect is *added*, which is the same fact
            // about the chain said twice and so the same element, at one size,
            // whichever of the two is going on. There is no separate add
            // control on a strip and no room for one — this is a column a few
            // characters wide with a fader under it.
            //
            // What reveals it is a *mode*, never a hover: the gaps opening move
            // every slot below them, and a rail that changes shape under the
            // pointer is one the eye cannot follow. The mode here is the
            // surface's own lock; see `Props::editing`.
            let adding = ctx.props().editing;

            let zone = |insertion: Insertion, position: u32| {
                let link = link;

                let ondragover = link.callback(move |event: DragEvent| {
                    // Without this the browser refuses the drop outright; and
                    // without stopping it the strip beneath would take the
                    // hover as an offer to reorder the whole strip.
                    event.prevent_default();
                    event.stop_propagation();

                    let over = Over::of(&event, insertion, position);

                    if let Some(data) = event.data_transfer() {
                        data.set_drop_effect(over.drop_effect());
                    }

                    Msg::ChainHoverDrop(over)
                });

                let ondragleave =
                    link.callback(move |_: DragEvent| Msg::ChainLeaveDrop(insertion, position));

                let ondrop = link.callback(move |event: DragEvent| {
                    event.prevent_default();
                    event.stop_propagation();
                    Msg::ChainDrop(Over::of(&event, insertion, position))
                });

                let picking = self.chain_add == Some((insertion.to_chain(), position));

                // Only while the surface is unlocked. Offered otherwise, it
                // would be a press that opens a menu in the middle of a mix.
                let onclick = adding.then(|| {
                    link.callback(move |event: MouseEvent| {
                        // The strip beneath would otherwise read the press as
                        // one on itself, the way it reads a hover as an offer
                        // to reorder.
                        event.stop_propagation();
                        Msg::OpenAdd(Some((insertion, position)))
                    })
                });

                let aimed = self
                    .chain_over
                    .filter(|over| over.is_at(insertion, position));

                html! {
                    <chain-drop
                        class={classes!(
                            if insertion.is_post_fader() { "post-fader" } else { "pre-fader" },
                            aimed.map(|_| "target"),
                            aimed
                                .filter(|over| over.transfer == Transfer::Copy)
                                .map(|_| "copying"),
                            picking.then_some("picking"),
                        )}
                        ref={picking.then(|| self.add_anchor.clone()).unwrap_or_default()}
                        title={adding.then(|| self.l10n.text("fx-add-here"))}
                        {ondragover}
                        {ondragleave}
                        {ondrop}
                        onclick={onclick.unwrap_or_default()}
                    >
                        if adding {
                            <span class="icon plus chain-add" aria-hidden="true" />
                        }
                    </chain-drop>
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

            // Anchored to the gap that was pressed, which is why the strip holds
            // the anchor rather than the surface: the surface would need a
            // handle on every gap of every rail on it to know where to put this.
            let picker = self.chain_add.map(|(insertion, _)| {
                html! {
                    <PluginPicker
                        anchor={self.add_anchor.clone()}
                        l10n={self.l10n.clone()}
                        {insertion}
                        on_close={link.callback(|()| Msg::OpenAdd(None))}
                        on_pick={link.callback(Msg::Add)}
                    />
                }
            });

            html! {
                <>
                    // Every rail opens while *anything* is being carried, not
                    // just the one it came out of: that is what makes the other
                    // strips somewhere to drop it.
                    <chain class={classes!(
                        self.carry.is_carrying().then_some("dragging"),
                        adding.then_some("adding"),
                    )}>
                        { for rail }
                    </chain>
                    {picker}
                </>
            }
        } else {
            // A strip with nowhere to put an effect still has the rail, empty.
            // It is what takes up the room the controls this strip does not
            // have would otherwise have filled, so a DCA beside a port ends up
            // with its fader at the same height rather than riding six pixels
            // above it. It offers no gaps, because there is nothing to drop
            // into and nothing to add to.
            html! { <chain class="empty" /> }
        };

        // What kind of thing this strip is working, for the browser tests and
        // for anything reading the page.
        let data_target_type = match ctx.props().control_target {
            Some(ControlTarget::Port { .. }) => "port",
            Some(ControlTarget::BusInput { .. }) => "bus-input",
            Some(ControlTarget::Bus { .. }) => "bus",
            Some(ControlTarget::Dca { .. }) => "dca",
            _ => "unknown",
        };

        let classes = classes!(match ctx.props().reorder {
            Some(Reorder::Source) => Some("dragging"),
            Some(Reorder::Target) => Some("drop-target"),
            Some(Reorder::Idle) | None => None,
        });

        let onmousedown = Callback::from({
            let link = link.clone();

            move |e: MouseEvent| {
                const LIMIT: f32 = 30.0;

                let fader: HtmlInputElement = e.target_unchecked_into();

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

                let value = fader.value();
                let min = fader.min();
                let max = fader.max();

                let (Ok(value), Ok(min), Ok(max)) = (
                    str::parse::<f32>(&value),
                    str::parse::<f32>(&min),
                    str::parse::<f32>(&max),
                ) else {
                    return;
                };

                let client_height = fader.client_height() as f32;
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
        // it rather than swallowing one — and neither does *any* strip while an
        // effect is in the air, since carrying one across the surface would
        // otherwise read as an offer to move whatever strip it passed over.
        // That is now every strip rather than only the rail it came from, which
        // is the whole point of the effect being able to leave its own strip.
        let (ondragover, ondrop) = match ctx.props().reorder.filter(|_| !self.carry.is_carrying()) {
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
            gain::to_db(gain::to_gain(self.gain.get(), &gain::FADER_STEPS))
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

        // The knobs take a row of their own, the same row everything else here
        // takes: two of them, one, or none at all.
        let knobs = (trim.is_some() || balance.is_some()).then(|| {
            html! {
                <row>
                    {trim}
                    {balance}
                </row>
            }
        });

        // One button per channel, above the trim, because polarity is the other
        // half of the head of the strip: both are corrections applied to the
        // signal as it arrives, ahead of the meter and of every route.
        //
        // One per channel rather than one for the port, because that is the
        // case the switch exists for — two mics on one source, one of them
        // arriving from a preamp that disagrees — and a pair flipped together
        // is the same pair.
        //
        // The glyph is the state rather than a lamp beside it: a circle with a
        // line through it for a channel that is being inverted, and one with a
        // level row of dots for one passing straight through. Read across a
        // surface, that is a shape per channel rather than a lit/unlit pair to
        // tell apart.
        let polarity = ctx.props().polarity.into_iter().flat_map(|polarity| {
            let channels = ctx.props().channels;
            let onpolarity = ctx.props().onpolarity.clone();
            let l10n = self.l10n.clone();

            (0..channels).map(move |channel| {
                let inverted = polarity.inverted(channel);

                let name = l10n.text(match (channels, channel) {
                    (1, _) => "strip-polarity-channel-mono",
                    (2, 0) => "strip-polarity-channel-left",
                    (2, 1) => "strip-polarity-channel-right",
                    _ => "strip-polarity-channel-n",
                });

                // A layout wider than a pair has no side to name, so the button
                // says which number it is instead.
                let name = if channels > 2 {
                    l10n.msg("strip-polarity-channel-n", &args([("index", channel + 1)]))
                } else {
                    name
                };

                let title = l10n.msg(
                    if inverted {
                        "strip-polarity-restore"
                    } else {
                        "strip-polarity-invert"
                    },
                    &args([("channel", name.as_str())]),
                );

                Block::new("polarity", "polarity", title)
                    .icon(if inverted {
                        "minus-circle"
                    } else {
                        "ellipsis-horizontal-circle"
                    })
                    .pressed(inverted)
                    .onclick(onpolarity.reform(move |_: MouseEvent| (channel, !inverted)))
            })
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

        // The points this strip's meter can be moved to, drawn with the same
        // toggles the edit window uses rather than a second set that could come
        // to disagree with them about which point is which.
        let meter_menu = ctx.props().meter.filter(|_| self.meter_open).map(|meter| {
            let on_change = ctx.props().onmeter.clone();

            html! {
                <ContextMenu
                    // The point the meter reads *now*, drawn with the same
                    // glyph the button that would move it there wears. A pin
                    // stood here, which says "a place" and not which one — and
                    // this menu is opened from a button already showing the tap,
                    // so the heading was the one picture on screen disagreeing
                    // with the rest.
                    glyph={tap_glyph(meter)}
                    // A prompt rather than a label: this is a heading over a
                    // list of points, not a question with an answer; see
                    // `plugin_picker`. The sentence that used to stand under it
                    // is behind the mark beside it, because the menu is as wide
                    // as its widest line and that line was the explanation
                    // rather than any of the points being chosen between.
                    prompt={self.l10n.text("strip-meter-tap-title")}
                    help={self.l10n.text(if ctx.props().meter_effects {
                        "config-meter-hint-effects"
                    } else {
                        "config-meter-hint"
                    })}
                    anchor={self.meter_anchor.clone()}
                    on_close={link.callback(|()| Msg::OpenMeter(false))}
                >
                    if ctx.props().meter_effects {
                        {insertion_toggle(meter, on_change)}
                    } else {
                        {fader_toggle(meter, on_change)}
                    }
                </ContextMenu>
            }
        });

        html! {
            <>
            <strip data-test="strip" data-target-type={data_target_type} class={classes} {ondragover} {ondrop}>
                {ports}
                {row(link_row)}
                {row(visibility.into_iter().chain(remove))}
                {row([config].into_iter().chain(routes))}
                {row(sources)}
                {row(plugins)}
                {chain}
                {row(polarity)}
                {knobs}
                {row([mute, solo])}

                <readout
                    class="clickable"
                    title={self.l10n.text("strip-gain-unity")}
                    onclick={unary_gain.clone()}
                >
                    {gain_display}
                </readout>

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

                // The bottom row: what is analyzed, and where both it and the
                // meter above read from. They share a row because they share the
                // point — moving the tap moves both.
                {row([analyze].into_iter().chain(meter))}
            </strip>

            {confirm}
            {meter_menu}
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
