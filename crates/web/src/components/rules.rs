//! The window where a link is written: the rule that says what one channel of
//! one livemix port connects to, and the ports it currently reaches.
//!
//! A link is a rule rather than a pair of names, so it names things that are
//! not there yet (an interface that is unplugged, a stream that has not
//! started), and that is exactly what makes it hard to write. Nothing about a
//! rule says whether it is *right*; only the graph can answer that, and only
//! right now. So the answer is beside the question: what the rule matches at
//! this moment is listed under it and re-evaluated on every keystroke, against
//! the same model and by the same [`Rule::is_match`] the server uses to decide
//! what to connect.
//!
//! The text is parsed on each keystroke and *sent* only when it is committed, on
//! blur or Enter. A rule that does not parse is not a rule, and a half-typed one
//! is the ordinary state of a field being typed into: sending it would be
//! writing `node.name ~ "^al` to the database and asking the audio backend what
//! it matches.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{Direction, GraphLinkId, MidiDeviceId, ParseRuleError, PortId, Rule, Span, Style};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::components::{Channel, Inspector, Note, SampleSource};
use crate::l10n::{L10n, args};
use crate::state::{Change, GraphLink, Listener};
use crate::ui::{GraphFilter, Help, OpenWindows, RulesFilter, WindowKind};

/// What one rule in this window *is*.
///
/// **Two stores, deliberately not one.** A graph link and a MIDI device are both
/// "a rule somebody edits here", and that is the whole of what they have in
/// common: a link is a row in the graph model with a channel, a direction and an
/// enable switch; a device is a `midi-device[…]` config row with a role, motors
/// and a sharing flag. Widening [`GraphLinkId`] to carry both, or moving
/// `MidiDevice` into `GraphLink` to make the types line up, would throw away
/// what a device *is* and buy a migration of every stored row.
///
/// So the window is honest about having two kinds, and this is the seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum RuleId {
    Link(GraphLinkId),
    Device(MidiDeviceId),
}

/// What one *section* of this window is about.
///
/// A channel of a port, or the control devices. Separate from [`RuleId`]
/// because the two answer different questions — what a section holds, versus
/// what a draft or an edit names — and keeping them narrow is what stops the
/// two stores bleeding into one another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleTarget {
    Channel(PortId, u32),
    Control,
}

impl RuleTarget {
    /// Which way livemix's own side of this faces.
    ///
    /// A control device is heard, so its section stands where an *input* does:
    /// the match list below a rule looks for the opposite side, and what a
    /// keyboard presents to the graph is an output. That is the same
    /// arithmetic a strip's port does, which is why it is stated once here
    /// rather than branched on at the point of use.
    fn direction(self, port: Direction) -> Direction {
        match self {
            RuleTarget::Channel(..) => port,
            RuleTarget::Control => Direction::Input,
        }
    }
}

pub(crate) enum Msg {
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    /// Narrow this window to one livemix port, or to the control devices.
    Filter(RuleTarget),
    /// A property was pressed in the inline inspector under one rule: narrow
    /// that rule by it.
    AddCondition(RuleId, String, String),
    /// Something this component reads moved.
    Changed,
    /// A keystroke in one rule's field. Held as a draft until it is committed,
    /// so that a re-broadcast cannot rewrite a field mid-word.
    Edit(RuleId, String),
    /// Commit whatever a field holds, on blur or on Enter. A rule that does not
    /// parse is left alone: the field goes on showing it and saying why.
    Commit(RuleId),
    /// Give up on a draft and go back to what the rule actually says.
    Revert(RuleId),
    SetEnabled(GraphLinkId, bool),
    /// Wire this rule again, whatever livemix believes it already wired.
    Reapply(GraphLinkId),
    Remove(RuleId),
    /// Add a rule to one channel of one port, or a device to the control
    /// section. It starts matching nothing, which is the only honest thing an
    /// empty rule can do.
    Add(RuleTarget),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Which rules to show: all of them, one port's, or the one rule a press on
    /// a patchbay cell named. What the window is showing rather than a setting
    /// on it; see [`RulesFilter`].
    #[prop_or_default]
    pub(crate) filter: RulesFilter,
}

