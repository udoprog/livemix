//! The plugin window: a host's signal-flow chain, and the controls of one slot.

use api::{
    ChainHost, Direction, Insertion, PluginId, PluginKind, PortId, SampleTarget, Sidechain, Style,
};
use dsp::{ParamDesc, Unit, eq, expander, generator};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, UnwrapThrowExt};
use web_sys::{Document, Element, HtmlInputElement};
use yew::prelude::*;

use crate::components::eq::{self as eq_ui, EqPlot, Move, NewBand, Resonate, Section};
use crate::components::{
    Channel, Choice, ControlAddress, PluginOutsWatch, PluginPicker, RangeStrip, SampleSource,
    Select, Switch, TapSelect, plugin_curve, plugin_icon, tap_glyph,
};
use crate::l10n::L10n;
use crate::param::{STEPS, format_value, from_slider, label_of, to_slider};
use crate::state::Plugin;
use crate::state::{Change, Listener};
use crate::ui::{Carry, ContextMenu, OpenWindows, Over, RoutingFilter, SizeWatch};
use crate::wheel::Notch;
use crate::{Global, GlobalSamples};

/// One notch of the wheel on a continuous parameter. The same notch a fader
/// takes over the same thousand steps, so the gesture goes the same distance
/// wherever on the surface it is made.
const NOTCH: Notch = Notch::new(5);

/// One notch on a count, which counts whole things and so steps by one of them.
const COUNT_NOTCH: Notch = Notch::new(1);

fn selected_band_for_delete(key: &str, section: Section) -> Option<usize> {
    (key == "Delete")
        .then_some(section)
        .and_then(|section| match section {
            Section::Band(index) => Some(index),
            Section::HighPass | Section::LowPass => None,
        })
}

/// Whether a key press was typed into something, in which case it is text
/// rather than a shortcut and nothing here may act on it.
use crate::ui::is_typing;

fn document() -> Option<Document> {
    web_sys::window()?.document()
}

/// The document-level listeners an editor keeps for as long as it is on screen.
struct Listeners {
    keydown: Closure<dyn FnMut(KeyboardEvent)>,
    pointerdown: Closure<dyn FnMut(PointerEvent)>,
}

/// How narrow the window has to get before the chain goes on top. What is left
/// of a squeezed settings column is not a slot you can work on, and the slot is
/// what the window is open for.
const NARROW_BELOW: f64 = 34.0 * 16.0;

pub(crate) enum Msg {
    Changed,
    SetL10n(L10n),
    SetNarrow(bool),
    SetSamples(GlobalSamples),
    Select(PluginId),
    ToggleAddMode,
    OpenAdd(Insertion, u32),
    CloseAdd,
    Add(PluginKind),
    Remove(PluginId),
    BeginDrag(PluginId),
    EndDrag,
    HoverDrop(Over),
    LeaveDrop(Insertion, u32),
    Drop(Over),
    SetCarry(Carry),
    SetEnabled(PluginId, bool),
    SetParam(PluginId, &'static ParamDesc, f32),
    SetSidechain(PluginId, Sidechain),
    SetSidechainTap(PluginId, Insertion),
    ToggleSidechain(bool),
    SetOutput(PluginId, u8),
    ToggleInChain(PluginId),
    ShowEffectRoutes(PluginId),
    SelectSection(Section),
    ToggleSection(PluginId, Section),
    MoveSection(PluginId, Move),
    ResonateSection(PluginId, Resonate),
    AddBand(PluginId, Option<NewBand>),
    RemoveBand(PluginId, usize),
    PressedAnywhere(Option<Element>),
    KeyAnywhere(KeyboardEvent),
    SetOpenWindows(OpenWindows),
}

/// Which half of a host's chain a window is showing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginsMode {
    #[default]
    Chain,
    Editor,
}

/// What a parameter's row carries beyond the parameter itself.
#[derive(Default)]
struct Extra {
    beside: Option<Html>,
    taken: Option<f32>,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) mode: PluginsMode,
    pub(crate) host: ChainHost,
    #[prop_or_default]
    pub(crate) focus: Option<PluginId>,
    #[prop_or_default]
    pub(crate) onselect: Callback<Option<PluginId>>,
    #[prop_or_default]
    pub(crate) section: Option<Section>,
    #[prop_or_default]
    pub(crate) onsection: Callback<Option<Section>>,
}

pub(crate) struct Plugins {
    global: Global,
    _global_handle: ContextHandle<Global>,
    _plugins: Listener<Change<ChainHost>>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    samples: GlobalSamples,
    _samples_handle: ContextHandle<GlobalSamples>,
    selected: Option<PluginId>,
    carry: Carry,
    _carry_handle: ContextHandle<Carry>,
    windows: OpenWindows,
    _windows_handle: ContextHandle<OpenWindows>,
    drop_target: Option<Over>,
    add_mode: bool,
    adding: Option<(Insertion, u32)>,
    add_anchor: NodeRef,
    section: Section,
    sidechain_open: bool,
    sidechain_anchor: NodeRef,
    root: NodeRef,
    width: SizeWatch,
    narrow: bool,
    active: bool,
    listeners: Option<Listeners>,
}

impl Component for Plugins {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _plugins = global.on_plugins(ctx.link().callback(|_| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (samples, _samples_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetSamples))
            .expect_throw("missing global samples");

        let (carry, _carry_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetCarry))
            .expect_throw("missing carry");

