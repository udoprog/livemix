//! The settings window: everything about livemix that is a setting rather than
//! a mix.
//!
//! These were three dialogs, one per indicator in the status bar, which meant a
//! setting could only be changed with the surface it acts on hidden behind it —
//! the wrong way round for meter ballistics, whose whole effect is on meters
//! that the dialog was covering. As a window they sit beside the mixer instead,
//! and stay open while it is being worked on.
//!
//! Which page is showing is part of the layout rather than of this component,
//! and so belongs to the session like the windows themselves do: two people
//! looking through one session are looking at the same page. That is also why
//! it is [`Props::tab`] and [`Props::ontab`] rather than local state — nothing
//! here decides what it is showing, it is told.
//!
//! The pages are otherwise controlled in the same way the dialogs were: a
//! change is sent, and what is drawn is whatever comes back. Autostart is the
//! exception, and not by choice — it is a desktop entry the session's own
//! startup settings can change just as readily, so what was asked for and what
//! is true are not the same thing until the platform has agreed.

use std::collections::BTreeMap;
use std::mem;

use api::{Direction, GraphConfig, Insertion, SoloConfig, SoloMode, SoloRouting};
use serde::{Deserialize, Serialize};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::components::ballistics::{Attack, PeakHold, Release};
use crate::components::clock::{BufferSizes, frames, hz, latency_ms, limits};
use crate::components::meter::MeterConfig;
use crate::components::mix_view::MixView;
use crate::l10n::{L10n, args};
use crate::state::GlobalAutostart;
use crate::state::Listener;
use crate::ui::{Help, WidthWatch};

/// Which page of the settings window is showing.
///
/// Stored in the layout, so a variant a client does not recognize would cost it
/// the whole arrangement of its windows. It is read with `#[serde(default)]`
/// against a page every build has, which makes an unknown page land on the
/// first one rather than on nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum SettingsTab {
    /// How every meter on the surface moves.
    #[default]
    Meters,
    /// What livemix asks of the PipeWire graph clock.
    Graph,
    /// How soloing listens, and which outputs it is heard on.
    Solo,
    /// Whether livemix starts with the desktop session.
    Startup,
    /// How the surface itself is arranged. Nothing to set, only the one thing
    /// to undo: an arrangement is made by moving windows, not by filling in a
    /// form, so the page for it is where you go to give that up.
    Layout,
    /// Every setting as it is actually stored, key and payload.
    ///
    /// A page rather than a window because it is read the way the pages beside
    /// it are read — one screenful, looked at and left — and because what it
    /// shows is the same settings those pages set, said in the form they are
    /// stored in. Last in the rail: it is the one page nobody needs in order to
    /// use livemix.
    Raw,
}

impl SettingsTab {
    const ALL: [Self; 6] = [
        Self::Meters,
        Self::Solo,
        Self::Graph,
        Self::Startup,
        Self::Layout,
        Self::Raw,
    ];

    /// The message this page is named by. A key rather than the name itself:
    /// it is read off a tab in whatever language the surface is in.
    fn label(self) -> &'static str {
        match self {
            Self::Meters => "meters-title",
            Self::Solo => "solo-title",
            Self::Graph => "clock-title",
            Self::Startup => "startup-title",
            Self::Layout => "layout-title",
            Self::Raw => "raw-title",
        }
    }

    /// What a browser test presses this tab by.
    ///
    /// The variant rather than the label: a label is read off the page in
    /// whatever language the surface is in, and a test that pressed a tab by
    /// its English name would be a test that only passes in English.
    fn test_name(self) -> &'static str {
        match self {
            Self::Meters => "meters",
            Self::Solo => "solo",
            Self::Graph => "graph",
            Self::Startup => "startup",
            Self::Layout => "layout",
            Self::Raw => "raw",
        }
    }

    /// The same icon the page's subject wears elsewhere, so a tab is
    /// recognizable from whatever led here.
    fn icon(self) -> &'static str {
        match self {
            Self::Meters => "adjustments-vertical",
            Self::Solo => "speaker-wave",
            Self::Graph => "clock",
            Self::Startup => "power",
            Self::Layout => "squares-2x2",
            // The same list the inspector draws, which is the other place
            // livemix shows what something is actually set to.
            Self::Raw => "list-bullet",
        }
    }
}

/// Which set of settings a raw row belongs to.
///
/// The flag rather than the scope itself, because it is a map key and a
/// `ConfigScope` is not ordered. One place turns it back, so the two cannot come
/// to disagree about which way round it is.
fn scope_of(session: bool) -> api::ConfigScope {
    if session {
        api::ConfigScope::Session
    } else {
        api::ConfigScope::Global
    }
}

/// How narrow the window has to get before the rail goes on top. A page here is
/// paragraphs of explanation, and what is left of one squeezed in beside a rail
/// cannot be read at all — which is worse than a row of tabs costing the page a
/// little of its height.
const NARROW_BELOW: f64 = 30.0 * 16.0;