pub(crate) struct Rules {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a listener is how you
    /// stop watching. The graph as well as the ports: the match list under every
    /// rule is a reading of the graph, so a device appearing has to redraw it.
    _ports: Listener<Change<PortId>>,
    _graph: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// What is being typed, per rule. Absent once the model is showing it back.
    drafts: BTreeMap<RuleId, String>,
}

impl Component for Rules {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

        Self {
            global,
            _global_handle,
            _ports,
            _graph,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            drafts: BTreeMap::new(),
        }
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
            Msg::Filter(target) => {
                // The same panel showing less rather than a second one beside
                // it, which is the same act as narrowing a links window to one
                // strip and is said by the same call: there is one rules window,
                // so asking to see part of what it is about navigates it.
                let filter = match target {
                    RuleTarget::Channel(port, _) => RulesFilter::port(port),
                    RuleTarget::Control => RulesFilter::Control,
                };

                self.open_windows.show(WindowKind::Rules(filter));

                false
            }
            Msg::AddCondition(id, key, value) => {
                // Built as a *rule* and then written out, rather than by
                // appending ` and …` to the text: the language is what a tree is
                // written as, so the tree is what is changed and the field is
                // told what it now says. Quoting, precedence and the flattening
                // of a run of `and` all come out of that for nothing, where a
                // string append would have to get each of them right, and would
                // get `a or b` wrong on the first press.
                let Some(current) = self.current_rule(id) else {
                    return false;
                };

                let narrowed = Rule::all([current, Rule::equals(key, value)]);

                self.drafts.remove(&id);
                self.set_rule(id, narrowed);
                true
            }
            Msg::Changed => {
                // Let go of a draft once the link is showing what it says, so a
                // rule edited from another browser is not held off the screen by
                // a field somebody typed into and left.
                let links = self.global.graph_links().borrow();
                let devices = self.devices();

                self.drafts.retain(|id, draft| match id {
                    RuleId::Link(id) => links
                        .get(id)
                        .is_some_and(|gl| gl.rule.to_string() != *draft),
                    RuleId::Device(id) => devices
                        .iter()
                        .find(|(had, _)| had == id)
                        .is_some_and(|(_, d)| d.rule.to_string() != *draft),
                });

                true
            }
            Msg::Edit(id, text) => {
                self.drafts.insert(id, text);
                // Redrawn, unlike the name fields elsewhere: what is under the
                // field is an answer to what is *in* it, and an error and a
                // match list that lagged a keystroke behind would be worse than
                // none. The field itself is given its value back unchanged, so
                // the caret stays where it is.
                true
            }
            Msg::Commit(id) => {
                let Some(draft) = self.drafts.get(&id) else {
                    return false;
                };

                let Ok(rule) = Rule::parse(draft) else {
                    return false;
                };

                self.drafts.remove(&id);
                self.set_rule(id, rule);
                true
            }
            Msg::Revert(id) => {
                self.drafts.remove(&id);
                true
            }
            Msg::SetEnabled(id, enabled) => {
                self.global.set_graph_link_enabled(id, enabled);
                true
            }
            // Nothing is drawn differently for it: what changes is out in the
            // graph, and the match list under the rule already says what is
            // wired once the server has answered.
            Msg::Reapply(id) => {
                self.global.reapply_graph_link(id);
                false
            }
            Msg::Remove(id) => {
                self.drafts.remove(&id);

                match id {
                    RuleId::Link(id) => {
                        // A window showing one rule has nothing left to show the
                        // moment that rule is deleted, so it widens to the port
                        // the rule was on. Read before the removal, since
                        // afterwards there is nothing left to ask which port
                        // that was.
                        if ctx.props().filter == RulesFilter::Link(id) {
                            let port = self
                                .global
                                .graph_links()
                                .borrow()
                                .get(&id)
                                .map(|gl| gl.port);

                            if let Some(port) = port {
                                self.open_windows
                                    .show(WindowKind::Rules(RulesFilter::port(port)));
                            }
                        }

                        self.global.remove_graph_link(id);
                    }
                    // **Retired, not deleted, and this is the second entry point
                    // that decision has to survive.** A mapping names its device
                    // by the identifier its row is keyed by, so dropping the row
                    // orphans every mapping learned against it — which is what
                    // used to happen, and what "remove it and add it back" cost
                    // the user. A rules view that deleted would undo that from
                    // somewhere nobody would think to look, which is exactly why
                    // marking lives behind one call rather than at each caller.
                    RuleId::Device(id) => self.retire_device(id),
                }

                true
            }
            Msg::Add(target) => {
                // Matching nothing, so that adding one connects nothing until
                // it has been written. The alternative, starting from a rule
                // that matches everything, would patch the whole graph into a
                // channel the moment the button was pressed — and, on a control
                // device, would name every keyboard on the machine at once.
                match target {
                    RuleTarget::Channel(port, channel) => {
                        self.global.add_graph_link(port, channel, Rule::never());
                    }
                    // A device row rather than a graph link, which is the whole
                    // reason this window has two kinds in it. Everything a
                    // device *is* beyond its rule — the role, the motors, the
                    // sharing — is the settings page's, so it starts at the
                    // same defaults naming one from there would give.
                    RuleTarget::Control => self.add_device(Rule::never()),
                }

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let filter = ctx.props().filter;

        let ports = self.global.ports().borrow();
        let graph_links = self.global.graph_links().borrow();

        // Where the window is showing one rule, which channel of which port that
        // is. Asked of the model rather than carried in the filter, because a
        // rule *is* on a channel of a port: two places saying so is one of them
        // saying it wrongly the moment a link is rewritten.
        //
        // A rule deleted from this very window widens it to the port that rule
        // was on (see `Msg::Remove`), so what is left here is one deleted from
        // somewhere else: it says what an empty window says, and the titlebar's
        // own button is what widens it.
        let only = match filter {
            RulesFilter::Link(id) => match graph_links.get(&id) {
                Some(gl) => Some((id, gl.port, gl.channel)),
                None => {
                    return html! {
                        <p class="config-empty">{self.l10n.text("rules-no-port")}</p>
                    };
                }
            },
            _ => None,
        };

        // One section per channel of every port in scope, whether or not it has
        // any rules: a channel with none is exactly where one is most likely to
        // be wanted, and a section that appeared only once something was in it
        // would be a channel with nowhere to press Add.
        let mut sections = ports
            .values()
            .filter(|p| match filter {
                RulesFilter::All => true,
                RulesFilter::Port(port) => p.id == port,
                // One rule is one channel of one port, so the port's other
                // channels are no more part of what was asked for than another
                // port's are.
                RulesFilter::Link(_) => only.is_some_and(|(_, port, _)| p.id == port),
                // Its own section and nothing else's.
                RulesFilter::Control => false,
            })
            .flat_map(|p| {
                // **Past the port's own width, as far as its rules reach.**
                //
                // A rule names a port and a channel, and narrowing a port keeps
                // the rules for the channels it lost — which is what makes
                // changing a topology and changing it back non-destructive. Left
                // at the current width, those rules were drawn nowhere at all:
                // still stored, still about to take effect the moment the port
                // widened again, and invisible in the one window that is about
                // rules.
                let present = p.channels().len();

                let named = graph_links
                    .values()
                    .filter(|gl| gl.port == p.id)
                    .map(|gl| gl.channel as usize + 1)
                    .max()
                    .unwrap_or(0);

                (0..present.max(named)).map(move |channel| {
                    let label = if channel < present {
                        p.channel_label(channel)
                    } else {
                        p.absent_channel_label(channel)
                    };

                    (
                        p.id,
                        channel as u32,
                        label,
                        p.direction,
                        p.style,
                        channel < present,
                    )
                })
            })
            .filter(|&(_, channel, ..)| only.is_none_or(|(_, _, on)| channel == on))
            .map(|(port, channel, label, direction, style, present)| {
                self.section(
                    ctx,
                    RuleTarget::Channel(port, channel),
                    &label,
                    direction,
                    style,
                    present,
                    &graph_links,
                    only.map(|(id, ..)| RuleId::Link(id)),
                )
            })
            .collect::<Vec<_>>();

        // **The control devices, as a section of this window rather than a
        // window of their own.** What names a MIDI device is a rule in the same
        // language, read against the same graph, and the machinery for writing
        // one is all here — parsed on the keystroke, committed on blur, with
        // what it matches listed underneath. A second view would be those
        // decisions made again, worse.
        //
        // Last, because the ports are what this window has always been about
        // and a section pushing them down would be the tail wagging the dog.
        // **Not when the port sections came out empty**, which is a desk with no
        // ports yet: that case says which press fills the window, and a control
        // section pushed in beside it would take that answer away by making the
        // window non-empty. Asking for the control devices *by name* still
        // reaches them, so nothing is unreachable — see the filter below.
        let no_ports = sections.is_empty();

        if filter == RulesFilter::Control || (filter == RulesFilter::All && !no_ports) {
            sections.push(self.control_section(ctx));
        }

        // Filtered to a port that is no longer there, or open before there are
        // any ports at all. Says which press fills it rather than drawing an
        // empty page, exactly as the edit window does.
        if sections.is_empty() {
            return html! {
                <p class="config-empty">{self.l10n.text("rules-no-port")}</p>
            };
        }

        html! {
            <div class="rows rules-page">
                <Note
                    text={self.l10n.text("rules-hint")}
                    detail={self.l10n.text("rules-hint-detail")}
                />
                {for sections}
            </div>
        }
    }
}