        let (windows, _windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

        Self {
            global,
            _global_handle,
            _plugins,
            l10n,
            _l10n_handle,
            samples,
            _samples_handle,
            selected: ctx.props().focus,
            carry,
            _carry_handle,
            windows,
            _windows_handle,
            drop_target: None,
            add_mode: false,
            adding: None,
            add_anchor: NodeRef::default(),
            section: ctx.props().section.unwrap_or(Section::HighPass),
            sidechain_open: false,
            sidechain_anchor: NodeRef::default(),
            root: NodeRef::default(),
            width: SizeWatch::new(),
            narrow: false,
            active: false,
            listeners: None,
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // Double-clicking an effect on a strip whose window is already up
        // brings that effect's controls forward, which is the only thing the
        // gesture can mean once there is nothing left to open.
        if ctx.props().focus != old.focus
            && let Some(plugin_id) = ctx.props().focus
        {
            if self.selected != Some(plugin_id) {
                // A different effect, so the section on show is the last one's.
                // Back to the top, unless the arrangement arriving alongside
                // says which one this effect was left on.
                self.set_section(ctx, ctx.props().section.unwrap_or(Section::HighPass));
            }

            self.selected = Some(plugin_id);
        }

        // The layout is the session's, so this moves when another screen looking
        // through the same session turns to a different section, and when this
        // window is rebuilt from a stored arrangement. Adopted rather than
        // reported back: it is already what is recorded.
        if ctx.props().section != old.section
            && let Some(section) = ctx.props().section
        {
            self.section = section;
        }

        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, first_render: bool) {
        // Every render: the root only exists once there is something to
        // measure, and observing the same element again is idempotent.
        self.width.observe(
            &self.root,
            NARROW_BELOW,
            ctx.link().callback(Msg::SetNarrow),
        );

        if !first_render {
            return;
        }

        let Some(document) = document() else {
            return;
        };

        // Removing a band is a key press with nothing to type it into, so it is
        // caught on the document rather than on whatever holds focus. Focus is
        // no basis for it: a handle sits in an overlay that is rebuilt every
        // time the response behind it is redrawn, and what had focus goes with
        // it.
        let link = ctx.link().clone();
        let keydown = Closure::<dyn FnMut(KeyboardEvent)>::new(move |event: KeyboardEvent| {
            link.send_message(Msg::KeyAnywhere(event));
        });

        let link = ctx.link().clone();
        let pointerdown = Closure::<dyn FnMut(PointerEvent)>::new(move |event: PointerEvent| {
            let target = event.target().and_then(|t| t.dyn_into::<Element>().ok());
            link.send_message(Msg::PressedAnywhere(target));
        });

        _ = document.add_event_listener_with_callback("keydown", keydown.as_ref().unchecked_ref());

        // Captured, so a press still says which editor is being worked on even
        // where something on the way down keeps it to itself.
        _ = document.add_event_listener_with_callback_and_bool(
            "pointerdown",
            pointerdown.as_ref().unchecked_ref(),
            true,
        );

        self.listeners = Some(Listeners {
            keydown,
            pointerdown,
        });
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.width.disconnect();

        let (Some(listeners), Some(document)) = (self.listeners.take(), document()) else {
            return;
        };

        _ = document.remove_event_listener_with_callback(
            "keydown",
            listeners.keydown.as_ref().unchecked_ref(),
        );
        _ = document.remove_event_listener_with_callback_and_bool(
            "pointerdown",
            listeners.pointerdown.as_ref().unchecked_ref(),
            true,
        );
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let host = ctx.props().host;

        match msg {
            Msg::Changed => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetNarrow(narrow) => {
                if self.narrow == narrow {
                    return false;
                }

                self.narrow = narrow;
                true
            }
            Msg::SetSamples(samples) => {
                self.samples = samples;
                true
            }
            Msg::Select(plugin_id) => {
                // A section is a position inside one plugin; carrying it over
                // to another would start its panel on a band it may not have.
                if self.selected != Some(plugin_id) {
                    self.set_section(ctx, Section::HighPass);
                }

                self.selected = Some(plugin_id);
                self.active = true;
                // Announced so the layout holds it: reopening this rail on
                // whatever happened to be first is losing the choice the press
                // that got here just made.
                ctx.props().onselect.emit(self.selected);

                // And the press is answered by the effect's own window, which
                // is what a press on a slot is *for*. It opens rather than
                // toggles, like every press that names something to look at:
                // pressing a second slot is asking to work on that one, not
                // asking for a window to go away.
                self.windows.open_at(host, plugin_id);
                true
            }
            Msg::SetOpenWindows(windows) => {
                self.windows = windows;
                false
            }
            Msg::ToggleAddMode => {
                self.add_mode = !self.add_mode;
                self.adding = None;
                true
            }
            Msg::OpenAdd(insertion, position) => {
                // Normalized to one of the two chains, so the gap this is
                // compared against while drawing is named the way it names
                // itself.
                self.adding = Some((insertion.to_chain(), position));
                true
            }
            Msg::CloseAdd => self.adding.take().is_some(),
            Msg::Add(kind) => {
                let Some((insertion, position)) = self.adding.take() else {
                    return false;
                };

                // Done asking: the gaps come down with the answer, so an add is
                // one pass through the mode rather than a state to get out of.
                self.add_mode = false;
                self.global.add_plugin(host, kind, insertion, position);
                true
            }
            Msg::Remove(plugin_id) => {
                if self.selected == Some(plugin_id) {
                    self.selected = None;
                    ctx.props().onselect.emit(None);
                }

                self.global.remove_plugin(host, plugin_id);
                true
            }
            Msg::SetCarry(carry) => {
                // A carry that has ended takes this chain's hover with it: the
                // gap was only ever marked because something was over it, and
                // `dragleave` does not fire on the chain a drop landed in.
                if !carry.is_carrying() {
                    self.drop_target = None;
                }

                self.carry = carry;
                true
            }
            Msg::BeginDrag(plugin_id) => {
                self.drop_target = None;
                self.carry.take_up(host, plugin_id);
                // The carry comes back as a context update, which is what
                // redraws this chain and every other.
                false
            }
            Msg::EndDrag => {
                // Fires whether the drag was dropped or abandoned, so it is what
                // puts the carry down in either case.
                self.drop_target = None;
                self.carry.put_down();
                false
            }
            Msg::HoverDrop(over) => {
                if !self.carry.is_carrying() {
                    return false;
                }

                if self.drop_target == Some(over) {
                    return false;
                }

                self.drop_target = Some(over);
                true
            }
            Msg::LeaveDrop(insertion, position) => {
                let left = self
                    .drop_target
                    .is_some_and(|over| over.is_at(insertion, position));

                if !left {
                    return false;
                }

                self.drop_target = None;
                true
            }
            Msg::Drop(over) => {
                let Some(carried) = self.carry.get() else {
                    return false;
                };

                self.drop_target = None;
                self.carry.put_down();

                self.global.place_plugin(
                    carried.from,
                    carried.plugin_id,
                    host,
                    over.insertion,
                    over.position,
                    over.transfer,
                );
                true
            }
            Msg::SetEnabled(plugin_id, enabled) => {
                self.global.set_plugin_enabled(host, plugin_id, enabled);
                true
            }
            Msg::SetParam(plugin_id, param, value) => {
                self.set_param(ctx, plugin_id, param, value);
                true
            }
            Msg::SetSidechain(plugin_id, sidechain) => {
                // Picking a source answers the question the menu was opened to
                // ask, so it closes with the press.
                self.sidechain_open = false;
                self.global.set_plugin_sidechain(host, plugin_id, sidechain);
                true
            }
            Msg::SetSidechainTap(plugin_id, insertion) => {
                // Moving the tap is a second decision about the link that was
                // just made, and is read against the source it was made for, so
                // the menu stays up.
                let Some(plugin) = self.plugin(host, plugin_id) else {
                    return false;
                };

                let sidechain =
                    Sidechain::new(plugin.sidechain.port, insertion, plugin.sidechain.channels);

                self.global.set_plugin_sidechain(host, plugin_id, sidechain);
                true
            }
            Msg::ToggleSidechain(open) => {
                self.sidechain_open = open;
                true
            }
            Msg::SetOutput(plugin_id, output) => {
                self.global.set_plugin_output(host, plugin_id, output);
                true
            }
            Msg::ToggleInChain(plugin_id) => {
                let Some(plugin) = self.plugin(host, plugin_id) else {
                    return false;
                };

                self.global
                    .set_plugin_in_chain(host, plugin_id, !plugin.in_chain);
                true
            }
            Msg::ShowEffectRoutes(plugin_id) => {
                self.windows
                    .show_routing(RoutingFilter::effect(host, plugin_id));
                false
            }
            Msg::SelectSection(section) => {
                // Choosing a section is working on this editor, which is also
                // how it becomes the one a key press is meant for without a
                // pointer being involved, tabbing onto a handle selects it.
                self.set_section(ctx, section);
                self.active = true;
                true
            }
            Msg::ToggleSection(plugin_id, section) => {
                let Some(plugin) = self.plugin(host, plugin_id) else {
                    return false;
                };

                let param = eq_ui::param(section.enabled());
                let engaged = if plugin.flag(section.enabled()) {
                    0.0
                } else {
                    1.0
                };
                self.set_param(ctx, plugin_id, param, engaged);
                true
            }
            Msg::MoveSection(plugin_id, moved) => {
                let freq = eq_ui::param(moved.section.freq());
                self.set_param(ctx, plugin_id, freq, moved.freq);

                if let (Some(index), Some(gain)) = (moved.section.gain(), moved.gain) {
                    let param = eq_ui::param(index);
                    self.set_param(ctx, plugin_id, param, gain);
                }

                true
            }
            Msg::ResonateSection(plugin_id, resonated) => {
                let q = eq_ui::param(resonated.section.q());
                self.set_param(ctx, plugin_id, q, resonated.q);
                true
            }
            Msg::AddBand(plugin_id, position) => {
                let Some(plugin) = self.plugin(host, plugin_id) else {
                    return false;
                };

                let count = eq_ui::bands(&plugin);

                if count >= eq::MAX_BANDS {
                    return false;
                }

                // A button-added band uses its slot's default gap in the
                // spectrum. A backdrop-added one replaces only frequency and
                // gain, retaining the same bell shape and default Q.
                for field in [eq::BAND_TYPE, eq::BAND_FREQ, eq::BAND_GAIN, eq::BAND_Q] {
                    let param = eq_ui::param(eq::band(count, field));
                    let value = match (field, position) {
                        (eq::BAND_FREQ, Some(position)) => position.freq,
                        (eq::BAND_GAIN, Some(position)) => position.gain,
                        _ => param.default,
                    };
                    self.set_param(ctx, plugin_id, param, value);
                }

                // Engaged, because a flat bell does nothing to the signal until
                // it is dragged, and a handle that has to be switched on before
                // it responds looks like one that is broken.
                let enabled = eq_ui::param(eq::band(count, eq::BAND_ENABLED));
                self.set_param(ctx, plugin_id, enabled, 1.0);

                let bands = eq_ui::param(eq::BAND_COUNT);
                self.set_param(ctx, plugin_id, bands, (count + 1) as f32);

                self.set_section(ctx, Section::Band(count));
                true
            }
            Msg::RemoveBand(plugin_id, index) => self.remove_band(ctx, plugin_id, index),
            Msg::PressedAnywhere(target) => {
                self.active = match (target, self.root.cast::<Element>()) {
                    (Some(target), Some(root)) => root.contains(Some(&target)),
                    _ => false,
                };

                false
            }
            Msg::KeyAnywhere(event) => {
                if !self.active || is_typing(event.target()) {
                    return false;
                }

                // Add mode is a mode, so it needs the way out every mode has.
                // Before the editor's own keys, since it is the thing most
                // recently asked for and so the thing an escape is aimed at.
                if event.key() == "Escape" && self.add_mode {
                    event.prevent_default();
                    self.add_mode = false;
                    self.adding = None;
                    return true;
                }

                let Some(plugin) = self.editing(ctx, host) else {
                    return false;
                };

                if plugin.kind != PluginKind::Eq {
                    return false;
                }

                let Some(index) = selected_band_for_delete(&event.key(), self.section_of(&plugin))
                else {
                    return false;
                };

                event.prevent_default();
                self.remove_band(ctx, plugin.id, index)
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let host = ctx.props().host;
        let plugins = self.global.plugins().borrow();
        let selected = self.editing(ctx, host);

        // An effect's own window draws the controls and nothing else. The rail
        // is a separate window (`WindowKind::Plugins`), which is the whole point
        // of there being two: a chain is read to find out where something sits
        // and is then in the way, and it was taking a column of every window
        // that held an effect.
        if let PluginsMode::Editor = ctx.props().mode {
            return html! {
                <div
                    class={classes!("plugin-window", "plugin-editor-only",
                        self.narrow.then_some("plugin-narrow"))}
                    ref={self.root.clone()}
                >
                    { match selected.as_ref() {
                        Some(plugin) => self.editor(ctx, plugin),
                        // The window is named after an effect, so this is an
                        // effect that has just been removed and a close on its
                        // way; see `App::close_plugin`.
                        None => html! {
                            <div class="plugin-empty">{self.l10n.text("fx-gone")}</div>
                        },
                    } }
                </div>
            };
        }

        let side = |insertion: Insertion| {
            let mut nodes = vec![self.drop_zone(ctx, insertion, 0)];

            for (index, plugin) in plugins.at(host, insertion).enumerate() {
                nodes.push(self.slot(ctx, plugin, selected.as_ref()));
                nodes.push(self.drop_zone(ctx, insertion, (index + 1) as u32));
            }

            nodes
        };

        // The Add button asks nothing: it turns the chain into a picture of where an
        // effect could go and waits. Where first, that being the question with an
        // answer on screen, rather than a permanent row of every kind there is
        // printed beside the list of what is actually on the channel.
        let add = html! {
            <button
                class={classes!("btn", "plugin-add", self.add_mode.then_some("active"))}
                data-test="plugin-add"
                aria-pressed={self.add_mode.to_string()}
                onclick={ctx.link().callback(|_: MouseEvent| Msg::ToggleAddMode)}
                title={self.l10n.text(if self.add_mode {
                    "fx-add-cancel-hint"
                } else {
                    "fx-add-hint"
                })}
            >
                <span class={classes!("icon", if self.add_mode { "x-mark" } else { "plus" })}
                    aria-hidden="true" />
                <span>{self.l10n.text(if self.add_mode { "cancel" } else { "fx-add" })}</span>
            </button>
        };

        // Anchored to the gap that was pressed. One menu, because one gap is
        // being asked about.
        let picker = self.adding.map(|(insertion, _)| {
            html! {
                <PluginPicker
                    anchor={self.add_anchor.clone()}
                    l10n={self.l10n.clone()}
                    {insertion}
                    on_close={ctx.link().callback(|()| Msg::CloseAdd)}
                    on_pick={ctx.link().callback(Msg::Add)}
                />
            }
        });

        html! {
            <div
                class={classes!("plugin-window", "plugin-chain-only",
                    self.narrow.then_some("plugin-narrow"))}
                ref={self.root.clone()}
            >
                <div class={classes!(
                    "plugin-chains",
                    self.carry.is_carrying().then_some("dragging"),
                    self.add_mode.then_some("adding"),
                )}>
                    <ol class="plugin-slots">
                        { for side(Insertion::PreFader) }
                        <li class="plugin-fader" aria-label="Fader">
                            <span class="plugin-fader-line" />
                            <span class="plugin-fader-label">
                                <span class="icon adjustments-vertical" aria-hidden="true" />
                                {self.l10n.text("fx-fader")}
                            </span>
                            <span class="plugin-fader-line" />
                        </li>
                        { for side(Insertion::PostFader) }
                    </ol>
                    <div class="plugin-adds">{add}</div>
                    {picker}
                </div>
            </div>
        }
    }
}

impl Plugins {
    /// One plugin of a host's chain, as the server last described it.
    fn plugin(&self, host: ChainHost, plugin_id: PluginId) -> Option<Plugin> {
        self.global
            .plugins()
            .borrow()
            .chain(host)
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
    }

    /// The plugin whose controls are on screen.
    fn editing(&self, ctx: &Context<Self>, host: ChainHost) -> Option<Plugin> {
        let plugins = self.global.plugins().borrow();

        if let PluginsMode::Editor = ctx.props().mode {
            return plugins
                .chain(host)
                .iter()
                .find(|p| Some(p.id) == ctx.props().focus)
                .cloned();
        }

        plugins
            .chain(host)
            .iter()
            .find(|p| Some(p.id) == self.selected)
            .or_else(|| plugins.at(host, Insertion::PreFader).next())
            .or_else(|| plugins.at(host, Insertion::PostFader).next())
            .cloned()
    }

    /// Take one band out of an equalizer.
    fn remove_band(&mut self, ctx: &Context<Self>, plugin_id: PluginId, index: usize) -> bool {
        let host = ctx.props().host;

        let Some(plugin) = self.plugin(host, plugin_id) else {
            return false;
        };

        let count = eq_ui::bands(&plugin);

        if index >= count {
            return false;
        }

        // The bands are summed rather than run in order, so which slot holds
        // which band means nothing to the sound. The last one therefore moves
        // into the gap, instead of every band after this one shifting down,
        // which would be a write per parameter of each of them for a result
        // that sounds the same.
        let last = count - 1;

        if index != last {
            for field in 0..eq::BAND_STRIDE {
                let from = eq_ui::param(eq::band(last, field));
                let into = eq_ui::param(eq::band(index, field));
                self.set_param(ctx, plugin_id, into, plugin.value(from));
            }
        }

        let bands = eq_ui::param(eq::BAND_COUNT);
        self.set_param(ctx, plugin_id, bands, last as f32);
        true
    }

    /// Send one parameter edit.
    fn set_param(
        &mut self,
        ctx: &Context<Self>,
        plugin_id: PluginId,
        param: &'static ParamDesc,
        value: f32,
    ) {
        let host = ctx.props().host;

        self.global
            .set_plugin_setting(host, plugin_id, param.key, param.encode(value));
    }
}

impl Plugins {
    /// One addressable gap in a side of the signal-flow chain.
    fn drop_zone(&self, ctx: &Context<Self>, insertion: Insertion, position: u32) -> Html {
        let target = (insertion.to_chain(), position);
        let ondragover = ctx.link().callback(move |event: DragEvent| {
            event.prevent_default();

            let over = Over::of(&event, insertion, position);

            if let Some(data) = event.data_transfer() {
                data.set_drop_effect(over.drop_effect());
            }

            Msg::HoverDrop(over)
        });
        let ondragleave = ctx
            .link()
            .callback(move |_: DragEvent| Msg::LeaveDrop(insertion, position));
        let ondrop = ctx.link().callback(move |event: DragEvent| {
            event.prevent_default();
            event.stop_propagation();
            Msg::Drop(Over::of(&event, insertion, position))
        });

        // A gap is where an effect is dropped and where one is added, so it is one
        // element at one size either way. Revealed by a mode and never by a hover:
        // a rail that changes shape under the pointer moves the slots being aimed
        // at. It says which side of the fader it is in the colours the slots carry.
        let picking = self.adding == Some(target);
        let aimed = self
            .drop_target
            .filter(|over| over.is_at(insertion, position));
        let onclick = ctx
            .link()
            .callback(move |_: MouseEvent| Msg::OpenAdd(insertion, position));

        html! {
            <li
                class={classes!(
                    "plugin-drop-zone",
                    insertion.is_post_fader().then_some("post-fader"),
                    (!insertion.is_post_fader()).then_some("pre-fader"),
                    aimed.map(|_| "target"),
                    aimed
                        .filter(|over| over.transfer == api::Transfer::Copy)
                        .map(|_| "copying"),
                    picking.then_some("picking"),
                )}
                ref={if picking { self.add_anchor.clone() } else { Default::default() }}
                {ondragover}
                {ondragleave}
                {ondrop}
                {onclick}
                data-test="plugin-drop-zone"
                title={self.l10n.text("fx-add-here")}
            >
                <span class="icon plus plugin-drop-add" aria-hidden="true" />
            </li>
        }
    }

    /// One row in a chain: its name, whether it is engaged, and how to move it.
    fn slot(&self, ctx: &Context<Self>, plugin: &Plugin, selected: Option<&Plugin>) -> Html {
        let id = plugin.id;
        let link = ctx.link();

        let is_selected = selected.is_some_and(|s| s.id == id);
        let enabled = plugin.enabled;

        // The one being carried, if it came out of *this* chain. A copy is not
        // taken out of anything, so nothing is dimmed for one.
        let lifted = self
            .carry
            .get()
            .filter(|c| c.from == ctx.props().host)
            .map(|c| c.plugin_id);

        let post_fader = plugin.insertion.is_post_fader();
        let class = classes!(
            "plugin-slot",
            post_fader.then_some("post-fader"),
            (!post_fader).then_some("pre-fader"),
            is_selected.then_some("selected"),
            (!enabled).then_some("bypassed"),
            (lifted == Some(id)).then_some("dragging"),
        );

        let onselect = link.callback(move |_: MouseEvent| Msg::Select(id));
        let ondragstart = link.callback(move |event: DragEvent| {
            if let Some(transfer) = event.data_transfer() {
                transfer.set_effect_allowed("copyMove");
                let _ = transfer.set_data("text/plain", "effect");
            }

            Msg::BeginDrag(id)
        });
        let ondragend = link.callback(|_: DragEvent| Msg::EndDrag);
        let ontoggle = link.callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::SetEnabled(id, !enabled)
        });
        let onremove = link.callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::Remove(id)
        });