pub(crate) enum Msg {
    /// Something this component reads moved.
    Changed,
    SetL10n(L10n),
    SetMixView(MixView),
    /// The window became too narrow to read a page beside the rail, or wide
    /// enough again.
    SetNarrow(bool),
    /// Show another page. Nothing moves here: it is the layout that decides,
    /// and it comes back as a prop.
    Pick(SettingsTab),
    /// Change which strips the mixer shows, or how many of each at a time.
    /// Where a soloed strip is tapped.
    SetSolo(Insertion),
    /// Whether the cue is heard through a mute.
    SetSoloIgnoresMute(bool),
    /// Where the result of a solo is heard: on a monitor, or in the mix.
    SetSoloMode(SoloMode),
    /// How far the material that was not soloed drops, in whole decibels off
    /// the slider. See [`DIM_FLOOR_DB`].
    SetSoloDim(i32),
    /// Whether a new solo cancels the others.
    SetSoloExclusive(bool),
    /// Cue trim, in whole decibels off the slider.
    SetSoloLevel(i32),
    SetAttack(Attack),
    SetRelease(Release),
    SetPeak(PeakHold),
    /// Open or close the buffer size menu.
    ToggleSizes(bool),
    /// Want this quantum, or `None` to leave the graph to negotiate its own.
    SetQuantum(Option<u32>),
    SetEnforce(bool),
    /// Write the graph's forced quantum now, or release it with `None`.
    Force(Option<u32>),
    SetAutostart(bool),
    /// Put the surface back the way it ships. Nothing happens here: the layout
    /// belongs to the window manager, and this only asks.
    ResetLayout,
    /// A stored payload is being typed. Held as a draft rather than written, so
    /// that the states a payload passes through on the way to being valid JSON
    /// are not each sent and dropped. The flag is which scope, since the two
    /// keyspaces are only disjoint by convention.
    RawEdit(bool, api::ConfigKey, String),
    /// Write the draft.
    RawCommit(bool, api::ConfigKey),
    /// Give the draft up and show what is stored.
    RawRevert(bool, api::ConfigKey),
    /// Forget the setting entirely.
    RawRemove(bool, api::ConfigKey),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The page on show, which is the layout's to decide.
    pub(crate) tab: SettingsTab,
    /// The meter settings as they currently stand.
    pub(crate) meters: MeterConfig,
    /// What livemix wants of the clock, as stored.
    pub(crate) graph: GraphConfig,
    /// How soloing listens, as stored.
    pub(crate) solo: SoloConfig,
    /// The session this browser is looking through, which the raw page names so
    /// that a session setting cannot be mistaken for everybody's.
    pub(crate) session: api::SessionId,
    pub(crate) ontab: Callback<SettingsTab>,
    /// Ask for the whole arrangement of windows to be put back to what it ships
    /// as. Owned by the window manager, like the page on show is.
    pub(crate) onresetlayout: Callback<()>,
}

pub(crate) struct Settings {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a
    /// listener is how you stop watching.
    _clock: Listener<()>,
    _autostart: Listener<()>,
    _ports: Listener<crate::state::Change<api::PortId>>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// What the mixer is showing. Read from context rather than passed down,
    /// because it is owned above both this window and the mixer it describes —
    /// the two are looking at one thing from either side.
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    /// One handle per thing that can be in flight, so that two settings changed
    /// in one gesture are never each other's cancelled request. Applying a
    /// quantum and storing one is the case that made this necessary, and the
    /// window only makes it easier to do two at once.
    /// Whether the buffer size menu is open, and the button it hangs off.
    sizes_open: bool,
    sizes_anchor: NodeRef,
    /// The window itself, and whether it is too narrow to hold a page beside
    /// the rail of tabs. Measured rather than guessed from the viewport: the
    /// same window is wide in the centre dock and narrow at the side.
    root: NodeRef,
    width: WidthWatch,
    narrow: bool,
    /// Stored payloads part-way through being typed on the raw page, by scope
    /// and key.
    ///
    /// Transient, like `Rules::drafts` and for the same reason: this is what is
    /// being typed rather than what is set, and a half-written payload that
    /// outlived the window it was typed in would come back looking like a
    /// setting. A row with no draft shows what is stored, so a change arriving
    /// from another browser is seen — except on the one row being worked on,
    /// which is the one place it must not be.
    raw: BTreeMap<(bool, api::ConfigKey), String>,
}