impl Rules {
    /// What a link's rule is *now*: the draft where one is being typed and
    /// parses, and what the link says otherwise.
    ///
    /// The draft first, because the matches shown under it are the draft's and a
    /// condition is added to the rule somebody is looking at.
    fn current_rule(&self, id: RuleId) -> Option<Rule> {
        if let Some(draft) = self.drafts.get(&id)
            && let Ok(rule) = Rule::parse(draft)
        {
            return Some(rule);
        }

        match id {
            RuleId::Link(id) => self
                .global
                .graph_links()
                .borrow()
                .get(&id)
                .map(|gl| gl.rule.clone()),
            RuleId::Device(id) => self
                .devices()
                .into_iter()
                .find(|(had, _)| *had == id)
                .map(|(_, device)| device.rule),
        }
    }

    /// Write a rule back, to whichever store the identifier names.
    fn set_rule(&self, id: RuleId, rule: Rule) {
        match id {
            RuleId::Link(id) => self.global.set_graph_link_rule(id, rule),
            RuleId::Device(id) => {
                self.edit_device(id, |device| {
                    if device.rule == rule {
                        return false;
                    }

                    device.rule = rule;
                    true
                });
            }
        }
    }

    /// Every MIDI device this desk holds, retired ones included.
    ///
    /// **Retired ones included**, because this window is where a rule is read
    /// and repaired: a device somebody retired is exactly one they may want to
    /// look at before restoring it, and hiding it here would mean the row
    /// existed but could not be found. What retirement changes is that nothing
    /// is listened to, which is the server's business and enforced there.
    fn devices(&self) -> Vec<(MidiDeviceId, api::MidiDevice)> {
        let mut devices = self
            .global
            .configs()
            .borrow()
            .iter()
            .filter_map(|(key, payload)| {
                Some((
                    api::MidiDevice::id_of(key)?,
                    api::MidiDevice::decode(payload)?,
                ))
            })
            .collect::<Vec<_>>();

        // By identifier, which is random — so the order means nothing and does
        // not move under somebody reading it when another device is named.
        devices.sort_by_key(|&(id, _)| id);
        devices
    }

