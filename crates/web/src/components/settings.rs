//! The settings window: everything about livemix that is a setting rather than
//! a mix.
//!
//! These were three dialogs, one per indicator in the status bar, which meant a
//! setting could only be changed with the surface it acts on hidden behind it:
//! the wrong way round for meter ballistics, whose whole effect is on meters
//! that the dialog was covering. As a window they sit beside the mixer instead,
//! and stay open while it is being worked on.
//!
//! Which page is showing is part of the layout rather than of this component,
//! and so belongs to the session like the windows themselves do: two people
//! looking through one session are looking at the same page. That is also why
//! it is [`Props::tab`] and [`Props::ontab`] rather than local state: nothing
//! here decides what it is showing, it is told.
//!
//! The pages are otherwise controlled in the same way the dialogs were: a
//! change is sent, and what is drawn is whatever comes back. Autostart is the
//! exception, and not by choice: it is a desktop entry the session's own
//! startup settings can change just as readily, so what was asked for and what
//! is true are not the same thing until the platform has agreed.

use std::mem;

use api::{Direction, GraphConfig, Insertion, SoloConfig, SoloMode, SoloRouting};
use musli::{Decode, Encode};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::components::ballistics::{Attack, PeakHold, Release};
use crate::components::clock::{BufferSizes, frames, hz, latency_ms, limits};
use crate::components::meter::{Headroom, MeterConfig, Silence};
use crate::components::mix_view::MixView;
use crate::components::{
    AnalyzerConfig, AnalyzerRange, AnalyzerScheme, Choice, ColorInput, Confirm, Select, SurfaceId,
    SurfaceView, Swatch, Switch, TapSelect,
};
use crate::l10n::{L10n, args};
use crate::state::GlobalAutostart;
use crate::state::Listener;
use crate::theme::{Theme, ThemeConfig};
use crate::ui::{Help, OpenWindows, SizeWatch, WindowKind};

/// Which page of the settings window is showing.
///
/// Stored in the layout, so a variant a client does not recognize would cost it
/// the whole arrangement of its windows. It is read with `#[musli(default)]`
/// against a page every build has, which makes an unknown page land on the
/// first one rather than on nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum SettingsTab {
    /// How every meter on the surface moves.
    #[default]
    Meters,
    /// How far every analyzer reads, and what its levels are coloured on.
    Analyzer,
    /// What livemix asks of the PipeWire graph clock.
    Graph,
    /// How soloing listens, and which outputs it is heard on.
    Solo,
    /// Whether livemix starts with the desktop session.
    Startup,
    /// Where livemix listens, which is the one setting that only takes effect
    /// when it is started again.
    Server,
    /// Where recordings are written.
    ///
    /// The one thing about tracks that is a setting rather than a mix, which is
    /// why it is here and not in the tracks window: what a lane holds is looked
    /// at there, and where the files land is the machine's business.
    Tracks,
    /// Every control surface this session has, open or not.
    ///
    /// A surface is *built* rather than configured, so there is nothing on this
    /// page to set: it is a list, because a thing that is built has to be
    /// findable again, and closing the window one is drawn in is not a decision
    /// to unmake it.
    Surfaces,
    /// How the surface itself is arranged. Nothing to set, only the one thing
    /// to undo: an arrangement is made by moving windows, not by filling in a
    /// form, so the page for it is where you go to give that up.
    Layout,
}

impl SettingsTab {
    const ALL: [Self; 9] = [
        Self::Meters,
        // Beside the meters: both are about how a level is *read*, and the one
        // answer they share — the headroom — is on the page above.
        Self::Analyzer,
        Self::Solo,
        Self::Graph,
        // Beside the graph: both are about what livemix does with the machine
        // it is running on rather than with the mix.
        Self::Tracks,
        // Beside startup rather than beside the clock: both are about how this
        // server is reached and run rather than about what it does to audio,
        // and both are settings livemix does not own alone.
        Self::Server,
        Self::Startup,
        // Beside the layout: both are about the workspace rather than about the
        // mix, and both are lists of things a hand made and can unmake.
        Self::Surfaces,
        Self::Layout,
    ];

    /// The message this page is named by. A key rather than the name itself:
    /// it is read off a tab in whatever language the surface is in.
    fn label(self) -> &'static str {
        match self {
            Self::Meters => "meters-title",
            Self::Analyzer => "analyzer-title",
            Self::Solo => "solo-title",
            Self::Graph => "clock-title",
            Self::Startup => "startup-title",
            Self::Server => "server-title",
            Self::Tracks => "tracks-title",
            Self::Surfaces => "surfaces-title",
            Self::Layout => "layout-title",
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
            Self::Analyzer => "analyzer",
            Self::Solo => "solo",
            Self::Graph => "graph",
            Self::Startup => "startup",
            Self::Server => "server",
            Self::Tracks => "tracks",
            Self::Surfaces => "surfaces",
            Self::Layout => "layout",
        }
    }

    /// The same icon the page's subject wears elsewhere, so a tab is
    /// recognizable from whatever led here.
    fn icon(self) -> &'static str {
        match self {
            Self::Meters => "adjustments-vertical",
            // The analyzer window's own picture, so a tab is recognizable from
            // the plot it is about.
            Self::Analyzer => "chart-bar",
            Self::Solo => "speaker-wave",
            Self::Graph => "clock",
            Self::Startup => "power",
            Self::Server => "globe-alt",
            // The same picture the tracks window wears, so a tab is
            // recognizable from whatever led here.
            Self::Tracks => "film",
            // The surface's own picture, and the one the status bar's row that
            // makes one wears.
            Self::Surfaces => "squares-2x2",
            Self::Layout => "rectangle-group",
        }
    }
}

/// How narrow the window has to get before the rail goes on top. A page here is
/// paragraphs of explanation, and what is left of one squeezed in beside a rail
/// cannot be read at all, which is worse than a row of tabs costing the page a
/// little of its height.
const NARROW_BELOW: f64 = 30.0 * 16.0;