        // The same address the strip's own chain slot carries, so the switch is
        // one control wherever it is drawn.
        let power = ControlAddress::Plugin {
            host: ctx.props().host,
            plugin: id,
            control: api::PluginControl::Enabled,
        };

        html! {
            <li
                {class}
                onclick={onselect}
                draggable="true"
                {ondragstart}
                {ondragend}
                data-test="plugin-slot"
                data-kind={plugin.kind.short()}
                title={self.l10n.text("fx-slot-hint")}
            >
                <span class="plugin-grip" aria-hidden="true">
                    <span class="icon bars-3" />
                </span>
                <button
                    class="plugin-power"
                    onclick={ontoggle}
                    data-control={power.to_string()}
                    title={self.l10n.text(if enabled { "fx-bypass" } else { "fx-engage" })}
                >
                    <span class="icon power" />
                </button>
                <span class="plugin-name">
                    <span
                        class={classes!("icon", "plugin-kind-icon", plugin_icon(plugin.kind))}
                        aria-hidden="true"
                    />
                    <span class="plugin-name-text">{plugin.kind.label()}</span>
                </span>
                <button class="plugin-remove" onclick={onremove} title={self.l10n.text("config-remove")}>
                    <span class="icon trash" />
                </button>
            </li>
        }
    }

    /// The controls for one plugin, plus whatever it has to show for itself.
    fn editor(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        let id = plugin.id;

        let (levels, rate) = {
            let borrow = self.samples.samples().borrow();
            (borrow.plugin(id), borrow.sample_rate())
        };

        // Until the graph has told us its rate, a coefficient cannot be
        // designed; the common default keeps the curve drawable and honest to
        // within the small shift a different rate would cause.
        let rate = if rate > 0 { rate as f32 } else { 48_000.0 };

        // An equalizer has more parameters than a panel holds, nearly all of
        // them belonging to one band or another, so it edits a section at a
        // time. Everything else is small enough to put every control on screen
        // at once.
        let body = match plugin.kind {
            PluginKind::Eq => self.equalizer(ctx, plugin, rate),
            PluginKind::Compressor | PluginKind::Expander => {
                // The gate is the ratio's other half rather than a row: whether there
                // is a slope at all belongs beside the control that sets one. `None`
                // for a compressor, which has neither.
                let gated = matches!(plugin.kind, PluginKind::Expander)
                    .then(|| plugin.at(expander::GATE) >= 0.5);

                let controls = plugin
                    .params()
                    .iter()
                    .enumerate()
                    .filter(move |(index, _)| gated.is_none() || *index != expander::GATE)
                    .map(|(index, param)| {
                        let extra = match gated {
                            Some(on) if index == expander::RATIO => Extra {
                                beside: Some(self.gate(ctx, plugin, on)),
                                taken: on.then_some(dsp::INFINITE_RATIO),
                            },
                            _ => Extra::default(),
                        };

                        self.control_with(ctx, plugin, param, label_of(param.key), extra)
                    });

                html! {
                    <>
                        { plugin_curve::transfer(plugin, levels) }
                        { self.sidechain(ctx, plugin) }
                        <div class="plugin-params">{ for controls }</div>
                    </>
                }
            }
            // A reverb has no curve to draw: what it does is a tail, and a
            // picture of one says less than the eight controls that shape it.
            // The delays and the limiter are the same case (a repeat, an
            // offset and a ceiling are all things a control already states
            // plainly), so they share the plain grid of controls.
            PluginKind::Reverb | PluginKind::Limiter | PluginKind::Align | PluginKind::Delay => {
                let controls = plugin
                    .params()
                    .iter()
                    .map(|param| self.control(ctx, plugin, param, label_of(param.key)));

                html! {
                    <div class="plugin-params">{ for controls }</div>
                }
            }
            // Which of the generator's controls mean anything depends on what
            // it has been asked to produce: noise has no frequency to set, and
            // a tone has no second stream to decorrelate. Drawing them anyway
            // would leave a control that does nothing, which is a question to
            // the reader rather than an answer.
            PluginKind::Generator => {
                let waveform = plugin.at(generator::WAVEFORM).round().max(0.0) as usize;
                let tonal = generator::is_tonal(waveform);

                let controls = plugin
                    .params()
                    .iter()
                    .enumerate()
                    .filter(move |(index, _)| match *index {
                        generator::FREQ => tonal,
                        generator::STEREO_MODE => !tonal,
                        _ => true,
                    })
                    .map(|(_, param)| self.control(ctx, plugin, param, label_of(param.key)));

                html! {
                    <div class="plugin-params">{ for controls }</div>
                }
            }
        };

        // **Only where it says something the titlebar does not.** In a chain
        // window the editor is one panel beside a rail of slots, so this is what
        // says which of them is open. In an effect window the effect *is* the
        // window, and the titlebar is already named after it — a heading there
        // is the name printed twice, a line apart.
        let head = matches!(ctx.props().mode, PluginsMode::Chain).then(|| {
            html! {
                <header class="plugin-editor-head">
                    <h5>{plugin.kind.label()}</h5>
                </header>
            }
        });

        html! {
            <div class="plugin-editor" data-test="plugin-editor">
                {head}
                {self.chain_output(ctx, plugin)}
                {body}
                {self.outs_panel(ctx, plugin)}
            </div>
        }
    }

    /// What each of this plugin's outputs is producing, and where it goes: the
    /// links standing on each, read from where the effect is worked.
    fn outs_panel(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        let host = ctx.props().host;
        let id = plugin.id;

        // The host strip's colours, which are the effect's own everywhere it is
        // drawn: a plugin processes whatever the strip hands it and has no
        // layout or colours of itself.
        let style = match host {
            ChainHost::Port { id } => self.global.ports().borrow().get(&id).map(|p| p.style),
            ChainHost::Bus { id } => self.global.buses().borrow().get(&id).map(|b| b.style),
        }
        .unwrap_or_default();

        let ports = self.global.ports().borrow();
        let link = ctx.link();
        let open = link.callback(move |()| Msg::ShowEffectRoutes(id));

        let rows = plugin
            .outputs()
            .iter()
            .enumerate()
            .map(|(index, out)| {
                let output = index as u8;

                // The chain, where this is the output it carries on with — a
                // link like the taps beside it, except that it is set in the
                // row above rather than in the routing window.
                let chain = (plugin.in_chain && plugin.output == output).then(|| {
                    html! {
                        <span
                            class="plugin-out-chain"
                            data-test="plugin-out-chain"
                            title={self.l10n.text("fx-out-chain-hint")}
                        >
                            <span class="icon link" aria-hidden="true" />
                            <span>{self.l10n.text("fx-out-chain")}</span>
                        </span>
                    }
                });

                let taps = plugin
                    .taps
                    .iter()
                    .filter(|tap| tap.output == output)
                    .map(|tap| {
                        // A destination that has gone away is still what the
                        // tap names, so it says so rather than disappearing.
                        let (name, style) = match ports.get(&tap.port) {
                            Some(port) => (AttrValue::from(port.name.clone()), port.style),
                            None => (self.l10n.text("fx-out-tap-missing"), Style::default()),
                        };

                        html! {
                            <button
                                type="button"
                                class="chip plugin-out-tap"
                                style={style.port_style()}
                                title={self.l10n.text("window-routing-open")}
                                data-test="plugin-out-tap"
                                onclick={link.callback(move |_: MouseEvent| {
                                    Msg::ShowEffectRoutes(id)
                                })}
                            >
                                <span class="icon arrow-turn-down-right" aria-hidden="true" />
                                <span>{name}</span>
                            </button>
                        }
                    })
                    .collect::<Vec<_>>();

                html! {
                    <div class="plugin-out-row" data-test="plugin-out-row">
                        <Channel
                            {style}
                            source={SampleSource::PluginOut(host, id, output)}
                            onclick={Some(open.clone())}
                            title={self.l10n.text("window-routing-open")}
                        >{out.name}</Channel>
                        <div class="chips">
                            {chain}
                            {for taps}
                        </div>
                    </div>
                }
            })
            .collect::<Vec<_>>();

        html! {
            <div class="plugin-outs" data-test="plugin-outs">
                <span class="plugin-outs-name" title={self.l10n.text("fx-outs-hint")}>
                    {self.l10n.text("fx-outs")}
                </span>
                {for rows}
                // The ask behind the meters above: the outputs are rendered
                // while this panel is on screen, so each bar reads what its
                // output is producing whether or not anything is wired to it
                // yet.
                <PluginOutsWatch {host} plugin={id} />
            </div>
        }
    }

    /// The plugin's place in the run it is standing in: whether the chain
    /// carries on with what it produced at all, and — where it makes more than
    /// one thing — which of its outputs.
    fn chain_output(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        let outputs = plugin.outputs();

        let id = plugin.id;
        let link = ctx.link();
        let current = plugin.output;

        let choice = (outputs.len() >= 2).then(|| {
            let buttons = outputs.iter().enumerate().map(|(index, out)| {
                let output = index as u8;
                let active = output == current;
                let onclick = link.callback(move |_: MouseEvent| Msg::SetOutput(id, output));

                html! {
                    <button
                        type="button"
                        class={classes!("form-toggle", active.then_some("active"))}
                        aria-pressed={active.to_string()}
                        data-test="plugin-output"
                        data-output={output.to_string()}
                        {onclick}
                    >
                        {out.name}
                    </button>
                }
            });

            html! {
                <>
                    <span
                        class="plugin-output-name"
                        title={self.l10n.text("fx-output-hint")}
                    >{self.l10n.text("fx-output")}</span>
                    <div class="segmented" title={self.l10n.text("fx-output-hint")}>
                        { for buttons }
                    </div>
                </>
            }
        });

        let in_chain = plugin.in_chain;

        html! {
            <div class="plugin-output">
                {choice}
                <button
                    type="button"
                    class={classes!("form-toggle", in_chain.then_some("active"))}
                    data-test="plugin-in-chain"
                    aria-pressed={in_chain.to_string()}
                    title={self.l10n.text("routing-in-chain-hint")}
                    onclick={link.callback(move |_: MouseEvent| Msg::ToggleInChain(id))}
                >
                    <span class={classes!("icon", if in_chain {
                        "link"
                    } else {
                        "arrow-turn-down-right"
                    })} />
                    <span>{self.l10n.text("routing-in-chain")}</span>
                </button>
            </div>
        }
    }

    /// Which section of an equalizer is being worked on.
    fn section_of(&self, plugin: &Plugin) -> Section {
        match self.section {
            Section::Band(index) if index >= eq_ui::bands(plugin) => Section::HighPass,
            section => section,
        }
    }

    /// Work on a section, and say so.
    fn set_section(&mut self, ctx: &Context<Self>, section: Section) {
        self.section = section;
        ctx.props().onsection.emit(Some(section));
    }

    /// The equalizer's editor: its response with a handle per section, the
    /// sections themselves, and the controls of whichever one is selected.
    fn equalizer(&self, ctx: &Context<Self>, plugin: &Plugin, rate: f32) -> Html {
        // This equalizer's own output, not the strip hosting it. A response
        // curve laid over the signal *arriving* at the chain is a curve drawn
        // over something it has not been applied to, which is what the strip's
        // four tap points could only ever offer: they sit around the whole
        // chain, so the nearest of them is ahead of every plugin in it.
        let target = SampleTarget::Plugin {
            host: ctx.props().host,
            id: plugin.id,
        };

        let id = plugin.id;
        let link = ctx.link();
        let selected = self.section_of(plugin);
        let bands = eq_ui::bands(plugin);
        let enabled = plugin.flag(selected.enabled());

        // Every section says what it is and where it sits, so choosing one to
        // work on does not mean remembering which band was which.
        let sections = Section::all(plugin).map(|section| {
            let onclick = link.callback(move |_: MouseEvent| Msg::SelectSection(section));

            html! {
                <button
                    type="button"
                    class={classes!(
                        "chip",
                        (section == selected).then_some("selected"),
                        (!plugin.flag(section.enabled())).then_some("bypassed"),
                    )}
                    {onclick}
                >
                    {section.title(plugin, &self.l10n)}
                </button>
            }
        });

        let add = (bands < eq::MAX_BANDS).then(|| {
            let onclick = link.callback(move |_: MouseEvent| Msg::AddBand(id, None));

            html! {
                <button type="button" class="chip chip-dashed" {onclick} title={self.l10n.text("eq-add-band")}>
                    {"+ Band"}
                </button>
            }
        });

        let remove = match selected {
            Section::Band(index) => {
                let onclick = link.callback(move |_: MouseEvent| Msg::RemoveBand(id, index));

                Some(html! {
                    <button class="plugin-remove" {onclick} title={self.l10n.text("eq-remove-band")}>
                        <span class="icon trash" />
                    </button>
                })
            }
            // A pass filter is part of what an equalizer is rather than
            // something it was given, so it is bypassed rather than removed.
            Section::HighPass | Section::LowPass => None,
        };

        let ontoggle = link.callback(move |_: MouseEvent| Msg::ToggleSection(id, selected));

        // Inside a section's own panel the leading part of a key only repeats
        // what the panel is titled, so `band[2].freq` reads as `Freq`.
        let controls = selected.params().into_iter().map(|index| {
            let param = eq_ui::param(index);
            let name = param.key.rsplit('.').next().unwrap_or(param.key);
            self.control(ctx, plugin, param, label_of(name))
        });

        let output = eq_ui::param(eq::OUTPUT_GAIN);

        // Delete is not bound here: it is caught on the document, so that it
        // removes the selected band whatever happens to hold focus.
        html! {
            <div class="plugin-equalizer">
                <EqPlot
                    plugin={plugin.clone()}
                    {rate}
                    {target}
                    {selected}
                    onselect={link.callback(Msg::SelectSection)}
                    onmove={link.callback(move |moved: Move| Msg::MoveSection(id, moved))}
                    onresonate={link.callback(move |q: Resonate| Msg::ResonateSection(id, q))}
                    ontoggle={link.callback(move |section: Section| Msg::ToggleSection(id, section))}
                    onadd={link.callback(move |band: NewBand| Msg::AddBand(id, Some(band)))}
                />

                <div class="chips">
                    { for sections }
                    {add}
                </div>

                <header class="eq-section-head">
                    <button
                        class="plugin-power"
                        onclick={ontoggle}
                        title={self.l10n.text(if enabled { "fx-bypass" } else { "fx-engage" })}
                    >
                        <span class="icon power" />
                    </button>
                    <h6 class="eq-section-title">{selected.title(plugin, &self.l10n)}</h6>
                    {remove}
                </header>
                <div class="plugin-params">
                    { for controls }
                    { self.control(ctx, plugin, output, label_of(output.key)) }
                </div>
            </div>
        }
    }

    /// Which port this plugin's detector reads, for the plugins that have one.
    fn sidechain(&self, ctx: &Context<Self>, plugin: &Plugin) -> Html {
        if !plugin.takes_sidechain() {
            return html! {};
        }

        let id = plugin.id;
        let host = ctx.props().host;
        let current = plugin.sidechain;
        let link = ctx.link();

        // A plugin cannot key off the strip it is running on, so that port is
        // not offered: a control whose every use is silently undone reads as
        // broken, and the entry means nothing anyway: detecting off its own
        // input is what "none" already is.
        let own = match host {
            ChainHost::Port { id } => id,
            ChainHost::Bus { .. } => PortId::EMPTY,
        };

        let ports = self.global.ports().borrow();

        let mut sources = ports
            .values()
            .filter(|p| p.direction == Direction::Input && p.id != own)
            .collect::<Vec<_>>();

        sources.sort_by_key(|p| (p.order, p.id));

        let chosen = sources.iter().find(|p| p.id == current.port);

        // A source that has gone away is still what this plugin is wired to, so
        // the press says so rather than quietly reading as "none" and inviting
        // the wiring to be re-done against a port that may well come back.
        let (label, style) = match (current.is_keyed(), chosen) {
            (false, _) => (self.l10n.text("fx-sidechain-none"), Style::default()),
            (true, Some(port)) => (AttrValue::from(port.name.clone()), port.style),
            (true, None) => (self.l10n.text("fx-sidechain-missing"), Style::default()),
        };

        // Changing the source keeps the point it is tapped at, and vice versa:
        // they are two halves of one link, and re-picking a port is not a
        // statement about where on it the key is taken.
        let option = |port_id: PortId, name: AttrValue, style: Style, active: bool| {
            // Marked rather than merely uncoloured: "its own input" is the
            // absence of a source, so it stays an ordinary button even if a
            // default colour ever appears behind it.
            let keyed = !port_id.is_empty();
            let link_to = Sidechain::new(port_id, current.insertion, current.channels);
            let onclick = link.callback(move |_: MouseEvent| Msg::SetSidechain(id, link_to));

            html! {
                <button
                    type="button"
                    class={classes!(
                        "menu-item",
                        "plugin-source",
                        (!keyed).then_some("plugin-source-none"),
                        active.then_some("active"),
                    )}
                    style={style.port_style()}
                    aria-pressed={active.to_string()}
                    data-test="plugin-source"
                    data-port={port_id.to_string()}
                    {onclick}
                >
                    <span class="fill">{name}</span>
                </button>
            }
        };

        // Its own input comes first and carries no colour, because it is the
        // absence of a source rather than one of them.
        let none = option(
            PortId::EMPTY,
            self.l10n.text("fx-sidechain-none"),
            Style::default(),
            !current.is_keyed(),
        );

        let offered = sources
            .iter()
            .map(|p| {
                option(
                    p.id,
                    AttrValue::from(p.name.clone()),
                    p.style,
                    p.id == current.port,
                )
            })
            .collect::<Vec<_>>();

        // Where on the source the key is taken, only once there is a source.
        // `TapSelect`, as a tap point is everywhere it is a setting: a run of the
        // four points beneath a port list read as part of picking a source rather
        // than as its own answer.
        let taps = current.is_keyed().then(|| {
            let on_change = link.callback(move |insertion| Msg::SetSidechainTap(id, insertion));

            html! {
                <>
                    <menu-label>{self.l10n.text("fx-sidechain-tap")}</menu-label>
                    <TapSelect
                        current={current.insertion}
                        prompt={self.l10n.text("fx-sidechain-tap")}
                        help={self.l10n.text("fx-sidechain-tap-hint")}
                        test="plugin-sidechain-tap"
                        onchange={on_change} />
                </>
            }
        });

        html! {
            <div class="plugin-sidechain">
                <span class="plugin-sidechain-name">{self.l10n.text("fx-sidechain")}</span>
                <button
                    ref={self.sidechain_anchor.clone()}
                    type="button"
                    class={classes!("btn", "plugin-sidechain-pick")}
                    style={style.port_style()}
                    title={self.l10n.text("fx-sidechain-hint")}
                    data-test="plugin-sidechain"
                    onclick={link.callback(|_: MouseEvent| Msg::ToggleSidechain(true))}
                >
                    <span class="fill">{label}</span>
                    // The point as the picture every other tap point is drawn as:
                    // spelled out, the words leave no room for the source's own name
                    // beside them.
                    if current.is_keyed() {
                        {tap_glyph(current.insertion)}
                    }
                    <span class="icon chevron-down" aria-hidden="true" />
                </button>

                if self.sidechain_open {
                    <ContextMenu
                        icon="arrow-turn-down-right"
                        prompt={self.l10n.text("fx-sidechain-prompt")}
                        class="plugin-source-menu"
                        anchor={self.sidechain_anchor.clone()}
                        on_close={link.callback(|()| Msg::ToggleSidechain(false))}
                    >
                        <menu-group class="plugin-sources">
                            {none}
                            { for offered }
                        </menu-group>
                        {taps}
                    </ContextMenu>
                }
            </div>
        }
    }

    /// The switch that takes an expander's slope away, which is what makes it a
    /// gate.
    fn gate(&self, ctx: &Context<Self>, plugin: &Plugin, on: bool) -> Html {
        let id = plugin.id;

        let Some(param) = plugin.params().get(expander::GATE) else {
            return Html::default();
        };

        let onclick = ctx.link().callback(move |event: MouseEvent| {
            // The row is a `<label>` that resets on a double-click, and a press
            // in here is not a press on the parameter it stands beside.
            event.stop_propagation();
            Msg::SetParam(id, param, f32::from(u8::from(!on)))
        });

        html! {
            <button
                type="button"
                class={classes!("chip", "plugin-param-gate", on.then_some("selected"))}
                aria-pressed={on.to_string()}
                data-test="plugin-gate"
                // Its own address, being its own parameter: a menu walks up to the
                // nearest thing that says what a control is. Parsed, since a plugin's
                // key is text in its descriptor and an address holds a `ConfigKey`,
                // so an unknown field carries no address rather than a half-read one.
                data-control={param
                    .key
                    .parse()
                    .ok()
                    .map(|key| ControlAddress::Param { host: ctx.props().host, plugin: id, key }.to_string())}
                title={self.l10n.text("fx-gate-hint")}
                {onclick}
            >
                {self.l10n.text("fx-gate")}
            </button>
        }
    }

    /// **The blue strip under one parameter's travel**, saying how much of it a
    /// MIDI mapping reaches. Draws nothing where nothing is mapped, which is
    /// almost everywhere; see [`RangeStrip`].
    ///
    /// The travel here is the *slider's* rather than the parameter's own, since
    /// that is what a mapping moves: a parameter logarithmic in the middle is
    /// swept in slider positions, and a range in the parameter's unit would not
    /// be a straight strip.
    fn range_strip(&self, ctx: &Context<Self>, param: &'static ParamDesc, id: PluginId) -> Html {
        let Some(key) = param.key.parse().ok() else {
            return Html::default();
        };

        let address = ControlAddress::Param {
            host: ctx.props().host,
            plugin: id,
            key,
        };

        let (min, max) = match param.unit {
            Unit::Count => (param.min as i32, param.max as i32),
            _ => (0, STEPS as i32),
        };

        html! { <RangeStrip {address} {min} {max} /> }
    }

    /// One parameter's control, chosen by what the parameter means.
    fn control(
        &self,
        ctx: &Context<Self>,
        plugin: &Plugin,
        param: &'static ParamDesc,
        name: String,
    ) -> Html {
        self.control_with(ctx, plugin, param, name, Extra::default())
    }

    /// The same, for a row that is not only its own parameter. See [`Extra`].
    fn control_with(
        &self,
        ctx: &Context<Self>,
        plugin: &Plugin,
        param: &'static ParamDesc,
        name: String,
        extra: Extra,
    ) -> Html {
        let id = plugin.id;
        let link = ctx.link();
        let value = plugin.value(param);

        // What the row *reads*, which is the parameter's own value until
        // something on the row has taken it over.
        let shown = extra.taken.unwrap_or(value);
        let taken = extra.taken.is_some();
        let onreset = link.callback(move |event: MouseEvent| {
            event.prevent_default();
            Msg::SetParam(id, param, param.default)
        });

        // **A sweeping parameter says what it is.** The travel is a control like
        // any other, so it can be learned from the editor rather than only from
        // a surface cell -- and saying so is also what lets the blue strip find
        // the mappings that move it. Parsed, since a plugin's key is text in its
        // descriptor and an address holds a `ConfigKey`, so an unknown field
        // carries no address rather than a half-read one.
        let address = param.key.parse().ok().map(|key| {
            ControlAddress::Param {
                host: ctx.props().host,
                plugin: id,
                key,
            }
            .to_string()
        });

        let body = match param.unit {
            Unit::Bool => {
                let onchange = link
                    .callback(move |on: bool| Msg::SetParam(id, param, if on { 1.0 } else { 0.0 }));

                // Unnamed, the row it stands in being the name; see `Switch::check`.
                // A component rather than the browser's own checkbox, which was drawn
                // in whatever shape the platform chose and had no `data-test` for the
                // suite to find it by.
                html! {
                    <Switch check=true on={value >= 0.5} test={param.key} {onchange} />
                }
            }
            // **A closed set of named answers is a `Select`.** It cycled on
            // click, which showed the current answer and hid every other one:
            // there was no way to see what a parameter could be, or to reach a
            // particular one except by pressing until it came round. `Switch`'s
            // own doc-comment states the rule -- "a named choice is
            // `components::Select`, whether there are two of them or five" --
            // and this was the last control on the desk not keeping it.
            Unit::Choice(names) => {
                let selected = value.round().max(0.0) as usize;

                let options = names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| Choice::new(index, AttrValue::from(*name)))
                    .collect::<Vec<_>>();

                html! {
                    <Select<usize>
                        current={selected}
                        options={options}
                        prompt={AttrValue::from(name.clone())}
                        test={param.key}
                        onchange={link.callback(move |index: usize| {
                            Msg::SetParam(id, param, index as f32)
                        })} />
                }
            }
            // A count is small and whole, so its control counts rather than
            // sweeps: every position on it is a number of things.
            Unit::Count => {
                let oninput = link.callback(move |e: InputEvent| {
                    let count = e
                        .target_dyn_into::<HtmlInputElement>()
                        .map(|el| el.value_as_number())
                        .unwrap_or(f64::from(param.default));

                    Msg::SetParam(id, param, count as f32)
                });

                let count = value.round();

                let onwheel = link.batch_callback(move |e: WheelEvent| {
                    let steps = COUNT_NOTCH.steps(&e)?;
                    let count = (count + steps as f32).clamp(param.min, param.max);
                    Some(Msg::SetParam(id, param, count))
                });

                html! {
                    <param-range data-control={address.clone()}>
                        <input
                            type="range"
                            min={param.min.to_string()}
                            max={param.max.to_string()}
                            step="1"
                            value={count.to_string()}
                            {oninput}
                            {onwheel}
                        />
                        {self.range_strip(ctx, param, id)}
                    </param-range>
                }
            }
            _ => {
                let oninput = link.callback(move |e: InputEvent| {
                    let position = e
                        .target_dyn_into::<HtmlInputElement>()
                        .map(|el| el.value_as_number())
                        .unwrap_or(0.0);

                    Msg::SetParam(id, param, from_slider(param, position))
                });

                // Nudged in slider positions rather than in the parameter's own
                // unit, so a notch is the same fraction of the travel at either
                // end of a control that is logarithmic in the middle of it.
                let position = to_slider(param, value);

                let onwheel = link.batch_callback(move |e: WheelEvent| {
                    let steps = NOTCH.steps(&e)?;
                    let position = (position + f64::from(steps)).clamp(0.0, STEPS);
                    Some(Msg::SetParam(id, param, from_slider(param, position)))
                });

                html! {
                    <param-range data-control={address.clone()}>
                        <input
                            type="range"
                            min="0"
                            max={STEPS.to_string()}
                            value={position.to_string()}
                            disabled={taken}
                            {oninput}
                            {onwheel}
                        />
                        {self.range_strip(ctx, param, id)}
                    </param-range>
                }
            }
        };

        // Beside the control and inside its cell, so the row keeps the three
        // columns every other row has: `.plugin-params` is one grid and a fourth
        // cell on one line of it would move that line's reading out of the
        // column the rest are read down.
        let body = match extra.beside {
            Some(beside) => html! { <div class="plugin-param-run">{body}{beside}</div> },
            None => body,
        };

        // A cycle button already reads as its own value, so the reading beside
        // it would only say the same thing twice. The cell stays, empty, to
        // keep every row's control the same width as the rows around it.
        let cycling = matches!(param.unit, Unit::Choice(..));

        let reading = html! {
            <>
                <span class="plugin-param-name">{name}</span>
                {body}
                <span class="plugin-param-value">
                    { if cycling { String::new() } else { format_value(param, shown) } }
                </span>
            </>
        };

        // A `<label>` forwards a click anywhere on it to its control, so a row that
        // cycles is a plain row and resets from its own control. The address is on
        // the row rather than the input, since a right-click lands wherever the
        // pointer is and the menu walks up. A key a `ConfigKey` cannot read carries
        // nothing and is not right-clickable, which cannot happen for a shipped
        // plugin.
        let address = param.key.parse().ok().map(|key| {
            ControlAddress::Param {
                host: ctx.props().host,
                plugin: id,
                key,
            }
            .to_string()
        });

        if cycling {
            return html! {
                <div
                    class="plugin-param"
                    title={format!("{}, click to cycle", param.key)}
                    data-control={address}
                >
                    {reading}
                </div>
            };
        }

        html! {
            <label
                class="plugin-param"
                title={format!("{}, Double-click to reset", param.key)}
                data-control={address}
                ondblclick={onreset}
            >
                {reading}
            </label>
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Section, selected_band_for_delete};

    #[test]
    fn delete_only_targets_a_selected_bell_band() {
        assert_eq!(
            selected_band_for_delete("Delete", Section::Band(4)),
            Some(4)
        );
        assert_eq!(
            selected_band_for_delete("Backspace", Section::Band(4)),
            None
        );
        assert_eq!(selected_band_for_delete("Delete", Section::HighPass), None);
        assert_eq!(selected_band_for_delete("Delete", Section::LowPass), None);
    }
}