    /// Read one device back, move it, and write the whole row.
    ///
    /// The same three steps the settings page's own editor takes, and for the
    /// same reason: a device is one stored value, so writing back a field of it
    /// would mean this window holding a second, partial idea of what a device
    /// is.
    fn edit_device(&self, id: MidiDeviceId, edit: impl FnOnce(&mut api::MidiDevice) -> bool) {
        let key = api::MidiDevice::key(id);

        let Some(mut device) = self
            .global
            .configs()
            .borrow()
            .get(&key)
            .and_then(api::MidiDevice::decode)
        else {
            return;
        };

        if !edit(&mut device) {
            return;
        }

        if let Some(payload) = device.encode() {
            self.global.set_config(key, payload, api::MidiDevice::SCOPE);
        }
    }

    /// Retire a device, which is what *remove* means here.
    ///
    /// See `Msg::Remove`: the row stays so that the mappings naming it keep
    /// resolving, and restoring it from the settings page brings them back.
    fn retire_device(&self, id: MidiDeviceId) {
        self.edit_device(id, |device| {
            if device.gone {
                return false;
            }

            device.gone = true;
            true
        });
    }

    /// Name a new device by a rule.
    fn add_device(&self, rule: Rule) {
        let device = api::MidiDevice {
            rule,
            // Unnamed, drawn by what the graph calls it — the settings page's
            // reasoning, and it holds here for the same reason: a copy of the
            // name would be a second one to keep in step.
            name: None,
            role: api::MidiRole::default(),
            feedback: false,
            advertise: false,
            gone: false,
        };

        if let Some(payload) = device.encode() {
            self.global.set_config(
                api::MidiDevice::key(MidiDeviceId::new(crate::ui::random_u64())),
                payload,
                api::MidiDevice::SCOPE,
            );
        }
    }