pub(crate) enum Msg {
    /// Something this component reads moved.
    Changed,
    SetL10n(L10n),
    SetMixView(MixView),
    SetSurfaceView(SurfaceView),
    /// Read the desk in the dark, or in daylight.
    SetTheme(Theme),
    SetOpenWindows(OpenWindows),
    /// Show a surface, making its window if it has none. This is how a surface
    /// that was closed is reached again.
    ShowSurface(SurfaceId),
    /// Make one, and open it. A surface with nothing on it is what a
    /// right-click has to have somewhere to land.
    AddSurface,
    /// Set one surface's colour, or `Color::EMPTY` to put it back to the one its
    /// identifier gives it.
    SetSurfaceColor(SurfaceId, api::Color),
    /// Arm or disarm the confirmation over one surface's remove button.
    ArmForgetSurface(Option<SurfaceId>),
    /// Unmake one for good, cells and all.
    ForgetSurface(SurfaceId),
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
    /// Where a level stops reading as comfortable, which every meter, every peak
    /// readout and the analyzer's own colours are banded by.
    SetHeadroom(Headroom),
    /// Where a meter's scale bottoms out.
    SetSilence(Silence),
    /// How far down every analyzer reads by default.
    SetAnalyzerRange(AnalyzerRange),
    /// What an analyzer's levels are coloured on.
    SetAnalyzerScheme(AnalyzerScheme),
    /// Open or close the buffer size menu.
    ToggleSizes(bool),
    /// Want this quantum, or `None` to leave the graph to negotiate its own.
    SetQuantum(Option<u32>),
    SetEnforce(bool),
    /// Whether the audio thread asks to preempt the rest of the machine, or
    /// `None` to leave it to however the server was launched.
    ///
    /// The third state is what the reset lands on, and it is a real answer rather
    /// than an absence: whether realtime is available at all depends on how the
    /// machine is set up, so "as livemix was started" is a better default than
    /// anything a browser could have stored.
    SetRealtime(Option<bool>),
    /// Write the graph's forced quantum now, or release it with `None`.
    Force(Option<u32>),
    SetAutostart(bool),
    /// Listen on this host, keeping the port. Leaves the custom field, since
    /// picking from the list is choosing something else.
    SetHost(String),
    /// Type an address the list does not offer. Nothing is stored by this: it
    /// opens the field, and the field stores what is typed into it when it is
    /// committed.
    CustomHost,
    /// Listen on this port, or on one the machine picks with `None`.
    SetPort(Option<u16>),
    /// Give the stored address up, so that whatever the server was launched
    /// with stands again.
    ClearBind,
    /// Write recordings here. An empty string gives the choice up, leaving the
    /// data directory livemix picks for itself.
    SetTracksDirectory(String),
    SetZoomFocus(api::ZoomFocus),
    SetReturnOnStop(bool),
    /// Ask the server to restart onto what is stored, and follow it there.
    ApplyRestart,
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
    /// How every analyzer is read, as stored.
    pub(crate) analyzer: AnalyzerConfig,
    /// What livemix wants of the clock, as stored.
    pub(crate) graph: GraphConfig,
    /// How soloing listens, as stored.
    pub(crate) solo: SoloConfig,
    /// Where livemix is asked to listen, as stored, which is not the same as
    /// where it *is* listening. What it is actually on comes from the server,
    /// through `Global::server`, and the difference between the two is the
    /// whole of what the page has to say.
    pub(crate) server: api::ServerConfig,
    /// Where recordings are written, as stored. What is *used* when nothing is
    /// stored comes from the server, through `Global::transport`, for the reason
    /// the bound address does: only the server can ask the platform.
    pub(crate) tracks: api::TracksConfig,
    /// Which desk this browser is reading, as stored. Passed through like the
    /// rest; what *draws* it is the stylesheet, and `crate::theme` is what puts
    /// it in force.
    pub(crate) theme: ThemeConfig,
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
    _server: Listener<()>,
    _ports: Listener<crate::state::Change<api::PortId>>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// What the mixer is showing. Read from context rather than passed down,
    /// because it is owned above both this window and the mixer it describes:
    /// the two are looking at one thing from either side.
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    /// Every control surface this session has, which the Surfaces page lists.
    /// Read from context for the reason [`Self::view`] is: they are owned above
    /// both this window and the surfaces themselves.
    surfaces: SurfaceView,
    _surfaces_handle: ContextHandle<SurfaceView>,
    /// Where a surface is asked for, which is the only thing this window does
    /// that is about a window rather than about a setting.
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// Which surface's remove button is asking, and the button it hangs off.
    /// One anchor, because one question is armed at a time.
    forget: Option<SurfaceId>,
    forget_anchor: NodeRef,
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
    width: SizeWatch,
    narrow: bool,
    /// Whether the address field is being typed into rather than picked from
    /// the list.
    ///
    /// A mode rather than a draft: the field itself is controlled like every
    /// other control on these pages, and commits when it is committed. What this
    /// answers is the question the list cannot: an address that *is* one of the
    /// offered ones is not custom, so pressing Custom while livemix is on
    /// `localhost` would otherwise open a field that closed again immediately.
    custom_host: bool,
    /// What is being waited for, once a restart has been asked for.
    ///
    /// The page cannot be told when the server comes back, because the socket
    /// that would tell it is one of the things that goes. So this is what is
    /// drawn instead of the apply button, and `ui::follow` is what watches for
    /// the new address on its own.
    restarting: Option<Restarting>,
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
        // The addresses this machine has, which move when a cable is plugged in
        // or a tunnel comes up, and where the server actually ended up.
        let _server = global.on_server(ctx.link().callback(|()| Msg::Changed));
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