impl Component for Settings {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));
        let _autostart = global.on_autostart(ctx.link().callback(|()| Msg::Changed));
        // The solo page lists which output ports are monitors, so it follows
        // the ports as well as the setting it edits.
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (view, _view_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetMixView))
            .expect_throw("missing mix view");

        Self {
            global,
            _global_handle,
            _clock,
            _autostart,
            _ports,
            l10n,
            _l10n_handle,
            view,
            _view_handle,
            sizes_open: false,
            sizes_anchor: NodeRef::default(),
            root: NodeRef::default(),
            width: WidthWatch::new(),
            narrow: false,
            raw: BTreeMap::new(),
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.width.observe(
            &self.root,
            NARROW_BELOW,
            ctx.link().callback(Msg::SetNarrow),
        );
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.width.disconnect();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let props = ctx.props();

        match msg {
            Msg::Changed => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetMixView(view) => {
                self.view = view;
                true
            }
            Msg::SetNarrow(narrow) => {
                if self.narrow == narrow {
                    return false;
                }

                self.narrow = narrow;
                true
            }
            Msg::Pick(tab) => {
                props.ontab.emit(tab);
                false
            }
            Msg::SetSolo(insertion) => self.store_solo(
                ctx,
                SoloConfig {
                    insertion,
                    ..props.solo
                },
            ),
            Msg::SetSoloIgnoresMute(ignores_mute) => self.store_solo(
                ctx,
                SoloConfig {
                    ignores_mute,
                    ..props.solo
                },
            ),
            Msg::SetSoloMode(mode) => self.store_solo(ctx, SoloConfig { mode, ..props.solo }),
            Msg::SetSoloDim(db) => self.store_solo(
                ctx,
                SoloConfig {
                    dim_db: dim_from_knob(db),
                    ..props.solo
                },
            ),
            Msg::SetSoloExclusive(exclusive) => self.store_solo(
                ctx,
                SoloConfig {
                    exclusive,
                    ..props.solo
                },
            ),
            Msg::SetSoloLevel(db) => self.store_solo(
                ctx,
                SoloConfig {
                    level_db: (db as f32).clamp(SoloConfig::MIN_LEVEL_DB, SoloConfig::MAX_LEVEL_DB),
                    ..props.solo
                },
            ),
            Msg::SetAttack(attack) => self.store_meters(
                ctx,
                MeterConfig {
                    attack,
                    ..props.meters
                },
            ),
            Msg::SetRelease(release) => self.store_meters(
                ctx,
                MeterConfig {
                    release,
                    ..props.meters
                },
            ),
            Msg::SetPeak(peak) => self.store_meters(
                ctx,
                MeterConfig {
                    peak,
                    ..props.meters
                },
            ),
            Msg::ToggleSizes(open) => {
                if self.sizes_open == open {
                    return false;
                }

                self.sizes_open = open;
                true
            }
            Msg::SetQuantum(quantum) => {
                // Picking closes the menu, including the picking of what was
                // already chosen, which is how a menu is dismissed by agreeing
                // with it.
                let redraw = mem::take(&mut self.sizes_open);
                self.store_graph(
                    ctx,
                    GraphConfig {
                        quantum,
                        ..props.graph
                    },
                );
                redraw
            }
            Msg::SetEnforce(enforce) => self.store_graph(
                ctx,
                GraphConfig {
                    enforce,
                    ..props.graph
                },
            ),
            Msg::Force(quantum) => {
                self.global.force_quantum(quantum);
                false
            }
            Msg::SetAutostart(enabled) => {
                if self.autostart().enabled == enabled {
                    return false;
                }

                self.global.set_autostart(enabled);
                false
            }
            Msg::ResetLayout => {
                props.onresetlayout.emit(());
                false
            }
            Msg::RawEdit(session, key, value) => {
                self.raw.insert((session, key), value);
                // Uncontrolled while it is being typed in, exactly as the name
                // field in the session window is: a render here re-asserts
                // `value` on an input somebody has their caret in, which moves
                // the caret — and undoes anything that set the field's text
                // without this having heard about it.
                false
            }
            // Written the way every page beside this one writes: through
            // `set_config`, which applies it here, announces it and sends it.
            // The draft goes at the same moment, so the row goes back to
            // showing what is stored — which is now this.
            Msg::RawCommit(session, key) => {
                let Some(payload) = self.raw.remove(&(session, key)) else {
                    return false;
                };

                // A payload that is not JSON is dropped by the server without a
                // word, so it is refused here where there is somewhere to say
                // so. The draft is kept: it is what somebody is in the middle
                // of typing, and taking it away is losing their work.
                if serde_json::from_str::<serde_json::Value>(&payload).is_err() {
                    self.raw.insert((session, key), payload);
                    return true;
                }

                self.global.set_config(key, payload, scope_of(session));
                true
            }
            Msg::RawRevert(session, key) => self.raw.remove(&(session, key)).is_some(),
            Msg::RawRemove(session, key) => {
                self.raw.remove(&(session, key));
                self.global.remove_config(key, scope_of(session));
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let current = ctx.props().tab;
        let link = ctx.link();

        let tabs = SettingsTab::ALL.into_iter().map(|tab| {
            let active = tab == current;
            let onclick = link.callback(move |_: MouseEvent| Msg::Pick(tab));

            html! {
                <li>
                    <button
                        type="button"
                        class={classes!("tab", active.then_some("active"))}
                        aria-pressed={active.to_string()}
                        data-test={format!("settings-tab-{}", tab.test_name())}
                        {onclick}
                    >
                        <span class={classes!("icon", tab.icon())} aria-hidden="true" />
                        <span class="tab-text">{self.l10n.text(tab.label())}</span>
                    </button>
                </li>
            }
        });

        let page = match current {
            SettingsTab::Meters => self.meters_page(ctx),
            SettingsTab::Graph => self.graph_page(ctx),
            SettingsTab::Solo => self.solo_page(ctx),
            SettingsTab::Startup => self.startup_page(ctx),
            SettingsTab::Layout => self.layout_page(ctx),
            SettingsTab::Raw => self.raw_page(ctx),
        };

        html! {
            <div
                class={classes!("settings-window", self.narrow.then_some("settings-narrow"))}
                ref={self.root.clone()}
            >
                <ol class="settings-tabs">{ for tabs }</ol>
                <div class="settings-page">{page}</div>
            </div>
        }
    }
}

impl Settings {
    /// How every meter on the surface moves. One stored value, which every
    /// meter follows at once — that is the point of it being here rather than
    /// on each strip.
    fn meters_page(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().meters;
        let link = ctx.link();
        let fresh = MeterConfig::default();

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("meters-global-hint")}</span>

                {self.setting("meters-attack", "meters-attack-hint", options(
                    &self.l10n,
                    Attack::ALL,
                    config.attack,
                    Attack::label,
                    link.callback(Msg::SetAttack),
                ), Some(link.callback(move |()| Msg::SetAttack(fresh.attack))))}

                {self.setting("meters-release", "meters-release-hint", options(
                    &self.l10n,
                    Release::ALL,
                    config.release,
                    Release::label,
                    link.callback(Msg::SetRelease),
                ), Some(link.callback(move |()| Msg::SetRelease(fresh.release))))}

                {self.setting("meters-peak", "meters-peak-hint", options(
                    &self.l10n,
                    PeakHold::ALL,
                    config.peak,
                    PeakHold::label,
                    link.callback(Msg::SetPeak),
                ), Some(link.callback(move |()| Msg::SetPeak(fresh.peak))))}
            </div>
        }
    }

    /// What the graph is running, and what livemix asks of it. The two halves
    /// are ruled apart because the difference matters: a wanted quantum that
    /// has not been applied must never read as the one in force.
    fn graph_page(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().graph;
        let clock = self.global.clock().borrow();
        let link = ctx.link();

        // What the graph is doing. The rate is read beside the quantum because
        // neither says anything about latency on its own.
        // Straight into the page's form, not a block set into it: a fragment
        // adds no element, so each reading below is a field of that form and
        // lines up with the controls under the rule.
        let readings = html! {
            <>
                {self.reading("clock-quantum", frames(&self.l10n, clock.quantum, clock.rate))}
                {self.reading("clock-rate", hz(&self.l10n, clock.rate))}
                {self.reading("clock-format", clock.format.clone().unwrap_or_else(|| self.l10n.text("clock-unknown")))}
                {self.reading("clock-forced", match clock.forced_quantum {
                    Some(quantum) => frames(&self.l10n, Some(quantum), clock.rate),
                    None => self.l10n.text("clock-not-forced"),
                })}
                {self.reading("clock-forced-rate", match clock.forced_rate {
                    Some(rate) => hz(&self.l10n, Some(rate)),
                    None => self.l10n.text("clock-not-forced"),
                })}
                {self.reading("clock-default-quantum", frames(&self.l10n, clock.default_quantum, clock.rate))}
                {self.reading("clock-default-rate", hz(&self.l10n, clock.default_rate))}
                {self.reading("clock-limits", limits(&self.l10n, &clock))}

                // What the graph reports, closed off from what livemix asks of
                // it below: a wanted quantum that has not been applied must not
                // read as the one in force.
                <div class="form-rule" />
            </>
        };

        let sizes_open = self.sizes_open;

        let sizes = sizes_open.then(|| {
            html! {
                <BufferSizes
                    anchor={self.sizes_anchor.clone()}
                    quantum={config.quantum}
                    rate={clock.rate}
                    on_pick={link.callback(Msg::SetQuantum)}
                    on_close={link.callback(|()| Msg::ToggleSizes(false))}
                />
            }
        });

        let size_label = match config.quantum {
            Some(quantum) => self
                .l10n
                .msg("clock-frames", &args([("frames", quantum.to_string())])),
            None => self.l10n.text("clock-auto"),
        };

        let wanted = config.quantum;

        // Nothing can be written without the daemon's settings object, and
        // without it a wanted quantum is only a note to itself. Say so once,
        // beside the controls it disables, rather than on each of them.
        let unavailable = (!clock.writable).then(|| {
            html! {
                <span class="form-hint">{self.l10n.text("clock-unavailable-hint")}</span>
            }
        });

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("clock-global-hint")}</span>

                {readings}

                // Hand-rolled rather than going through `setting`, because the
                // hint here is computed from the wanted quantum rather than
                // being one fixed string. The reset is the same gesture all the
                // same: back to no opinion, which is what livemix ships asking
                // of the graph.
                <div
                    class="form-field"
                    title={self.l10n.text("settings-reset-hint")}
                    ondblclick={link.callback(|event: MouseEvent| {
                        event.prevent_default();
                        Msg::SetQuantum(GraphConfig::default().quantum)
                    })}
                >
                    <label class="form-label">
                        {self.l10n.text("clock-wanted")}
                        <Help text={self.wanted_hint(wanted, clock.rate)} />
                    </label>
                    <button
                        ref={self.sizes_anchor.clone()}
                        type="button"
                        class="btn clock-select"
                        aria-haspopup="menu"
                        aria-expanded={sizes_open.to_string()}
                        onclick={link.callback(move |_: MouseEvent| Msg::ToggleSizes(!sizes_open))}
                    >
                        <span class="fill">{size_label}</span>
                        <span class="icon chevron-down" />
                    </button>
                    {sizes}
                </div>

                {self.setting("clock-enforce", "clock-enforce-hint", html! {
                    <div class="segmented-column">
                        {self.choice(
                            self.l10n.text("clock-enforce-off"),
                            !config.enforce,
                            link.callback(|()| Msg::SetEnforce(false)),
                        )}
                        {self.choice(
                            self.l10n.text("clock-enforce-on"),
                            config.enforce,
                            link.callback(|()| Msg::SetEnforce(true)),
                        )}
                    </div>
                }, Some(link.callback(|()| Msg::SetEnforce(GraphConfig::default().enforce))))}

                <div class="form-field">
                    // One action, whose meaning is always "make the graph match
                    // what is selected", including handing it back when what is
                    // selected is `Auto`. A separate release would be the same
                    // button for `Auto`, and with enforcement on it would lose a
                    // fight with the setting that put the force there. Nothing
                    // to write when the graph is already where it is wanted.
                    <button
                        type="button"
                        class="btn"
                        disabled={clock.forced_quantum == wanted || !clock.writable}
                        title={self.l10n.text("clock-apply-hint")}
                        onclick={link.callback(move |_: MouseEvent| Msg::Force(wanted))}
                    >
                        {self.l10n.text("clock-apply")}
                    </button>

                    {unavailable}
                </div>
            </div>
        }
    }

    /// Whether livemix starts with the desktop session.
    fn startup_page(&self, ctx: &Context<Self>) -> Html {
        let autostart = self.autostart();
        let link = ctx.link();

        // A platform livemix cannot install itself into gets an explanation
        // instead of a switch. Showing a dead control would only invite the
        // question this answers.
        if !autostart.supported {
            return html! {
                <div class="banner">{self.l10n.text("startup-unsupported")}</div>
            };
        }

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("startup-hint")}</span>

                {self.field("startup-enabled", "startup-enabled-hint", html! {
                    <div class="segmented-column">
                        {self.choice(
                            self.l10n.text("startup-off"),
                            !autostart.enabled,
                            link.callback(|()| Msg::SetAutostart(false)),
                        )}
                        {self.choice(
                            self.l10n.text("startup-on"),
                            autostart.enabled,
                            link.callback(|()| Msg::SetAutostart(true)),
                        )}
                    </div>
                })}
            </div>
        }
    }

    /// How soloing listens.
    ///
    /// One setting for the whole machine, because the monitor is a physical
    /// output somebody is wearing: a cue that meant pre-fader through one
    /// session and post-fader through another would be answering a different
    /// question depending on who pressed it. Solo safe is the exception, and is
    /// per-strip, so it is set on the strip.
    ///
    /// Which outputs the cue is heard on is *not* set here — a monitor is a
    /// property of the port, set on the port, like everything else a port is.
    /// What this page does is say which ports currently are ones, because that
    /// is what `Auto` reads to decide between a cue and an in-place solo, and
    /// there would otherwise be nowhere that says so.
    fn solo_page(&self, ctx: &Context<Self>) -> Html {
        let solo = ctx.props().solo;
        let link = ctx.link();

        let taps = Insertion::ALL.iter().copied().map(|insertion| {
            // Both halves have to agree, exactly as the per-strip meter toggle
            // decides it; `Unknown` answers the same as `PostFader` to both.
            let active = solo.insertion.is_post_fader() == insertion.is_post_fader()
                && solo.insertion.has_effects() == insertion.has_effects();

            self.choice(
                insertion.label().to_owned(),
                active,
                link.callback(move |()| Msg::SetSolo(insertion)),
            )
        });

        let ports = self.global.ports().borrow();

        let monitors = ports
            .values()
            .filter(|p| matches!(p.direction, Direction::Output) && p.monitor)
            .map(|p| {
                html! {
                    <span class="member-token port-token" style={p.style.port_style()}>
                        {p.name.clone()}
                    </span>
                }
            })
            .collect::<Vec<_>>();

        // The same question `SoloMode::Auto` asks, off the same list, so the
        // page cannot say one thing while the audio backend does another.
        let has_monitor = !monitors.is_empty();

        let monitors = if monitors.is_empty() {
            html! {
                <span class="form-hint" data-test="solo-no-monitors">
                    {self.l10n.text("solo-no-monitors")}
                </span>
            }
        } else {
            html! {
                <span class="member-preview" data-test="solo-monitors">{for monitors}</span>
            }
        };

        let modes = SoloMode::ALL.iter().copied().map(|mode| {
            self.choice(
                self.l10n.text(mode_label(mode)),
                solo.mode == mode,
                link.callback(move |()| Msg::SetSoloMode(mode)),
            )
        });

        // `Auto` is the one mode whose meaning depends on the machine, and the
        // surprise in it is that flagging an output as a monitor silently
        // changes what solo does. Saying which of the two is actually in force
        // is what turns that from a surprise into a setting.
        let in_force = matches!(solo.mode, SoloMode::Auto).then(|| {
            let routing = solo.mode.resolve(has_monitor);

            html! {
                <span class="form-hint" data-test="solo-mode-in-force">
                    {self.l10n.msg("solo-mode-in-force", &args([
                        ("mode", self.l10n.text(routing_label(routing))),
                    ]))}
                </span>
            }
        });

        // In place there is no cue to trim — a soloed strip is heard at the
        // level it is mixed at — so the control is not there rather than there
        // and doing nothing. A dead control asks to be read and then answers
        // nothing, which is the same complaint a strip's missing buttons answer.
        // What a double-click on any of these puts back. Read off the one
        // `Default` the payload itself is decoded against, rather than restated
        // here, so a default that moves cannot leave the reset pointing at what
        // it used to be.
        let fresh = SoloConfig::default();

        let level_field = (!solo.mode.resolve(has_monitor).is_in_place()).then(|| {
            self.setting(
                "solo-level",
                "solo-level-hint",
                db_range(
                    "solo-level",
                    SoloConfig::MIN_LEVEL_DB as i32,
                    SoloConfig::MAX_LEVEL_DB as i32,
                    solo.level_db.round() as i32,
                    false,
                    link.callback(Msg::SetSoloLevel),
                ),
                Some(link.callback(move |()| Msg::SetSoloLevel(fresh.level_db.round() as i32))),
            )
        });

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("solo-hint")}</span>

                {self.setting("solo-mode", "solo-mode-hint", html! {
                    <>
                        <div class="segmented-column" data-test="solo-mode">{ for modes }</div>
                        {in_force}
                    </>
                }, Some(link.callback(move |()| Msg::SetSoloMode(fresh.mode))))}

                {self.setting("solo-tap", "solo-tap-hint", html! {
                    <div class="segmented-column">{ for taps }</div>
                }, Some(link.callback(move |()| Msg::SetSolo(fresh.insertion))))}

                {self.setting("solo-mute", "solo-mute-hint", html! {
                    <div class="segmented-column">
                        {self.choice(
                            self.l10n.text("solo-mute-ignore"),
                            solo.ignores_mute,
                            link.callback(|()| Msg::SetSoloIgnoresMute(true)),
                        )}
                        {self.choice(
                            self.l10n.text("solo-mute-follow"),
                            !solo.ignores_mute,
                            link.callback(|()| Msg::SetSoloIgnoresMute(false)),
                        )}
                    </div>
                }, Some(link.callback(move |()| Msg::SetSoloIgnoresMute(fresh.ignores_mute))))}

                {self.setting("solo-exclusive", "solo-exclusive-hint", html! {
                    <div class="segmented-column">
                        {self.choice(
                            self.l10n.text("solo-exclusive-add"),
                            !solo.exclusive,
                            link.callback(|()| Msg::SetSoloExclusive(false)),
                        )}
                        {self.choice(
                            self.l10n.text("solo-exclusive-one"),
                            solo.exclusive,
                            link.callback(|()| Msg::SetSoloExclusive(true)),
                        )}
                    </div>
                }, Some(link.callback(move |()| Msg::SetSoloExclusive(fresh.exclusive))))}

                {self.setting("solo-dim", "solo-dim-hint", db_range(
                    "solo-dim",
                    DIM_FLOOR_DB,
                    0,
                    dim_to_knob(solo.dim_db),
                    true,
                    link.callback(Msg::SetSoloDim),
                ), Some(link.callback(move |()| Msg::SetSoloDim(dim_to_knob(fresh.dim_db)))))}

                {level_field}

                {self.field("solo-monitors", "solo-monitors-hint", monitors)}
            </div>
        }
    }

    /// How the surface is arranged, which is not set here — it is set by moving
    /// windows about. What this page offers is the one thing moving windows
    /// cannot do, which is to give the whole arrangement up at once.
    ///
    /// The settings window is itself part of that arrangement, so a reset takes
    /// this page off the screen with everything else. That is the confirmation.
    fn layout_page(&self, ctx: &Context<Self>) -> Html {
        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("layout-hint")}</span>

                {self.field("layout-reset", "layout-reset-hint", html! {
                    <button
                        type="button"
                        class="btn btn-danger"
                        data-test="layout-reset"
                        onclick={ctx.link().callback(|_: MouseEvent| Msg::ResetLayout)}
                    >
                        <span class="icon arrow-path" />
                        <span>{self.l10n.text("layout-reset-action")}</span>
                    </button>
                })}
            </div>
        }
    }

    /// Every setting as it is actually stored, and editable there.
    ///
    /// The two scopes are kept apart, because which one a key is in decides who
    /// sees a change: a machine setting reaches everyone connected, a session
    /// setting only the browsers looking through this session. They are two
    /// tables and two writes, and a page that ran them together would be hiding
    /// the one thing somebody editing by hand has to know.
    ///
    /// A `data-table` like the inspector's, for the same reason: this is a list
    /// of names against values, read down.
    fn raw_page(&self, ctx: &Context<Self>) -> Html {
        let session = self.global.sessions_ordered();

        let name = session
            .iter()
            .find(|s| s.id == ctx.props().session)
            .map(|s| s.name.clone())
            .unwrap_or_default();

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("raw-hint")}</span>

                <header class="raw-scope">
                    <h3>{self.l10n.text("raw-scope-global")}</h3>
                    <span class="form-hint">{self.l10n.text("raw-global-hint")}</span>
                </header>
                {self.raw_table(ctx, api::ConfigScope::Global)}

                <header class="raw-scope">
                    <h3>{self.l10n.msg("raw-scope-session", &args([("name", name)]))}</h3>
                    <span class="form-hint">{self.l10n.text("raw-session-hint")}</span>
                </header>
                {self.raw_table(ctx, api::ConfigScope::Session)}
            </div>
        }
    }

    /// One scope's rows.
    fn raw_table(&self, ctx: &Context<Self>, scope: api::ConfigScope) -> Html {
        let stored = match scope {
            api::ConfigScope::Global => self.global.configs(),
            api::ConfigScope::Session => self.global.session_configs(),
        };

        let stored = stored.borrow();

        if stored.is_empty() {
            return html! { <p class="form-hint">{self.l10n.text("raw-empty")}</p> };
        }

        let rows = stored
            .iter()
            .map(|(&key, payload)| self.raw_row(ctx, scope, key, payload));

        html! {
            <div class="data-table actionable" data-test="raw-table">
                { for rows }
            </div>
        }
    }

    /// One stored setting: what it is keyed by, what is kept against it, and the
    /// three things that can be done about it.
    ///
    /// What is in the field is the *draft* where one is being typed and the
    /// stored payload otherwise. Typing does not write: a payload is edited a
    /// character at a time and most of the intermediate states are not JSON at
    /// all, so a write per keystroke would be a stream of values the server
    /// drops, ending in one it keeps. Save is what writes.
    fn raw_row(
        &self,
        ctx: &Context<Self>,
        scope: api::ConfigScope,
        key: api::ConfigKey,
        payload: &str,
    ) -> Html {
        let session = matches!(scope, api::ConfigScope::Session);
        let draft = self.raw.get(&(session, key));
        let value = draft.map(String::as_str).unwrap_or(payload);

        // Refused before it is sent rather than after. The server drops a
        // payload that is not JSON without saying so, so the row would simply
        // stay as it was — a field that quietly forgets what was typed into it.
        // A draft that is still here after a commit is one that was refused,
        // and this is what says so.
        let valid = serde_json::from_str::<serde_json::Value>(value).is_ok();

        let oninput = ctx.link().callback(move |e: InputEvent| {
            let input = e.target_unchecked_into::<HtmlInputElement>();
            Msg::RawEdit(session, key, input.value())
        });

        // The same two keys every field in the application commits and abandons
        // with, and the same blur.
        let onblur = ctx
            .link()
            .callback(move |_: FocusEvent| Msg::RawCommit(session, key));

        let onkeydown = ctx
            .link()
            .batch_callback(move |e: KeyboardEvent| match e.key().as_str() {
                "Enter" => Some(Msg::RawCommit(session, key)),
                "Escape" => Some(Msg::RawRevert(session, key)),
                _ => None,
            });

        html! {
            <div class="data-row" key={key.to_string()}>
                <div class="data-key" data-test="raw-key">{key.to_string()}</div>
                <div class="data-value">
                    <input
                        type="text"
                        class={classes!("data-input", (!valid).then_some("invalid"))}
                        data-test="raw-value"
                        title={(!valid).then(|| self.l10n.text("raw-invalid"))}
                        value={value.to_owned()}
                        {oninput}
                        {onblur}
                        {onkeydown}
                    />
                </div>
                // One action, which is what this column holds: forget the
                // setting. Storing one is Enter or leaving the field, the way
                // every other text field in the application commits — a button
                // for it would be a column that changes under the hand while
                // being typed in, and it is exactly the render that does that
                // which cannot happen here. See `Msg::RawEdit`.
                <button
                    type="button"
                    class="data-action"
                    data-test="raw-remove"
                    title={self.l10n.msg("raw-remove-hint", &args([("key", key.to_string())]))}
                    onclick={ctx.link().callback(move |_: MouseEvent| Msg::RawRemove(session, key))}
                >
                    <span class="icon trash" />
                </button>
            </div>
        }
    }

    fn autostart(&self) -> GlobalAutostart {
        *self.global.autostart().borrow()
    }

    /// One named setting, with its explanation beside its name, that has no
    /// default to be put back: a reading, a list of what is set elsewhere, or an
    /// action.
    fn field(&self, label: &str, hint: &str, control: Html) -> Html {
        self.setting(label, hint, control, None)
    }

    /// One named setting, restored to `reset` by a double-click anywhere in it.
    ///
    /// The same gesture a rotary knob and a plugin parameter already answer to
    /// (`components/rotary.rs`, `components/plugins.rs`), which is the whole
    /// reason it is here: a setting that could not be put back the way every
    /// other control in the application is put back is the odd one out, not a
    /// deliberate exception.
    ///
    /// It is safe on the toggle groups these pages are mostly made of because
    /// picking an option is *stating* it rather than cycling: the two clicks on
    /// the way to the double-click set the same option twice, and the reset then
    /// lands on top. A control that cycled would be two steps along before the
    /// reset arrived, which is why the plugin rows that cycle deliberately do
    /// not have this.
    fn setting(&self, label: &str, hint: &str, control: Html, reset: Option<Callback<()>>) -> Html {
        let (title, ondblclick) = match reset {
            Some(reset) => (
                Some(self.l10n.text("settings-reset-hint")),
                Some(reset.reform(|event: MouseEvent| event.prevent_default())),
            ),
            None => (None, None),
        };

        html! {
            <div class="form-field" {title} {ondblclick}>
                <label class="form-label">
                    {self.l10n.text(label)}
                    <Help text={self.l10n.text(hint)} />
                </label>
                {control}
            </div>
        }
    }

    /// One reported value, named. A field of the page's own form rather than a
    /// row of a block set into it: what the graph reports and what livemix asks
    /// of it are the same shape, so they line up in the same two columns.
    fn reading(&self, label: &str, value: String) -> Html {
        html! {
            <div class="form-field">
                <span class="form-label">{self.l10n.text(label)}</span>
                <span class="form-value">{value}</span>
            </div>
        }
    }

    /// A button per choice, with the current one marked. The same shape the
    /// insertion toggles on the per-strip dialog have, so every page in the
    /// application reads alike.
    fn choice(&self, label: String, active: bool, on_pick: Callback<()>) -> Html {
        let onclick = on_pick.reform(|_: MouseEvent| ());

        html! {
            <button
                type="button"
                class={classes!("form-toggle", active.then_some("active"))}
                aria-pressed={active.to_string()}
                {onclick}
            >
                {label}
            </button>
        }
    }

    /// What the wanted quantum would mean, said in the units the choice is
    /// actually made in.
    fn wanted_hint(&self, wanted: Option<u32>, rate: Option<u32>) -> String {
        let Some(wanted) = wanted else {
            return self.l10n.text("clock-auto-hint");
        };

        match latency_ms(wanted, rate) {
            Some(ms) => self.l10n.msg(
                "clock-wanted-hint",
                &args([("frames", wanted.to_string()), ("ms", ms)]),
            ),
            None => self.l10n.text("clock-wanted-hint-no-rate"),
        }
    }

    /// Store the meter settings. Nothing is drawn from this: the page is
    /// controlled, so what is shown is whatever comes back.
    fn store_meters(&mut self, ctx: &Context<Self>, next: MeterConfig) -> bool {
        if next == ctx.props().meters {
            return false;
        }

        // A payload that will not serialize is a bug rather than a user error,
        // and sending nothing is better than sending something unreadable back
        // to every client.
        let Ok(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(MeterConfig::KEY, payload, MeterConfig::SCOPE);

        false
    }

    /// Store how soloing listens. See [`Settings::store_meters`].
    fn store_solo(&mut self, ctx: &Context<Self>, next: SoloConfig) -> bool {
        if next == ctx.props().solo {
            return false;
        }

        let Ok(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(SoloConfig::KEY, payload, SoloConfig::SCOPE);

        false
    }

    /// Store what livemix wants of the clock. Storing is not applying: what
    /// reaches the graph is the force below, or enforcement.
    fn store_graph(&mut self, ctx: &Context<Self>, next: GraphConfig) -> bool {
        if next == ctx.props().graph {
            return false;
        }

        let Ok(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(GraphConfig::KEY, payload, GraphConfig::SCOPE);

        false
    }
}

/// The bottom of the dim slider, and the point at which it means silence rather
/// than a level.
///
/// [`SoloConfig::MIN_DIM_DB`] is where the stored setting bottoms out, and it is
/// far below anything anybody dials in by ear: giving a slider the whole of that
/// range would spend most of its travel on cuts that all sound identical. So the
/// last step stands for "all the way down" and the rest is the range that can
/// actually be heard.
const DIM_FLOOR_DB: i32 = -60;

/// The stored dim as a position on the slider.
fn dim_to_knob(db: f32) -> i32 {
    if db <= DIM_FLOOR_DB as f32 {
        return DIM_FLOOR_DB;
    }

    (db.round() as i32).clamp(DIM_FLOOR_DB, SoloConfig::MAX_DIM_DB as i32)
}

/// A position on the slider as the dim to store. The bottom of the travel is
/// silence, which is [`SoloConfig::MIN_DIM_DB`] rather than the -60 dB it is
/// drawn at — see [`DIM_FLOOR_DB`].
fn dim_from_knob(knob: i32) -> f32 {
    if knob <= DIM_FLOOR_DB {
        return SoloConfig::MIN_DIM_DB;
    }

    (knob as f32).clamp(SoloConfig::MIN_DIM_DB, SoloConfig::MAX_DIM_DB)
}

/// A slider in whole decibels, reading out what it is set to.
///
/// `floor_is_silence` marks the sliders whose bottom step is not a level at all
/// but "all the way down", which is written as the -∞ every other decibel
/// readout in the application uses for it.
fn db_range(
    test: &'static str,
    min: i32,
    max: i32,
    value: i32,
    floor_is_silence: bool,
    on_change: Callback<i32>,
) -> Html {
    let oninput = on_change.reform(move |e: InputEvent| {
        let input: HtmlInputElement = e.target_unchecked_into();
        str::parse::<i32>(&input.value()).unwrap_or(0)
    });

    let label = if floor_is_silence && value <= min {
        "-∞ dB".to_owned()
    } else {
        format!("{value} dB")
    };

    html! {
        <div class="form-range">
            <input
                class="form-range-input"
                type="range"
                data-test={test}
                min={min.to_string()}
                max={max.to_string()}
                value={value.to_string()}
                {oninput} />
            <span class="form-range-value">{label}</span>
        </div>
    }
}

/// What a mode is called on the page.
fn mode_label(mode: SoloMode) -> &'static str {
    match mode {
        SoloMode::Auto => "solo-mode-auto",
        SoloMode::Cue => "solo-mode-cue",
        SoloMode::InPlace => "solo-mode-in-place",
    }
}

/// What a resolved mode is called, for saying which one `Auto` settled on.
fn routing_label(routing: SoloRouting) -> &'static str {
    match routing {
        SoloRouting::Cue => "solo-mode-cue",
        SoloRouting::InPlace => "solo-mode-in-place",
    }
}

/// A button per choice, with the current one marked, for settings whose choices
/// are a named list rather than an on and an off.
fn options<T, const N: usize>(
    l10n: &L10n,
    all: [T; N],
    current: T,
    label: fn(T) -> &'static str,
    on_change: Callback<T>,
) -> Html
where
    T: Copy + PartialEq + 'static,
{
    let button = |value: T| {
        let active = value == current;
        let onclick = on_change.reform(move |_: MouseEvent| value);

        html! {
            <button
                type="button"
                class={classes!("form-toggle", active.then_some("active"))}
                aria-pressed={active.to_string()}
                {onclick}
            >
                {l10n.text(label(value))}
            </button>
        }
    };

    html! {
        <div class="segmented-column">
            { for all.into_iter().map(button) }
        </div>
    }
}