    /// The rules on one channel of one port, and the button that adds another.
    ///
    /// `only` is the one rule the window is narrowed to, which is the whole of
    /// what such a window shows: the section is still drawn, since a rule is
    /// read against the channel it is on, but the rules beside it are not what
    /// was asked for. Adding goes with them, and not because it would be
    /// difficult: a rule added here would be one the filter immediately hides,
    /// which is a button that appears to do nothing. Widening the window is one
    /// press away, in the titlebar where every filter is cleared.
    // Every argument is one axis of the grid or one thing drawn against it.
    // A struct would be the same list named twice, on a function with one
    // caller.
    #[allow(clippy::too_many_arguments)]
    fn section(
        &self,
        ctx: &Context<Self>,
        target: RuleTarget,
        label: &str,
        direction: Direction,
        style: Style,
        // Whether the port still has this channel; see the caller.
        present: bool,
        graph_links: &BTreeMap<GraphLinkId, GraphLink>,
        only: Option<RuleId>,
    ) -> Html {
        let RuleTarget::Channel(port, channel) = target else {
            return Html::default();
        };

        let rows = graph_links
            .iter()
            .filter(|(_, gl)| gl.port == port && gl.channel == channel)
            .filter(|&(&id, _)| only.is_none_or(|only| only == RuleId::Link(id)))
            .map(|(&id, gl)| {
                self.rule_row(ctx, RuleId::Link(id), &gl.rule, Some(gl.enabled), direction)
            })
            .collect::<Vec<_>>();

        let onadd = ctx.link().callback(move |_: MouseEvent| Msg::Add(target));

        let onfilter = ctx.link().callback(move |()| Msg::Filter(target));

        // The channel is drawn as the strip draws it (its own colours, in the
        // element the whole application uses for a port), because which strip a
        // rule is on is the first thing to know about it, and colour is how a
        // strip is picked out everywhere else.
        //
        // The arrow is the links window's own for that side, and the direction
        // is said in words beside it: a rule on an input reaches graph
        // *outputs*, and getting that backwards is the mistake this window
        // exists to prevent.
        let arrow = WindowKind::Graph(GraphFilter::side(direction)).icon();

        html! {
            <div class={classes!("rows", "rules-section", (!present).then_some("absent"))}>
                <div class="columns columns-center">
                    <Channel
                        class="rules-port"
                        {style}
                        source={SampleSource::Port(port)}
                        channel={channel as usize}
                        title={self.l10n.text("rules-filter-port")}
                        data_test="rules-filter"
                        onclick={onfilter}
                    >
                        <span class={classes!("icon", arrow)} />
                        <span>{label.to_owned()}</span>
                    </Channel>

                    <span class="rules-direction fill">
                        {self.l10n.text(match direction {
                            Direction::Input => "rules-direction-input",
                            Direction::Output => "rules-direction-output",
                        })}
                    </span>

                    // **A channel the port no longer has.** Its rules are kept
                    // — that is what makes narrowing a port and widening it
                    // again non-destructive — and they take effect the moment it
                    // comes back. Said outright, because a section that looked
                    // like every other one would be a rule that reads as in
                    // force and is not.
                    if !present {
                        <span class="rules-absent" data-test="rules-absent">
                            {self.l10n.text("rules-channel-absent")}
                        </span>
                    }

                    // Nothing is added to a channel that is not there: the
                    // rule would be written for a press that cannot be made
                    // sense of yet, and the channel has to come back before
                    // anything on it can.
                    if only.is_none() && present {
                        <button
                            class="btn btn-primary"
                            title={self.l10n.text("rules-add-hint")}
                            data-test="rule-add"
                            onclick={onadd}
                        >
                            <span class="icon plus" />
                            <span>{self.l10n.text("rules-add")}</span>
                        </button>
                    }
                </div>

                if rows.is_empty() && present {
                    <span class="form-hint">{self.l10n.text("rules-none")}</span>
                } else {
                    {for rows}
                }
            </div>
        }
    }

