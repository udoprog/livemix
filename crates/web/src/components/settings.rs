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

use api::GraphConfig;
use musli_web::web03::prelude::*;
use serde::{Deserialize, Serialize};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::ballistics::{Attack, PeakHold, Release};
use crate::components::clock::{BufferSizes, frames, hz, latency_ms, limits};
use crate::components::meter::MeterConfig;
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::state::GlobalAutostart;
use crate::ui::Help;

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
    /// Whether livemix starts with the desktop session.
    Startup,
}

impl SettingsTab {
    const ALL: [Self; 3] = [Self::Meters, Self::Graph, Self::Startup];

    /// The message this page is named by. A key rather than the name itself:
    /// it is read off a tab in whatever language the surface is in.
    fn label(self) -> &'static str {
        match self {
            Self::Meters => "meters-title",
            Self::Graph => "clock-title",
            Self::Startup => "startup-title",
        }
    }

    /// The same icon the page's subject wears elsewhere, so a tab is
    /// recognizable from whatever led here.
    fn icon(self) -> &'static str {
        match self {
            Self::Meters => "adjustments-vertical",
            Self::Graph => "clock",
            Self::Startup => "power",
        }
    }
}

pub(crate) enum Msg {
    SetGlobal(Global),
    SetWs(ws::Handle),
    SetL10n(L10n),
    /// Show another page. Nothing moves here: it is the layout that decides,
    /// and it comes back as a prop.
    Pick(SettingsTab),
    ConfigSaved(Result<ws::RawPacket, ws::Error>),
    Forced(Result<ws::RawPacket, ws::Error>),
    AutostartSet(Result<ws::RawPacket, ws::Error>),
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
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The page on show, which is the layout's to decide.
    pub(crate) tab: SettingsTab,
    /// The meter settings as they currently stand.
    pub(crate) meters: MeterConfig,
    /// What livemix wants of the clock, as stored.
    pub(crate) graph: GraphConfig,
    pub(crate) ontab: Callback<SettingsTab>,
}

pub(crate) struct Settings {
    global: Global,
    _global_handle: ContextHandle<Global>,
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    /// One handle per thing that can be in flight, so that two settings changed
    /// in one gesture are never each other's cancelled request. Applying a
    /// quantum and storing one is the case that made this necessary, and the
    /// window only makes it easier to do two at once.
    set_meters: ws::Request,
    set_graph: ws::Request,
    force: ws::Request,
    set_autostart: ws::Request,
    /// Whether the buffer size menu is open, and the button it hangs off.
    sizes_open: bool,
    sizes_anchor: NodeRef,
}

impl Component for Settings {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");

        let (ws, _ws_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetWs))
            .expect_throw("missing ws");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect_throw("missing error sink");

        Self {
            global,
            _global_handle,
            ws,
            _ws_handle,
            l10n,
            _l10n_handle,
            errors,
            _errors_handle,
            set_meters: ws::Request::default(),
            set_graph: ws::Request::default(),
            force: ws::Request::default(),
            set_autostart: ws::Request::default(),
            sizes_open: false,
            sizes_anchor: NodeRef::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let props = ctx.props();

        match msg {
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetWs(ws) => {
                self.ws = ws;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Pick(tab) => {
                props.ontab.emit(tab);
                false
            }
            Msg::ConfigSaved(response) => {
                self.report(response, Message::UpdatingConfig);
                false
            }
            Msg::Forced(response) => {
                self.report(response, Message::ForcingQuantum);
                false
            }
            Msg::AutostartSet(response) => {
                self.report(response, Message::UpdatingConfig);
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
                self.force = self
                    .ws
                    .request()
                    .body(api::ForceQuantumRequest { quantum })
                    .on_raw_packet(ctx.link().callback(Msg::Forced))
                    .send();

                false
            }
            Msg::SetAutostart(enabled) => {
                if self.autostart().enabled == enabled {
                    return false;
                }

                self.set_autostart = self
                    .ws
                    .request()
                    .body(api::SetAutostartRequest { enabled })
                    .on_raw_packet(ctx.link().callback(Msg::AutostartSet))
                    .send();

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
                        class={classes!("settings-tab", active.then_some("selected"))}
                        aria-pressed={active.to_string()}
                        {onclick}
                    >
                        <span class={classes!("icon", tab.icon())} aria-hidden="true" />
                        <span class="settings-tab-text">{self.l10n.text(tab.label())}</span>
                    </button>
                </li>
            }
        });

        let page = match current {
            SettingsTab::Meters => self.meters_page(ctx),
            SettingsTab::Graph => self.graph_page(ctx),
            SettingsTab::Startup => self.startup_page(ctx),
        };

        html! {
            <div class="settings-window">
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

        self.set_meters = self
            .ws
            .request()
            .body(api::SetConfigRequest {
                key: MeterConfig::KEY.to_owned(),
                payload,
                scope: MeterConfig::SCOPE,
            })
            .on_raw_packet(ctx.link().callback(Msg::ConfigSaved))
            .send();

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

        self.set_graph = self
            .ws
            .request()
            .body(api::SetConfigRequest {
                key: GraphConfig::KEY.to_owned(),
                payload,
                scope: GraphConfig::SCOPE,
            })
            .on_raw_packet(ctx.link().callback(Msg::ConfigSaved))
            .send();

        false
    }

    /// Surface whatever came back from a request, which for these is only ever
    /// the acknowledgement or the reason there is none.
    fn report(&self, response: Result<ws::RawPacket, ws::Error>, message: Message) {
        if let Err(error) = self.try_ack(response, message) {
            self.errors.emit(error);
        }
    }

    fn try_ack(
        &self,
        response: Result<ws::RawPacket, ws::Error>,
        message: Message,
    ) -> Result<(), Error> {
        let packet = response.map_err(|error| Error::new(message.clone(), error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(message, error))?;
        Ok(())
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
