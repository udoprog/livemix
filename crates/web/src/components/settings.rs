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

use std::mem;

use api::{Direction, GraphConfig, Insertion, SoloConfig};
use serde::{Deserialize, Serialize};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::ballistics::{Attack, PeakHold, Release};
use crate::components::clock::{BufferSizes, frames, hz, latency_ms, limits};
use crate::components::meter::MeterConfig;
use crate::components::mix_view::{MixConfig, MixView, PAGE_ALL, PAGE_SIZES};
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
    /// Which strips the mixer is showing, and how many of each at a time.
    Mixer,
    /// How soloing listens, and which outputs it is heard on.
    Solo,
    /// Whether livemix starts with the desktop session.
    Startup,
    /// How the surface itself is arranged. Nothing to set, only the one thing
    /// to undo: an arrangement is made by moving windows, not by filling in a
    /// form, so the page for it is where you go to give that up.
    Layout,
}

impl SettingsTab {
    const ALL: [Self; 6] = [
        Self::Meters,
        Self::Mixer,
        Self::Solo,
        Self::Graph,
        Self::Startup,
        Self::Layout,
    ];

    /// The message this page is named by. A key rather than the name itself:
    /// it is read off a tab in whatever language the surface is in.
    fn label(self) -> &'static str {
        match self {
            Self::Meters => "meters-title",
            Self::Mixer => "mixer-title",
            Self::Solo => "solo-title",
            Self::Graph => "clock-title",
            Self::Startup => "startup-title",
            Self::Layout => "layout-title",
        }
    }

    /// The same icon the page's subject wears elsewhere, so a tab is
    /// recognizable from whatever led here.
    fn icon(self) -> &'static str {
        match self {
            Self::Meters => "adjustments-vertical",
            Self::Mixer => "adjustments-horizontal",
            Self::Solo => "speaker-wave",
            Self::Graph => "clock",
            Self::Startup => "power",
            Self::Layout => "squares-2x2",
        }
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
    SetMix(MixConfig),
    /// Where a soloed strip is tapped.
    SetSolo(Insertion),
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
            Msg::SetMix(config) => {
                self.view.set_config(config);
                false
            }
            Msg::SetSolo(insertion) => {
                let next = SoloConfig { insertion };

                if next == props.solo {
                    return false;
                }

                let Ok(payload) = next.encode() else {
                    return false;
                };

                self.global
                    .set_config(SoloConfig::KEY, payload, SoloConfig::SCOPE);

                false
            }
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
            SettingsTab::Mixer => self.mixer_page(ctx),
            SettingsTab::Solo => self.solo_page(ctx),
            SettingsTab::Startup => self.startup_page(ctx),
            SettingsTab::Layout => self.layout_page(ctx),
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

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("meters-global-hint")}</span>

                {self.field("meters-attack", "meters-attack-hint", options(
                    &self.l10n,
                    Attack::ALL,
                    config.attack,
                    Attack::label,
                    link.callback(Msg::SetAttack),
                ))}

                {self.field("meters-release", "meters-release-hint", options(
                    &self.l10n,
                    Release::ALL,
                    config.release,
                    Release::label,
                    link.callback(Msg::SetRelease),
                ))}

                {self.field("meters-peak", "meters-peak-hint", options(
                    &self.l10n,
                    PeakHold::ALL,
                    config.peak,
                    PeakHold::label,
                    link.callback(Msg::SetPeak),
                ))}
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
        let readings = html! {
            <div class="rows clock-readings">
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
            </div>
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

                <div class="form-field">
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

                {self.field("clock-enforce", "clock-enforce-hint", html! {
                    <div class="form-toggle-group">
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
                })}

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
                    <div class="form-toggle-group">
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

    /// Which strips the mixer is showing, and how many of each at a time.
    ///
    /// These were a toolbar across the top of the mixer, which cost the surface
    /// a row of its height permanently to hold three decisions that are made
    /// once and then left alone. The mixer's titlebar keeps the one that is not
    /// — unlocking it — and everything else is here, a cog away.
    fn mixer_page(&self, ctx: &Context<Self>) -> Html {
        let config = self.view.config();
        let link = ctx.link();

        // One button per group rather than a hidden/shown pair. There are only
        // two states, so a pair spends twice the width to say the same thing and
        // asks which of them is lit to be read before it can be understood.
        let group = |label: &str, hint: &str, shown: bool, next: MixConfig| {
            let onclick = link.callback(move |_: MouseEvent| Msg::SetMix(next));

            self.field(
                label,
                hint,
                html! {
                    <button
                        type="button"
                        class={classes!("form-toggle", shown.then_some("active"))}
                        aria-pressed={shown.to_string()}
                        {onclick}
                    >
                        <span class={classes!("icon", if shown { "eye" } else { "eye-slash" })} />
                        <span>{self.l10n.text(if shown { "mixer-shown" } else { "mixer-hidden" })}</span>
                    </button>
                },
            )
        };

        let sizes = PAGE_SIZES.iter().map(|&size| {
            let label = if size == PAGE_ALL {
                self.l10n.text("mixer-page-all")
            } else {
                size.to_string()
            };

            let next = MixConfig {
                page_size: size,
                ..config
            };

            self.choice(
                label,
                config.page_size == size,
                link.callback(move |()| Msg::SetMix(next)),
            )
        });

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("mixer-hint")}</span>

                {group("mixer-inputs", "mixer-inputs-hint", config.show_inputs, MixConfig {
                    show_inputs: !config.show_inputs,
                    ..config
                })}
                {group("mixer-buses", "mixer-buses-hint", config.show_buses, MixConfig {
                    show_buses: !config.show_buses,
                    ..config
                })}
                {group("mixer-outputs", "mixer-outputs-hint", config.show_outputs, MixConfig {
                    show_outputs: !config.show_outputs,
                    ..config
                })}
                {group("mixer-dcas", "mixer-dcas-hint", config.show_dcas, MixConfig {
                    show_dcas: !config.show_dcas,
                    ..config
                })}

                {self.field("mixer-page-size", "mixer-page-size-hint", html! {
                    <div class="form-toggle-group">{ for sizes }</div>
                })}
            </div>
        }
    }

    /// How soloing listens.
    ///
    /// One setting for the whole machine, because the monitor is a physical
    /// output somebody is wearing: a cue that meant pre-fader through one
    /// session and post-fader through another would be answering a different
    /// question depending on who pressed it.
    ///
    /// Which outputs it is heard on is *not* set here — a monitor is a property
    /// of the port, set on the port, like everything else a port is. What this
    /// page does is say which ports currently are ones, because a solo with no
    /// monitor anywhere is silent and there would otherwise be nowhere that
    /// says so.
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

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("solo-hint")}</span>

                {self.field("solo-tap", "solo-tap-hint", html! {
                    <div class="form-toggle-group form-toggle-grid">{ for taps }</div>
                })}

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

    fn autostart(&self) -> GlobalAutostart {
        *self.global.autostart().borrow()
    }

    /// One named setting, with its explanation beside its name.
    fn field(&self, label: &str, hint: &str, control: Html) -> Html {
        html! {
            <div class="form-field">
                <label class="form-label">
                    {self.l10n.text(label)}
                    <Help text={self.l10n.text(hint)} />
                </label>
                {control}
            </div>
        }
    }

    /// One reported value, named.
    fn reading(&self, label: &str, value: String) -> Html {
        html! {
            <div class="columns clock-reading">
                <span class="fill">{self.l10n.text(label)}</span>
                <span class="clock-value">{value}</span>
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
        <div class="form-toggle-group">
            { for all.into_iter().map(button) }
        </div>
    }
}