    /// One rule: the text of it, what is wrong with it if anything, and what it
    /// reaches right now.
    /// Every MIDI device's rule, drawn as a channel's section is.
    ///
    /// **The same band, with no meter.** `Channel`'s source is defaulted and
    /// `SampleSource::None` is that default, read in one place — whether to draw
    /// a bar. A control device has no audio passing through it, so a band
    /// without one is not this section getting away with something; it is the
    /// correct reading, and it is why no synthetic port had to be invented for
    /// the header. See [`RulesFilter::Control`].
    ///
    /// Stood where an input stands, because a device is *heard*: the match list
    /// under each rule looks for the opposite side, and what a keyboard offers
    /// the graph is an output.
    fn control_section(&self, ctx: &Context<Self>) -> Html {
        let target = RuleTarget::Control;
        let direction = target.direction(Direction::Input);

        let rows = self
            .devices()
            .into_iter()
            .map(|(id, device)| {
                self.rule_row(ctx, RuleId::Device(id), &device.rule, None, direction)
            })
            .collect::<Vec<_>>();

        let onadd = ctx.link().callback(move |_: MouseEvent| Msg::Add(target));
        let onfilter = ctx.link().callback(move |()| Msg::Filter(target));

        let arrow = WindowKind::Graph(GraphFilter::side(direction)).icon();

        html! {
            <div class="rows rules-section" data-test="rules-control">
                <div class="columns columns-center">
                    <Channel
                        class="rules-port"
                        title={self.l10n.text("rules-filter-control")}
                        data_test="rules-filter"
                        onclick={onfilter}
                    >
                        <span class={classes!("icon", arrow)} />
                        <span>{self.l10n.text("rules-control")}</span>
                    </Channel>

                    <span class="rules-direction fill">
                        {self.l10n.text("rules-direction-input")}
                    </span>

                    <button
                        class="btn btn-primary"
                        title={self.l10n.text("rules-add-hint")}
                        data-test="rule-add"
                        onclick={onadd}
                    >
                        <span class="icon plus" />
                        <span>{self.l10n.text("rules-add")}</span>
                    </button>
                </div>

                if rows.is_empty() {
                    <span class="form-hint">{self.l10n.text("rules-none")}</span>
                } else {
                    {for rows}
                }
            </div>
        }
    }