        let (surfaces, _surfaces_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetSurfaceView))
            .expect_throw("missing surface view");

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

        Self {
            global,
            _global_handle,
            _clock,
            _autostart,
            _server,
            _ports,
            l10n,
            _l10n_handle,
            view,
            _view_handle,
            surfaces,
            _surfaces_handle,
            open_windows,
            _open_windows_handle,
            forget: None,
            forget_anchor: NodeRef::default(),
            sizes_open: false,
            sizes_anchor: NodeRef::default(),
            root: NodeRef::default(),
            width: SizeWatch::new(),
            narrow: false,
            custom_host: false,
            restarting: None,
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
            Msg::SetSurfaceView(surfaces) => {
                self.surfaces = surfaces;
                true
            }
            Msg::SetTheme(theme) => self.store_theme(ctx, ThemeConfig { theme }),
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::ShowSurface(id) => {
                self.open_windows.show(WindowKind::Surface(id));
                false
            }
            Msg::AddSurface => {
                // Made and then shown, in that order, which is what the
                // provider nesting in `main.rs` is arranged around: the window
                // manager places a window exactly once, and it cannot place one
                // showing a surface it has not been told about. Same as
                // `components::control_menu`'s own add.
                let id = self.surfaces.add_surface();
                self.open_windows.show(WindowKind::Surface(id));
                false
            }
            Msg::SetSurfaceColor(id, color) => {
                self.surfaces.set_color(id, color);
                false
            }
            Msg::ArmForgetSurface(id) => {
                self.forget = id;
                true
            }
            Msg::ForgetSurface(id) => {
                self.forget = None;

                // Closed first, then unmade. `WindowManager::prune` forgets a
                // *closed* window whose subject has gone, which is where the row
                // goes and is the only place that can reach one — but it says
                // nothing about a window still on screen, and a panel drawing a
                // surface that no longer exists is what the removal has to take
                // away first.
                self.open_windows.close(WindowKind::Surface(id));
                self.surfaces.remove_surface(id);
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
            Msg::SetHeadroom(headroom) => self.store_meters(
                ctx,
                MeterConfig {
                    headroom,
                    ..props.meters
                },
            ),
            Msg::SetSilence(silence) => self.store_meters(
                ctx,
                MeterConfig {
                    silence,
                    ..props.meters
                },
            ),
            Msg::SetAnalyzerRange(range) => self.store_analyzer(
                ctx,
                AnalyzerConfig {
                    range,
                    ..props.analyzer
                },
            ),
            Msg::SetAnalyzerScheme(scheme) => self.store_analyzer(
                ctx,
                AnalyzerConfig {
                    scheme,
                    ..props.analyzer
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
            Msg::SetRealtime(realtime) => self.store_graph(
                ctx,
                GraphConfig {
                    realtime,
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
            Msg::SetHost(host) => {
                // The custom row's field commits whatever was typed, and an
                // emptied field is not an address to store: the setting stays
                // where it was, which the field already shows.
                if host.is_empty() {
                    return false;
                }

                self.custom_host = false;
                self.store_bind(ctx, |bind| bind.host = host);
                true
            }
            Msg::CustomHost => {
                if self.custom_host {
                    return false;
                }

                self.custom_host = true;
                true
            }
            Msg::SetPort(port) => {
                self.store_bind(ctx, |bind| bind.port = port.unwrap_or(api::Bind::RANDOM));
                false
            }
            Msg::SetTracksDirectory(directory) => {
                let directory = directory.trim();

                // Empty is not a path, it is the choice being given up: what
                // livemix picks for itself stands again, which is what the
                // placeholder in the field already says.
                let next = api::TracksConfig {
                    directory: (!directory.is_empty()).then(|| std::path::PathBuf::from(directory)),
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::SetZoomFocus(zoom_focus) => {
                let next = api::TracksConfig {
                    zoom_focus,
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::SetReturnOnStop(return_on_stop) => {
                let next = api::TracksConfig {
                    return_on_stop,
                    ..ctx.props().tracks.clone()
                };

                self.store_tracks(ctx, next);
                true
            }
            Msg::ClearBind => {
                self.custom_host = false;
                self.store_server(ctx, api::ServerConfig { bind: None });
                true
            }
            Msg::ApplyRestart => {
                // Started before the request rather than after it, because the
                // first attempt is deliberately delayed and the request is the
                // slower half: what must not happen is this page sitting on a
                // dead socket with nothing watching for the new address.
                self.restarting = Some(match self.restart_origin(ctx) {
                    Some(origin) => {
                        crate::ui::follow(origin.clone());
                        Restarting::Following(origin)
                    }
                    None => Restarting::Lost,
                });

                self.global.restart();
                true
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
            SettingsTab::Analyzer => self.analyzer_page(ctx),
            SettingsTab::Graph => self.graph_page(ctx),
            SettingsTab::Solo => self.solo_page(ctx),
            SettingsTab::Startup => self.startup_page(ctx),
            SettingsTab::Server => self.server_page(ctx),
            SettingsTab::Tracks => self.tracks_page(ctx),
            SettingsTab::Surfaces => self.surfaces_page(ctx),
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
    /// meter follows at once: that is the point of it being here rather than
    /// on each strip.
    fn meters_page(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().meters;
        let link = ctx.link();
        let fresh = MeterConfig::default();

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("meters-global-hint")}</span>

                {self.chooser("meters-attack", "meters-attack-hint",
                    self.named(Attack::ALL, |value| value.label()),
                    config.attack,
                    link.callback(Msg::SetAttack),
                    link.callback(move |()| Msg::SetAttack(fresh.attack)))}

                {self.chooser("meters-release", "meters-release-hint",
                    self.named(Release::ALL, |value| value.label()),
                    config.release,
                    link.callback(Msg::SetRelease),
                    link.callback(move |()| Msg::SetRelease(fresh.release)))}

                {self.chooser("meters-peak", "meters-peak-hint",
                    self.named(PeakHold::ALL, |value| value.label()),
                    config.peak,
                    link.callback(Msg::SetPeak),
                    link.callback(move |()| Msg::SetPeak(fresh.peak)))}

                // The two answers here that are *values* rather than words, so
                // they are the ones whose rows read the value; see
                // `Headroom::label`.
                {self.chooser("meters-headroom", "meters-headroom-hint",
                    valued(Headroom::ALL, |value| value.label()),
                    config.headroom,
                    link.callback(Msg::SetHeadroom),
                    link.callback(move |()| Msg::SetHeadroom(fresh.headroom)))}

                {self.chooser("meters-silence", "meters-silence-hint",
                    valued(Silence::ALL, |value| value.label()),
                    config.silence,
                    link.callback(Msg::SetSilence),
                    link.callback(move |()| Msg::SetSilence(fresh.silence)))}
            </div>
        }
    }

    /// How every analyzer on the surface is read.
    ///
    /// A page of its own beside the meters rather than two more rows on that
    /// one: a meter is a ladder read by height and an analyzer is a field read
    /// by colour, so how far each reaches and what its colours mean are two
    /// questions about two pictures. The one they share stays where every meter
    /// reads it from — the headroom is on the page above, and both of the ramps
    /// here turn on it.
    fn analyzer_page(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().analyzer;
        let link = ctx.link();
        let fresh = AnalyzerConfig::default();

        // **The two answers on this page carry a name as well as a label.**
        // Both are also a run of chips beside a plot, which a browser test
        // presses by the same name — so the page and the panel are reached the
        // same way, and the scheme's own label is a word in whatever language
        // the page is being read in.
        let ranges = AnalyzerRange::ALL
            .into_iter()
            .map(|value| Choice::new(value, value.label()).key(value.test_name()))
            .collect();

        let schemes = AnalyzerScheme::ALL
            .into_iter()
            .map(|value| Choice::new(value, self.l10n.text(value.label())).key(value.test_name()))
            .collect();

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("analyzer-global-hint")}</span>

                // A value, like the headroom's, so its row reads the number
                // rather than a word to translate; see `AnalyzerRange::label`.
                {self.chooser("analyzer-range", "analyzer-range-hint",
                    ranges,
                    config.range,
                    link.callback(Msg::SetAnalyzerRange),
                    link.callback(move |()| Msg::SetAnalyzerRange(fresh.range)))}

                {self.chooser("analyzer-scheme", "analyzer-scheme-hint",
                    schemes,
                    config.scheme,
                    link.callback(Msg::SetAnalyzerScheme),
                    link.callback(move |()| Msg::SetAnalyzerScheme(fresh.scheme)))}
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
                {self.reading("clock-format", clock.format.clone().map_or_else(
                    || self.l10n.text("clock-unknown"),
                    AttrValue::from,
                ))}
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
            Some(quantum) => AttrValue::from(
                self.l10n
                    .msg("clock-frames", &args([("frames", quantum.to_string())])),
            ),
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

        // Livemix's own thread rather than the graph, and ruled off from it for
        // that reason: the buffer size is the whole machine's, this is ours.
        //
        // The switch is drawn from what the server says it is asking for rather
        // than from the stored setting, because the stored setting has a third
        // state meaning "however livemix was launched" and only the server knows
        // what that was. Exactly how autostart is drawn, and for the same reason.
        // A platform with no mechanism gets no switch at all.
        let realtime = clock.realtime_supported.then(|| {
            // Not the `wanted` above, which is the quantum.
            let asking = clock.realtime_wanted;

            html! {
                <>
                    <div class="form-rule" />

                    {self.setting(
                        "clock-realtime",
                        "clock-realtime-hint",
                        self.switch(
                            "clock-realtime",
                            asking,
                            link.callback(|on| Msg::SetRealtime(Some(on))),
                        ),
                        Some(link.callback(|()| Msg::SetRealtime(GraphConfig::default().realtime))),
                    )}

                    // What was actually granted, which is not what was asked for
                    // on a machine with no realtime to give. Below the switch
                    // rather than up among the graph's readings: it is the answer
                    // to the control directly above it.
                    {self.reading("clock-realtime-state", self.l10n.text(match clock.realtime {
                        api::Realtime::Normal => "clock-realtime-normal",
                        api::Realtime::Direct => "clock-realtime-direct",
                        api::Realtime::Rtkit => "clock-realtime-rtkit",
                        api::Realtime::Denied => "clock-realtime-denied",
                    }))}

                    // Said only when it is the answer, and it is the one state
                    // here nobody can do anything about from inside livemix.
                    {(clock.realtime == api::Realtime::Denied).then(|| html! {
                        <span class="form-hint">{self.l10n.text("clock-realtime-denied-hint")}</span>
                    })}
                </>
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
                        class="btn value-select fill"
                        aria-haspopup="menu"
                        aria-expanded={sizes_open.to_string()}
                        onclick={link.callback(move |_: MouseEvent| Msg::ToggleSizes(!sizes_open))}
                    >
                        <span class="fill">{size_label}</span>
                        <span class="icon chevron-down" />
                    </button>
                    {sizes}
                </div>

                {self.setting(
                    "clock-enforce",
                    "clock-enforce-hint",
                    self.switch("clock-enforce", config.enforce, link.callback(Msg::SetEnforce)),
                    Some(link.callback(|()| Msg::SetEnforce(GraphConfig::default().enforce))),
                )}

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

                {realtime}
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

                {self.field(
                    "startup-enabled",
                    "startup-enabled-hint",
                    self.switch(
                        "startup-enabled",
                        autostart.enabled,
                        link.callback(Msg::SetAutostart),
                    ),
                )}
            </div>
        }
    }

    /// Where livemix listens, which is the one setting it cannot apply to
    /// itself while it runs.
    ///
    /// So the page stores and does not apply, and says so. That is the shape the
    /// clock page already has (storing a buffer size is not writing one to the
    /// graph), for a much stronger version of the same reason: the address is
    /// the one this browser is connected *through*, so applying it as it was
    /// typed would take the page away mid-word, and half a typed address is an
    /// address nothing is reachable at.
    ///
    /// The apply button is therefore separate, it only appears once what is
    /// stored differs from what is running, and it says where it will leave you
    /// before it is pressed.
    fn server_page(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let link = ctx.link();

        let server = self.global.server().borrow();

        let stored = props.server.bind.clone();
        let bind = stored.clone().unwrap_or_else(api::Bind::local);

        // Two named choices, and then whatever this machine actually has. The
        // loopback addresses are left out of the list because the first choice
        // already is one, and `127.0.0.1` offered twice, once under its own
        // name, is two ways to pick the same thing.
        //
        // Every row is the same two things, what the choice is called and the
        // address picking it stores, so the run is read down either column: an
        // interface against the address it offers, and the named choices against
        // the numbers they stand for. A row saying only one of the two would be
        // the one row in the table whose value has to be guessed at.
        let mut offered: Vec<(String, Html)> = vec![
            (
                api::Bind::LOOPBACK.to_owned(),
                self.named_host(&self.l10n.text("server-host-local"), api::Bind::LOOPBACK),
            ),
            (
                api::Bind::ANY.to_owned(),
                self.named_host(&self.l10n.text("server-host-any"), api::Bind::ANY),
            ),
        ];

        for address in &server.addresses {
            if address.loopback {
                continue;
            }

            offered.push((
                address.address.clone(),
                self.named_host(&address.name, &address.address),
            ));
        }

        // An address the list does not hold is being typed, or was typed on a
        // machine that had an interface this one does not: either way the field
        // has to be there, or the setting would be one nothing on the page could
        // show.
        let custom = self.custom_host || !offered.iter().any(|(host, _)| *host == bind.host);

        let hosts = offered
            .into_iter()
            .map(|(host, label)| {
                let active = !custom && host == bind.host;
                let pick = host.clone();

                self.choice(
                    label,
                    active,
                    link.callback(move |()| Msg::SetHost(pick.clone())),
                )
            })
            .collect::<Vec<_>>();

        // `onchange` rather than `oninput`: an address is only an address once
        // it has been finished, and storing every keystroke would write `1`,
        // `19`, `192` and so on to a row every other browser is watching.
        let onhost = link.callback(|e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::SetHost(input.value().trim().to_owned())
        });

        // The field is part of the Custom row itself, so it is always there to
        // be typed into. It only carries the address while Custom is what is
        // picked: showing the offered address that is actually stored would be
        // the same value said twice on two rows.
        let host_value = if custom {
            bind.host.clone()
        } else {
            String::new()
        };

        let host_field = html! {
            <input
                class="input-text"
                type="text"
                data-test="server-host-custom"
                value={host_value}
                onchange={onhost}
            />
        };

        let auto = bind.is_random();

        // What the Fixed row's field holds. Whatever is already set, unless
        // nothing is, and then the port livemix used to have, which is as good
        // a starting point as any and is the number an old bookmark holds.
        let fixed = if auto { SUGGESTED_PORT } else { bind.port };

        let onport = link.callback(move |e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            // Something that is not a number leaves the port where it was.
            // Refusing it outright would need somewhere to say so, and there is
            // nothing wrong here that the field not having changed does not say.
            let port = input.value().trim().parse::<u16>().unwrap_or(fixed);
            Msg::SetPort(Some(port))
        });

        let port_field = html! {
            <input
                class="input-text input-short"
                type="number"
                min="1"
                max="65535"
                data-test="server-port-value"
                value={fixed.to_string()}
                onchange={onport}
            />
        };

        // livemix has no authentication of any kind, so this is not a footnote:
        // anything that can reach the address can mix, mute and reconfigure the
        // audio on this machine.
        let warning = (!bind.is_local()).then(|| {
            html! {
                <div class="banner banner-warning form-wide" data-test="server-remote-warning">
                    {self.l10n.text("server-remote-warning")}
                </div>
            }
        });

        // Nothing stored is not the same as `localhost:0` stored, even though
        // the controls above show the same thing for both: one is livemix's own
        // default and moves if that default ever does, the other is a decision.
        let unset = stored.is_none().then(|| {
            html! {
                <span class="form-hint form-wide" data-test="server-unset">
                    {self.l10n.text("server-unset-hint")}
                </span>
            }
        });

        let pending = stored != server.launched;

        let action = match &self.restarting {
            Some(Restarting::Following(origin)) => Some(html! {
                <span class="form-value" data-test="server-restarting">
                    {self.l10n.msg("server-restarting", &args([("url", origin.clone())]))}
                </span>
            }),
            // Nothing is watching for it, because there is nothing to watch:
            // said plainly rather than by leaving a page that never moves.
            Some(Restarting::Lost) => Some(html! {
                <span class="form-value" data-test="server-restarting">
                    {self.l10n.text("server-restarting-lost")}
                </span>
            }),
            None if pending => Some(html! {
                <>
                    <button
                        type="button"
                        class="btn btn-primary"
                        data-test="server-apply"
                        onclick={link.callback(|_: MouseEvent| Msg::ApplyRestart)}
                    >
                        <span class="icon arrow-path" aria-hidden="true" />
                        <span>{self.l10n.text("server-apply")}</span>
                    </button>
                    <span class="form-hint">{self.follow_hint(ctx, &stored)}</span>
                </>
            }),
            None => None,
        };

        let pending_field =
            action.map(|action| self.field("server-pending", "server-pending-hint", action));

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("server-hint")}</span>

                {self.setting("server-address", "server-address-hint", html! {
                    <div class="segmented-column segmented-table" data-test="server-host">
                        { for hosts }
                        {self.choice_field(
                            self.l10n.text("server-host-custom"),
                            custom,
                            link.callback(|()| Msg::CustomHost),
                            host_field,
                        )}
                    </div>
                }, Some(link.callback(|()| Msg::ClearBind)))}

                {self.field("server-port", "server-port-hint", html! {
                    <div class="segmented-column segmented-table" data-test="server-port">
                        {self.choice(
                            self.l10n.text("server-port-auto"),
                            auto,
                            link.callback(|()| Msg::SetPort(None)),
                        )}
                        {self.choice_field(
                            self.l10n.text("server-port-fixed"),
                            !auto,
                            link.callback(move |()| Msg::SetPort(Some(fixed))),
                            port_field,
                        )}
                    </div>
                })}

                {warning}
                {unset}

                {self.reading("server-bound", server.bound.clone())}

                {pending_field}
            </div>
        }
    }

    /// What pressing apply will do to this page, said before it is pressed.
    ///
    /// Three answers, because there are three cases and they are not shades of
    /// each other: livemix comes back somewhere this page can be sent, it comes
    /// back on a port nothing can know in advance, or the stored address is
    /// being given up and what stands instead is a command line no browser has
    /// ever seen.
    fn follow_hint(&self, ctx: &Context<Self>, stored: &Option<api::Bind>) -> AttrValue {
        let Some(bind) = stored else {
            return self.l10n.text("server-follow-command-line");
        };

        if bind.is_random() {
            return self.l10n.text("server-follow-random");
        }

        match self.restart_origin(ctx) {
            Some(origin) => {
                AttrValue::from(self.l10n.msg("server-follow", &args([("url", origin)])))
            }
            None => self.l10n.text("server-follow-random"),
        }
    }

    /// Where livemix is expected to come back, as a whole origin this page can
    /// be sent to, or `None` if that cannot be worked out from here.
    fn restart_origin(&self, ctx: &Context<Self>) -> Option<String> {
        let bind = ctx.props().server.bind.as_ref()?;

        // A port the machine picks is one nothing knows until it has been
        // picked, and the server that would have said is the one restarting.
        if bind.is_random() {
            return None;
        }

        // A wildcard is not somewhere a browser can be sent. It is also not a
        // move as far as this page is concerned: a server listening on every
        // interface is still listening on the one this page arrived over.
        let host = if is_wildcard(&bind.host) {
            crate::ui::current_host()?
        } else {
            bind.host.clone()
        };

        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        };

        Some(format!(
            "{}{host}:{}",
            crate::ui::current_scheme(),
            bind.port
        ))
    }

    /// How soloing listens.
    ///
    /// One setting for the whole machine, because the monitor is a physical
    /// output somebody is wearing: a cue that meant pre-fader through one
    /// session and post-fader through another would be answering a different
    /// question depending on who pressed it. Solo safe is the exception, and is
    /// per-strip, so it is set on the strip.
    ///
    /// Which outputs the cue is heard on is *not* set here: a monitor is a
    /// property of the port, set on the port, like everything else a port is.
    /// What this page does is say which ports currently are ones, because that
    /// is what `Auto` reads to decide between a cue and an in-place solo, and
    /// there would otherwise be nowhere that says so.
    fn solo_page(&self, ctx: &Context<Self>) -> Html {
        let solo = ctx.props().solo;
        let link = ctx.link();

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

        let modes = SoloMode::ALL
            .into_iter()
            .map(|mode| Choice::new(mode, self.l10n.text(mode_label(mode))))
            .collect::<Vec<_>>();

        // `Auto` is the one mode whose meaning depends on the machine, and the
        // surprise in it is that flagging an output as a monitor silently
        // changes what solo does. Saying which of the two is actually in force
        // is what turns that from a surprise into a setting.
        let in_force = matches!(solo.mode, SoloMode::Auto).then(|| {
            let routing = solo.mode.resolve(has_monitor);

            html! {
                <span class="form-hint" data-test="solo-mode-in-force">
                    {self.l10n.msg("solo-mode-in-force", &args([
                        ("mode", self.l10n.text(routing_label(routing)).to_string()),
                    ]))}
                </span>
            }
        });

        // In place there is no cue to trim (a soloed strip is heard at the
        // level it is mixed at), so the control is not there rather than there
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

                // The same control every other closed choice on these pages is,
                // and the reading under it is what `Auto` resolved to; see
                // `Settings::chooser`, which is this said in one call for the
                // rows that have nothing under them.
                {self.setting("solo-mode", "solo-mode-hint", html! {
                    <>
                        <Select<SoloMode>
                            current={solo.mode}
                            options={modes}
                            prompt={self.l10n.text("solo-mode")}
                            help={self.l10n.text("solo-mode-hint")}
                            test="solo-mode"
                            onchange={link.callback(Msg::SetSoloMode)} />
                        {in_force}
                    </>
                }, Some(link.callback(move |()| Msg::SetSoloMode(fresh.mode))))}

                // The same button the strip's own tap is, and the same menu
                // behind it: it is the same four points on the same strip, so a
                // second way of naming them here would be two vocabularies for
                // one set of places.
                {self.setting("solo-tap", "solo-tap-hint", html! {
                    <TapSelect
                        current={solo.insertion}
                        prompt={self.l10n.text("solo-tap")}
                        test="solo-tap"
                        onchange={link.callback(Msg::SetSolo)} />
                }, Some(link.callback(move |()| Msg::SetSolo(fresh.insertion))))}

                {self.setting(
                    "solo-mute",
                    "solo-mute-hint",
                    self.switch(
                        "solo-mute",
                        solo.ignores_mute,
                        link.callback(Msg::SetSoloIgnoresMute),
                    ),
                    Some(link.callback(move |()| Msg::SetSoloIgnoresMute(fresh.ignores_mute))),
                )}

                {self.setting(
                    "solo-exclusive",
                    "solo-exclusive-hint",
                    self.switch(
                        "solo-exclusive",
                        solo.exclusive,
                        link.callback(Msg::SetSoloExclusive),
                    ),
                    Some(link.callback(move |()| Msg::SetSoloExclusive(fresh.exclusive))),
                )}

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

    /// How the surface is arranged, which is not set here: it is set by moving
    /// windows about. What this page offers is the one thing moving windows
    /// cannot do, which is to give the whole arrangement up at once.
    ///
    /// The settings window is itself part of that arrangement, so a reset takes
    /// this page off the screen with everything else. That is the confirmation.
    /// Where recordings are written.
    ///
    /// One setting and one reading, and the difference between them is the whole
    /// of what the page has to say: what has been *chosen*, which may be
    /// nothing, and what livemix is actually writing into, which it resolved
    /// against this machine. A page that showed only the first would leave the
    /// default a mystery; one that showed only the second would make a choice
    /// look like a fact.
    fn tracks_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let stored = ctx.props().tracks.directory.clone();

        let value = stored
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();

        // On change rather than on input, like the address field above and for
        // the same reason: a path is committed once it has been typed, and
        // storing every keystroke would write a row every other browser is
        // watching for each letter of it.
        let onchange = link.callback(|e: Event| {
            let input: HtmlInputElement = e.target_unchecked_into();
            Msg::SetTracksDirectory(input.value())
        });

        let in_use = self.global.transport().borrow().directory.clone();

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("tracks-directory-hint")}</span>

                {self.setting(
                    "tracks-directory",
                    "tracks-directory-detail",
                    html! {
                        <input
                            type="text"
                            // `.input-text`, which is what every other field on
                            // this page is. It said `.form-control`, which is a
                            // class no stylesheet here defines — so the field
                            // was drawn as whatever a bare `<input>` is, beside
                            // half a dozen that were not.
                            class="input-text"
                            data-test="tracks-directory"
                            placeholder={self.l10n.text("tracks-directory-default")}
                            {value}
                            {onchange}
                        />
                    },
                    Some(link.callback(|()| Msg::SetTracksDirectory(String::new()))),
                )}

                // What is actually being written into, which is the answer when
                // nothing has been chosen and the confirmation when something
                // has. Empty on a machine with no data directory at all, where
                // recording is simply unavailable.
                {self.field("tracks-directory-in-use", "tracks-directory-in-use-hint", html! {
                    <span class="form-reading" data-test="tracks-directory-in-use">
                        {if in_use.is_empty() {
                            self.l10n.text("tracks-directory-none").to_string()
                        } else {
                            in_use
                        }}
                    </span>
                })}

                <div class="form-rule" />

                // A zoom has to hold something still, and which of the two is
                // right depends on what the hand is doing rather than on
                // anything livemix can work out; see `api::ZoomFocus`.
                {self.chooser("tracks-zoom-focus", "tracks-zoom-focus-hint",
                    self.named(api::ZoomFocus::ALL, |focus| match focus {
                        api::ZoomFocus::Playhead => "tracks-zoom-focus-playhead",
                        api::ZoomFocus::Pointer => "tracks-zoom-focus-pointer",
                    }),
                    ctx.props().tracks.zoom_focus,
                    link.callback(Msg::SetZoomFocus),
                    link.callback(|()| {
                        Msg::SetZoomFocus(api::TracksConfig::default().zoom_focus)
                    }))}

                // Rehearsing a passage against editing one; see
                // `api::TracksConfig::return_on_stop`.
                {self.setting(
                    "tracks-return",
                    "tracks-return-hint",
                    self.switch(
                        "tracks-return",
                        ctx.props().tracks.return_on_stop,
                        link.callback(Msg::SetReturnOnStop),
                    ),
                    Some(link.callback(|()| {
                        Msg::SetReturnOnStop(api::TracksConfig::default().return_on_stop)
                    })),
                )}
            </div>
        }
    }

    /// Every control surface this session has, open or not.
    ///
    /// **A surface outlives the window it is drawn in**, which is why this page
    /// exists at all: closing that window used to unmake the surface with it, so
    /// a grid built control by control was one press from gone and there was
    /// nothing anywhere that listed what had been built. A mixer is still the
    /// other way round — it is made from the status bar and holds nothing but a
    /// set of hidden strips — and the difference is what a thing *is*, not how
    /// its window behaves.
    fn surfaces_page(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let rows = self.surfaces.ids().into_iter().map(|id| {
            let config = self.surfaces.config(id);
            let armed = self.forget == Some(id);

            let count = self
                .l10n
                .msg("surfaces-controls", &args([("count", config.cells.len())]));

            html! {
                // **A card per surface, and the run inside it wraps.** It was a
                // `.form-toggle` in a `.segmented-table` — a two-column subgrid
                // whose second column held the count and the bin in a `.columns`
                // that would not shrink — so in a side dock the row ran off the
                // right edge and the page scrolled sideways. A settings page has
                // no business scrolling sideways: what a narrow panel should do
                // is put the controls on the next line, which is what a wrapping
                // flex row does and what a subgrid cannot.
                // **The name takes a line and the rest share the one under it.**
                // Everything on one line shrank the name until it was clipped —
                // a flex item gives up its width before its container gives up
                // and wraps — and what a list of made things is read by is
                // exactly the name. So the press that opens it is the whole of
                // the first line, and what is *about* it stands under that.
                <div class={classes!("card", armed.then_some("armed"))} key={id}>
                    // What a list of things somebody built is *for* is getting
                    // back to one of them, so the name is the press. The swatch
                    // on it is what the eye looks for: it is the same colour and
                    // the same shape as the one on this surface's row of the
                    // control menu, which is where telling them apart matters.
                    <button
                        type="button"
                        class="btn fill"
                        data-test="surfaces-open"
                        title={self.l10n.text("surfaces-open-hint")}
                        onclick={link.callback(move |_: MouseEvent| Msg::ShowSurface(id))}
                    >
                        <Swatch color={self.surfaces.color_of(id)} />
                        <span class="fill">{self.surfaces.name_of(id, &self.l10n)}</span>
                    </button>

                    <div class="columns wrap">
                        <span class="form-hint fill">{count}</span>

                        // The colour, set where the surface is picked out of a
                        // run of them — which is where being able to tell one
                        // from the next is worth the most. Opened on the colour
                        // it already has, so the picker starts from what is on
                        // screen; clearing goes back to the one its identifier
                        // gives it rather than to no colour at all.
                        <ColorInput
                            value={self.surfaces.chosen_color(id)}
                            auto={self.surfaces.color_of(id)}
                            title={self.l10n.text("surface-color")}
                            onchange={link.callback(move |color| Msg::SetSurfaceColor(id, color))} />

                        <button
                            ref={armed.then(|| self.forget_anchor.clone()).unwrap_or_default()}
                            type="button"
                            class="btn btn-danger"
                            data-test="surfaces-forget"
                            title={self.l10n.text("surfaces-forget-hint")}
                            onclick={link.callback(move |_: MouseEvent| {
                                Msg::ArmForgetSurface(Some(id))
                            })}
                        >
                            <span class="icon trash" />
                        </button>
                    </div>
                </div>
            }
        });

        let confirm = self.forget.map(|id| {
            html! {
                <Confirm
                    prompt={self.l10n.text("surfaces-forget-prompt")}
                    cost={self.l10n.text("surfaces-forget-cascade")}
                    action={self.l10n.text("config-remove")}
                    anchor={self.forget_anchor.clone()}
                    onconfirm={link.callback(move |()| Msg::ForgetSurface(id))}
                    oncancel={link.callback(|()| Msg::ArmForgetSurface(None))}
                    test="surfaces-forget-confirm"
                />
            }
        });

        let list = if self.surfaces.ids().is_empty() {
            html! { <span class="form-hint">{self.l10n.text("surfaces-none")}</span> }
        } else {
            html! { <div class="rows form-wide">{for rows}</div> }
        };

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("surfaces-hint")}</span>

                {list}

                // **Not a `field`.** Every other row on a settings page is a
                // label and the control that answers it, which is what `field`
                // draws — and the label column is a fixed share, so in a side
                // dock it took most of the line and pushed the button off the
                // end. Making a surface answers no question: it is an act, like
                // the bin on each row above, and it stands under the list it adds
                // to rather than beside a name for itself.
                <div class="columns form-wide">
                    <button
                        type="button"
                        class="btn btn-primary"
                        data-test="surfaces-add"
                        onclick={link.callback(|_: MouseEvent| Msg::AddSurface)}
                    >
                        <span class="icon plus" />
                        <span>{self.l10n.text("surfaces-add-action")}</span>
                    </button>
                </div>

                {confirm}
            </div>
        }
    }

    fn layout_page(&self, ctx: &Context<Self>) -> Html {
        let themes = Theme::ALL
            .into_iter()
            .map(|theme| Choice::new(theme, self.l10n.text(theme.label())).key(theme.key()))
            .collect::<Vec<_>>();

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text("layout-hint")}</span>

                // Which desk this is read on, beside the arrangement rather
                // than on a page of its own: both are what the *workspace*
                // looks like, both are the session's, and neither is a
                // question about audio.
                {self.chooser("theme", "theme-hint",
                    themes,
                    ctx.props().theme.theme,
                    ctx.link().callback(Msg::SetTheme),
                    ctx.link().callback(|()| Msg::SetTheme(Theme::default())))}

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
            // Named by its own message key, which is what the row *is* — the
            // same naming `settings-tab-{name}` already uses, and the only thing
            // on a settings row that does not change with the language it is
            // read in. Prefixed, because a row and the one control in it are two
            // elements: several controls already carry their setting's name, and
            // a row answering to it as well is one selector matching both.
            <div class="form-field" data-test={format!("setting-{label}")} {title} {ondblclick}>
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
    fn reading(&self, label: &str, value: impl Into<AttrValue>) -> Html {
        let value = value.into();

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
    ///
    /// The label is a word on most of them, and two elements where a row has two
    /// things to say at once (see [`Self::named_host`]). Those are the two cells
    /// of the run's own grid rather than anything the row arranges, so nothing
    /// here says which of them it is drawing: a row is what it holds, and
    /// `.segmented-table` is what lines it up with the rows around it.
    fn choice(&self, label: impl Into<Html>, active: bool, on_pick: Callback<()>) -> Html {
        let label = label.into();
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

    /// A setting that is on or off, as the one button it is; see
    /// [`Switch`], which is the control and the reasoning it carries.
    ///
    /// A row's worth of it, so the page reads as a list of settings rather than
    /// a list of markup: the row is named for what being on *does*, and what the
    /// two states mean is in the hint the label already carries.
    fn switch(&self, test: &'static str, on: bool, onchange: Callback<bool>) -> Html {
        html! { <Switch {on} {onchange} test={test} /> }
    }

    /// A choice and the field belonging to it, on one row: Custom with the
    /// address typed into it, Fixed with the port.
    ///
    /// The field is part of the row rather than something that appears under it
    /// once the row is picked, because the field is what the choice *means*. A
    /// Custom that is chosen here and filled in somewhere else is one question
    /// asked in two places, and the row that is always there to be typed into
    /// is also the one that says what picking it would do.
    ///
    /// The press is on the label inside the row and not on the row itself, so
    /// that a pointer aimed at the field is not also pressing the choice around
    /// it. That is what makes this a `<div>` wearing the toggle with a button
    /// inside it rather than the single element [`Self::choice`] renders: a
    /// `<button>` may not hold an `<input>`, and a row pressable anywhere would
    /// take the caret away from whoever was typing in it.
    ///
    /// It still wears `.form-toggle`, because the column it stands in joins its
    /// rows into one run by that class; a row styled some other way would be a
    /// row that had left the run. Its two elements are the same two cells every
    /// other row has, so the field begins exactly where the addresses above it
    /// do and ends where the row does.
    /// A setting whose answers are a closed list: one row, one button showing
    /// the answer, and the rest in the menu behind it.
    ///
    /// **The same control the tap point is** ([`Select`], which
    /// [`TapSelect`] is also built on). It was a run of every answer, which is a
    /// column of buttons all but one of which are always wrong, standing
    /// permanently in a form whose other rows are one control each — and it grew
    /// the form to the width of the longest name whether or not anybody was
    /// choosing. The strip settled that argument for tap points; this is the
    /// same answer given to every other closed choice on these pages, so a
    /// setting does not look like a different kind of question depending on
    /// which page it is on.
    ///
    /// The message key names the row, heads the menu and is what a browser test
    /// presses it by, which is the arrangement every other row here already has.
    /// The answers of a setting whose names are *words*, resolved against the
    /// language the page is being read in.
    fn named<T, const N: usize>(
        &self,
        all: [T; N],
        key: impl Fn(T) -> &'static str,
    ) -> Vec<Choice<T>>
    where
        T: Copy,
    {
        all.into_iter()
            .map(|value| Choice::new(value, self.l10n.text(key(value))))
            .collect()
    }

    fn chooser<T>(
        &self,
        key: &'static str,
        hint: &'static str,
        options: Vec<Choice<T>>,
        current: T,
        on_change: Callback<T>,
        reset: Callback<()>,
    ) -> Html
    where
        T: Copy + PartialEq + 'static,
    {
        let control = html! {
            <Select<T>
                {current}
                {options}
                prompt={self.l10n.text(key)}
                help={self.l10n.text(hint)}
                test={key}
                onchange={on_change}
            />
        };

        self.setting(key, hint, control, Some(reset))
    }

    fn choice_field(
        &self,
        label: impl Into<Html>,
        active: bool,
        on_pick: Callback<()>,
        field: Html,
    ) -> Html {
        let label = label.into();
        let onclick = on_pick.reform(|_: MouseEvent| ());

        html! {
            <div class={classes!("form-toggle", active.then_some("active"))}>
                <button
                    type="button"
                    class="form-toggle-label"
                    aria-pressed={active.to_string()}
                    {onclick}
                >
                    {label}
                </button>
                {field}
            </div>
        }
    }

    /// One address choice as the two cells the run is read across: what it is
    /// called, and the address it stores.
    ///
    /// A name here is an interface's on most rows and livemix's own word for a
    /// choice on the two named ones, which is the same thing said at two levels
    /// of detail rather than two kinds of row.
    fn named_host(&self, name: &str, address: &str) -> Html {
        html! {
            <>
                <span>{name.to_owned()}</span>
                <span>{address.to_owned()}</span>
            </>
        }
    }

    /// What the wanted quantum would mean, said in the units the choice is
    /// actually made in.
    fn wanted_hint(&self, wanted: Option<u32>, rate: Option<u32>) -> AttrValue {
        let Some(wanted) = wanted else {
            return self.l10n.text("clock-auto-hint");
        };

        match latency_ms(wanted, rate) {
            Some(ms) => AttrValue::from(self.l10n.msg(
                "clock-wanted-hint",
                &args([("frames", wanted.to_string()), ("ms", ms)]),
            )),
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
        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(MeterConfig::KEY, payload, MeterConfig::SCOPE);

        false
    }

    /// Store how every analyzer is read. See [`Settings::store_meters`].
    fn store_analyzer(&mut self, ctx: &Context<Self>, next: AnalyzerConfig) -> bool {
        if next == ctx.props().analyzer {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(AnalyzerConfig::KEY, payload, AnalyzerConfig::SCOPE);

        false
    }

    /// Store which desk this browser reads. See [`Settings::store_meters`].
    fn store_theme(&mut self, ctx: &Context<Self>, next: ThemeConfig) -> bool {
        if next == ctx.props().theme {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(ThemeConfig::KEY, payload, ThemeConfig::SCOPE);

        false
    }

    /// Store how soloing listens. See [`Settings::store_meters`].
    fn store_solo(&mut self, ctx: &Context<Self>, next: SoloConfig) -> bool {
        if next == ctx.props().solo {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(SoloConfig::KEY, payload, SoloConfig::SCOPE);

        false
    }

    /// Change one part of the stored address, starting from livemix's own
    /// default where nothing is stored yet.
    ///
    /// Read out of the props rather than kept here, so that an address arriving
    /// from another browser is what the next edit is built on: the two halves
    /// are set by two controls, and a host edited against a stale port would put
    /// the port back.
    fn store_bind(&mut self, ctx: &Context<Self>, edit: impl FnOnce(&mut api::Bind)) {
        let mut bind = ctx
            .props()
            .server
            .bind
            .clone()
            .unwrap_or_else(api::Bind::local);

        edit(&mut bind);
        self.store_server(ctx, api::ServerConfig { bind: Some(bind) });
    }

    /// Store the tracks settings, built from what is in the props.
    ///
    /// Read out of the props rather than kept here, for the reason
    /// [`Settings::store_bind`] gives: the two things in this envelope are set
    /// by two controls, and one edited against a stale copy of the other would
    /// put that other back.
    fn store_tracks(&mut self, ctx: &Context<Self>, next: api::TracksConfig) {
        if next == ctx.props().tracks {
            return;
        }

        if let Some(payload) = next.encode() {
            self.global
                .set_config(api::TracksConfig::KEY, payload, api::TracksConfig::SCOPE);
        }
    }

    /// Store where livemix should listen. Storing is emphatically not applying:
    /// see [`Settings::server_page`].
    fn store_server(&mut self, ctx: &Context<Self>, next: api::ServerConfig) {
        if next == ctx.props().server {
            return;
        }

        let Some(payload) = next.encode() else {
            return;
        };

        self.global
            .set_config(api::ServerConfig::KEY, payload, api::ServerConfig::SCOPE);
    }

    /// Store what livemix wants of the clock. Storing is not applying: what
    /// reaches the graph is the force below, or enforcement.
    fn store_graph(&mut self, ctx: &Context<Self>, next: GraphConfig) -> bool {
        if next == ctx.props().graph {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(GraphConfig::KEY, payload, GraphConfig::SCOPE);

        false
    }
}

/// What the page is waiting for, once a restart has been asked for.
///
/// Two answers rather than a flag, because the page has two different things to
/// say: one of them is a link somebody may want to press early, and the other is
/// an explanation of why there is no link.
enum Restarting {
    /// livemix is expected back at this origin, and this page goes there as soon
    /// as it answers.
    Following(String),
    /// Where it comes back cannot be worked out from here, so nothing is
    /// watching for it.
    Lost,
}

/// What pressing Fixed starts from when no port has been chosen.
///
/// livemix's old default, which is as good a number as any and is the one an
/// older bookmark or a script written against it still holds.
const SUGGESTED_PORT: u16 = 8140;

/// Whether a host stands for "every interface" rather than for one of them.
///
/// Not somewhere a browser can be sent, which is the only reason the page has to
/// tell them apart.
fn is_wildcard(host: &str) -> bool {
    host == api::Bind::ANY || host == "::"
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
/// drawn at; see [`DIM_FLOOR_DB`].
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

/// The answers of a setting whose names are *values*: a number with a unit on
/// it, which is the same in every language livemix is read in — exactly as a
/// plugin parameter's reading is.
///
/// A free function rather than a method beside [`Settings::named`], because
/// there is no language to resolve these against and so nothing to ask of
/// `self`.
fn valued<T, const N: usize>(all: [T; N], label: impl Fn(T) -> &'static str) -> Vec<Choice<T>>
where
    T: Copy,
{
    all.into_iter()
        .map(|value| Choice::new(value, label(value)))
        .collect()
}

/// What a resolved mode is called, for saying which one `Auto` settled on.
fn routing_label(routing: SoloRouting) -> &'static str {
    match routing {
        SoloRouting::Cue => "solo-mode-cue",
        SoloRouting::InPlace => "solo-mode-in-place",
    }
}