    /// One rule, of either kind.
    ///
    /// `enabled` is `None` for a MIDI device, and that absence is the whole of
    /// what differs. A graph link carries a switch — nothing is wired while it
    /// is off — and a press that asks the daemon to wire it again. **A device
    /// has neither**, and inventing them would be worse than leaving them out:
    /// there is no "off" for a named device short of retiring it, and nothing to
    /// re-ask, since an ear follows from the row rather than from a request that
    /// can go unanswered. What a device *is* beyond its rule stays on the
    /// settings page, which is where its role and its motors are.
    fn rule_row(
        &self,
        ctx: &Context<Self>,
        id: RuleId,
        rule: &Rule,
        enabled: Option<bool>,
        direction: Direction,
    ) -> Html {
        // The draft while there is one, what the rule says otherwise; but
        // always a value, never an absent one, or a redraw arriving mid-word
        // wipes the field. See `components::config`, where the same holds.
        let stored = rule.to_string();
        let text = self.drafts.get(&id).cloned().unwrap_or(stored);

        let parsed = Rule::parse(&text);

        let oninput = ctx.link().callback(move |e: InputEvent| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::Edit(id, input.value())
        });

        let onblur = ctx.link().callback(move |_: FocusEvent| Msg::Commit(id));

        let onkeydown = ctx.link().batch_callback(move |e: KeyboardEvent| {
            match e.key().to_ascii_lowercase().as_str() {
                "enter" => Some(Msg::Commit(id)),
                // A field being escaped out of goes back to what the link says,
                // which is the only way back once a rule has been typed over.
                "escape" => Some(Msg::Revert(id)),
                _ => None,
            }
        });

        // Both are a graph link's, and both are absent on a device for the
        // reason this function's own note gives.
        let link = match id {
            RuleId::Link(link) => Some(link),
            RuleId::Device(_) => None,
        };

        let switch = link.zip(enabled).map(|(link, on)| {
            let onenabled = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetEnabled(link, !on));

            html! {
                <button
                    class={classes!("btn", on.then_some("btn-primary"))}
                    title={self.l10n.text("rules-enabled-hint")}
                    data-test="rule-enabled"
                    onclick={onenabled}
                >
                    <span class="icon bolt" />
                </button>
            }
        });

        let reapply = link.map(|link| {
            html! {
                <button
                    class="btn"
                    title={self.l10n.text("rules-reapply-hint")}
                    data-test="rule-reapply"
                    onclick={ctx.link().callback(move |_: MouseEvent| Msg::Reapply(link))}
                >
                    <span class="icon arrow-path" />
                </button>
            }
        });

        html! {
            <div class="rows rules-rule">
                <div class="columns columns-center">
                    <input
                        class={classes!("input-text", "input-rule", parsed.is_err().then_some("invalid"))}
                        type="text"
                        spellcheck="false"
                        autocapitalize="off"
                        autocomplete="off"
                        value={text.clone()}
                        data-test="rule-input"
                        {oninput}
                        {onblur}
                        {onkeydown} />

                    {switch}

                    // **Ask for the links again**, which is a press worth having
                    // because a link the daemon refused looks exactly like one
                    // that was made: livemix asks, hears nothing back, and goes
                    // on believing it is wired. Deleting the rule and writing it
                    // out again was the only way to say otherwise.
                    //
                    // Beside the switch rather than behind a menu: it is the
                    // press to reach for when the match list below says a rule
                    // reaches a port and the patchbay does not show the link,
                    // and that is a thing to try immediately rather than to go
                    // looking for.
                    {reapply}

                    <button
                        class="btn btn-danger"
                        title={self.l10n.text("rules-remove-hint")}
                        data-test="rule-remove"
                        onclick={ctx.link().callback(move |_: MouseEvent| Msg::Remove(id))}
                    >
                        <span class="icon trash" />
                    </button>
                </div>

                {self.problem(&text, parsed.as_ref().err())}
                {self.matches(ctx, id, parsed.as_ref().ok(), direction)}

                // Nothing is wired while the switch is off, whatever the rule
                // says, so it is worth saying outright rather than leaving the
                // match list to be read as connections that exist.
                if enabled == Some(false) {
                    <span class="form-hint">{self.l10n.text("rules-disabled")}</span>
                }
            </div>
        }
    }

    /// What is wrong with the text, under the part of it that is wrong.
    ///
    /// The marker line is the source with everything but the span blanked out,
    /// in the same monospaced font at the same size as the field above it, so
    /// the `~` sit under the characters they are about. Tabs and wide
    /// characters would put it out; a rule holding either is not something to
    /// pay a per-keystroke measurement for, and the message alone still says
    /// what is wrong.
    fn problem(&self, text: &str, error: Option<&ParseRuleError>) -> Html {
        let Some(error) = error else {
            return Html::default();
        };

        // An empty field is a rule that has not been written yet rather than a
        // mistake, so it says what to do instead of what is wrong.
        if text.trim().is_empty() {
            return html! {
                <span class="form-hint">{self.l10n.text("rules-empty")}</span>
            };
        }

        html! {
            <>
                <pre class="rules-marker" aria-hidden="true">{marker(text, error.span())}</pre>
                <span class="rules-error" data-test="rule-error">{error.to_string()}</span>
            </>
        }
    }

    /// What the rule reaches in the graph as it stands.
    ///
    /// The same question the server asks, asked here against the same model, so
    /// a rule that lists nothing here is a rule that will connect nothing,
    /// which is the whole reason to show it while it is being written.
    fn matches(
        &self,
        ctx: &Context<Self>,
        id: RuleId,
        rule: Option<&Rule>,
        direction: Direction,
    ) -> Html {
        let Some(rule) = rule else {
            return Html::default();
        };

        let nodes = self.global.graph_nodes().borrow();
        let ports = self.global.graph_ports().borrow();
        let wanted = direction.opposite();

        let mut found = BTreeSet::new();

        for port in ports.values() {
            if port.direction != wanted {
                continue;
            }

            let Some(node) = nodes.get(&port.node) else {
                continue;
            };

            if rule.is_match(&port.matched(node)) {
                found.insert(port.id);
            }
        }

        let count = found.len();

        // The inspector itself, narrowed to what this rule matched. The same
        // component the window is, so a property read here is the property read
        // there, and handed a callback, which is what puts a button beside
        // every one of them.
        let inspector = (count > 0).then(|| {
            let on_add = ctx
                .link()
                .callback(move |(key, value)| Msg::AddCondition(id, key, value));

            html! {
                <Inspector only={Rc::new(found)} opened={true} {on_add} />
            }
        });

        html! {
            <div class="rows rules-matches">
                <span class="rules-matches-heading">
                    {self.l10n.msg("rules-matches", &args([("count", count)]))}
                    <Help text={self.l10n.text("rules-matches-hint")} />
                </span>

                if count == 0 {
                    <span class="form-hint" data-test="rule-no-matches">
                        {self.l10n.text("rules-matches-none")}
                    </span>
                } else {
                    {inspector}
                }
            </div>
        }
    }
}

/// Blank out everything but the span, so what is left lines up under the text
/// it is about.
fn marker(text: &str, span: Span) -> String {
    let before = text.get(..span.start).unwrap_or("").chars().count();

    // An error at the end of the input covers nothing, and a marker of no
    // width points at nothing: one caret says "here" where a run of them says
    // "this bit".
    let width = text
        .get(span.range())
        .map(|s| s.chars().count())
        .unwrap_or(0)
        .max(1);

    let mut out = " ".repeat(before);
    out.extend(std::iter::repeat_n('~', width));
    out
}
