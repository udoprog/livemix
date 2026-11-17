//! The menu a right-click on any control opens.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use crate::class;
use crate::components::{
    Confirm, ControlAddress, ControlAddressExt, SurfaceId, SurfaceView, Swatch, Widget,
    controllers, midi_mappings, named,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::ui::{ContextMenu, MenuItem, OpenWindows, WindowKind, copy};

/// What the menu is aimed at, and where the pointer was when it was asked for.
///
/// `surface` is the surface the press landed on, and is `None` everywhere else
/// a control is drawn — a strip, a plugin panel, the routing matrix. **How a
/// control is drawn belongs to a cell of one surface**, so a press with no
/// surface in hand has no widget to change: the same control can sit on three
/// surfaces wearing three faces, and neither writing all three nor reading one
/// of them back at random is an answer.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Aim {
    address: ControlAddress,
    surface: Option<SurfaceId>,
    x: f64,
    y: f64,
}

pub(crate) enum Msg {
    Open(Aim),
    Close,
    Ignore,
    Add(SurfaceId),
    AddToNew,
    Remove(SurfaceId),
    SetWidget(Option<Widget>),
    Reset,
    Copy,
    Pin(bool),
    Learn(bool),
    EditRange(Option<api::MidiBindingId>),
    OpenMapping(api::MidiBindingId),
    OpenController(api::ControllerId),
    ClearMapping(api::MidiBindingId),
    ArmClear(Option<api::MidiBindingId>),
    SetView(SurfaceView),
    SetL10n(Phrases),
}

pub(crate) struct ControlMenu {
    view: SurfaceView,
    _view_handle: Option<ContextHandle<SurfaceView>>,
    windows: OpenWindows,
    _windows_handle: Option<ContextHandle<OpenWindows>>,
    global: crate::Global,
    _global_handle: Option<ContextHandle<crate::Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    aim: Option<Aim>,
    open: std::rc::Rc<std::cell::Cell<bool>>,
    listener: Option<Closure<dyn FnMut(MouseEvent)>>,
    arm_clear: Option<api::MidiBindingId>,
    clear_anchor: NodeRef,
}

impl Component for ControlMenu {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (view, _view_handle) = link_ctx::<Self, SurfaceView>(link, link.callback(Msg::SetView));

        let (windows, _windows_handle) =
            link_ctx::<Self, OpenWindows>(link, link.callback(|_| Msg::Ignore));

        let (global, _global_handle) =
            link_ctx::<Self, crate::Global>(link, link.callback(|_| Msg::Ignore));

        let (l10n, _l10n_handle) = link_ctx::<Self, Phrases>(link, link.callback(Msg::SetL10n));

        Self {
            view,
            _view_handle,
            windows,
            _windows_handle,
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            aim: None,
            open: std::rc::Rc::new(std::cell::Cell::new(false)),
            listener: None,
            arm_clear: None,
            clear_anchor: NodeRef::default(),
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, first: bool) {
        if !first {
            return;
        }

        let link = ctx.link().clone();
        let open = self.open.clone();

        let closure = Closure::<dyn FnMut(MouseEvent)>::new(move |event: MouseEvent| {
            if open.get() {
                link.send_message(Msg::Close);
                return;
            }

            let target = event.target().and_then(|t| t.dyn_into::<Element>().ok());

            let address = target
                .as_ref()
                .and_then(|element| element.closest("[data-control]").ok().flatten())
                .and_then(|element| element.get_attribute("data-control"))
                .and_then(|token| token.parse::<ControlAddress>().ok());

            let Some(address) = address else {
                return;
            };

            let surface = target
                .as_ref()
                .and_then(|element| element.closest("[data-surface]").ok().flatten())
                .and_then(|element| element.get_attribute("data-surface"))
                .and_then(|token| token.parse::<SurfaceId>().ok());

            event.prevent_default();

            link.send_message(Msg::Open(Aim {
                address,
                surface,
                x: f64::from(event.client_x()),
                y: f64::from(event.client_y()),
            }));
        });

        if let Some(document) = web_sys::window().and_then(|w| w.document()) {
            let _ = document
                .add_event_listener_with_callback("contextmenu", closure.as_ref().unchecked_ref());
        }

        self.listener = Some(closure);
    }

    fn destroy(&mut self, _: &Context<Self>) {
        let Some(closure) = self.listener.take() else {
            return;
        };

        if let Some(document) = web_sys::window().and_then(|w| w.document()) {
            let _ = document.remove_event_listener_with_callback(
                "contextmenu",
                closure.as_ref().unchecked_ref(),
            );
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Msg) -> bool {
        let aimed = self.aim.clone();
        let redraw = self.answer(msg, aimed);

        self.open.set(self.aim.is_some());
        redraw
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        self.render(ctx)
    }
}

impl ControlMenu {
    /// What one press means. Split out so [`Component::update`] has one place to
    /// put the shared open-flag back in step afterwards.
    fn answer(&mut self, msg: Msg, aim: Option<Aim>) -> bool {
        let aimed = aim.as_ref().map(|aim| aim.address);

        match msg {
            Msg::Open(aim) => {
                self.aim = Some(aim);
                self.arm_clear = None;
                true
            }
            Msg::Close => {
                if self.aim.is_none() {
                    return false;
                }

                self.aim = None;
                self.arm_clear = None;
                true
            }
            Msg::Ignore => false,
            Msg::SetView(view) => {
                self.view = view;
                self.aim.is_some()
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                self.aim.is_some()
            }
            Msg::Add(id) => {
                if let Some(address) = aimed {
                    self.view.add_control(id, address);
                }

                self.aim = None;
                true
            }
            Msg::AddToNew => {
                if let Some(address) = aimed {
                    let id = self.view.add_surface();
                    self.view.add_control(id, address);
                    self.windows.show(WindowKind::Surface(id));
                }

                self.aim = None;
                true
            }
            Msg::Remove(id) => {
                if let Some(address) = aimed {
                    self.view.remove_control(id, address);
                }

                self.aim = None;
                true
            }
            Msg::SetWidget(widget) => {
                if let Some(aim) = &aim
                    && let Some(id) = aim.surface
                {
                    let config = self.view.config(id);

                    if let Some(index) = config.find(aim.address) {
                        self.view.set_config(id, config.with_widget(index, widget));
                    }
                }

                self.aim = None;
                true
            }
            Msg::Reset => {
                if let Some(address) = aimed
                    && let Some(reading) = address.read(&self.global, &self.l10n)
                {
                    address.write(&self.global, reading.detent);
                }

                self.aim = None;
                true
            }
            Msg::Copy => {
                if let Some(address) = aimed {
                    copy(&address.to_string());
                }

                self.aim = None;
                true
            }
            Msg::Pin(pin) => {
                if let Some(address) = aimed {
                    self.global.update_systray_config(|config| match pin {
                        true => config.pin(address),
                        false => config.unpin(address),
                    });
                }

                self.aim = None;
                true
            }
            Msg::ArmClear(armed) => {
                self.arm_clear = armed;
                true
            }
            Msg::EditRange(binding) => {
                self.global.set_midi_range_edit(binding);
                self.aim = None;
                true
            }
            Msg::OpenMapping(id) => {
                self.windows.show(WindowKind::MidiMapping(id));
                self.aim = None;
                true
            }
            Msg::OpenController(id) => {
                self.windows.show(WindowKind::Midi(Some(id)));
                self.aim = None;
                true
            }
            Msg::ClearMapping(id) => {
                midi_mappings::clear(&self.global, id);
                self.arm_clear = None;
                self.aim = None;
                true
            }
            Msg::Learn(armed) => {
                if let Some(address) = aimed {
                    self.global.set_midi_learn((!armed).then_some(address));
                }

                self.aim = None;
                true
            }
        }
    }

    /// The menu itself. Nothing is drawn until a control has been right-clicked:
    /// the press arrives through the document listener, not through anything
    /// rendered here.
    fn render(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let Some(aim) = &self.aim else {
            return Html::default();
        };

        let address = aim.address;
        let reading = address.read(&self.global, &self.l10n);
        let holders = self.view.holding(address);

        let armed = *self.global.midi_learn().borrow() == Some(address);
        let pinned = self.global.systray_config().contains(address);
        let editing = crate::components::range_strip::editing_of(&self.global, address);

        let ranged = reading
            .as_ref()
            .is_some_and(|reading| reading.max.saturating_sub(reading.min) > 1);

        let span = reading
            .as_ref()
            .map_or((0, 0), |reading| (reading.min, reading.max));

        let mappings = midi_mappings::mappings_of(&self.global, address);

        let arming = self
            .arm_clear
            .filter(|id| mappings.iter().any(|&(held, _)| held == *id));

        let (label, help) = match &reading {
            Some(reading) => {
                let named = named(address, reading, &self.l10n);
                let label = crate::components::midi_mapping_config::control_name(
                    &self.global,
                    address,
                    reading,
                    &self.l10n,
                );

                (label, Some(named.hint))
            }
            None => (AttrValue::from(address.to_string()), None),
        };

        let drawn = aim.surface.and_then(|id| {
            let config = self.view.config(id);
            config
                .find(address)
                .map(|index| config.cells[index].widget())
        });

        let current = drawn.unwrap_or_else(|| address.default_widget());

        let elsewhere = self
            .view
            .ids()
            .into_iter()
            .filter(|id| !holders.contains(id));

        let add = elsewhere.map(|id| {
            let name = self.view.name_of(id, &self.l10n);
            let onclick = link.callback(move |_: MouseEvent| Msg::Add(id));

            html! {
                <MenuItem test="control-add" {onclick}>
                    <Swatch color={self.view.color_of(id)} />
                    <span class={class::FILL}>
                        {self.l10n.msg("control-add-to", &args([("name", name.to_string())]))}
                    </span>
                </MenuItem>
            }
        });

        let remove = holders.iter().map(|&id| {
            let name = self.view.name_of(id, &self.l10n);
            let onclick = link.callback(move |_: MouseEvent| Msg::Remove(id));

            html! {
                <MenuItem danger=true test="control-remove" {onclick}>
                    <Swatch color={self.view.color_of(id)} />
                    <span class={class::FILL}>
                        {self.l10n.msg("control-remove-from", &args([("name", name.to_string())]))}
                    </span>
                </MenuItem>
            }
        });

        let widgets = address.widgets().iter().map(|&widget| {
            let active = widget == current;
            let onclick = link.callback(move |_: MouseEvent| Msg::SetWidget(Some(widget)));

            html! {
                <MenuItem
                    {active}
                    pressed={active}
                    test="control-widget"
                    choice={widget.name()}
                    {onclick}
                >
                    <span>{self.l10n.text(widget_key(widget))}</span>
                </MenuItem>
            }
        });

        if let Some(id) = editing {
            let reads = mappings
                .iter()
                .find(|(held, _)| *held == id)
                .map(|(_, mapping)| {
                    let (low, high) = mapping.span_within(span);
                    (
                        midi_mappings::reads_as(&self.l10n, mapping.trigger),
                        low,
                        high,
                    )
                });

            return html! {
                <ContextMenu
                    key={address.to_string()}
                    icon="arrows-pointing-out"
                    prompt={self.l10n.text("control-midi-range")}
                    label={label}
                    {help}
                    at={(aim.x, aim.y)}
                    on_close={link.callback(|()| Msg::Close)}
                >
                    if let Some((reads, low, high)) = reads {
                        <menu-note>{self.l10n.msg(
                            "control-midi-range-reading",
                            &args([
                                ("mapping", reads),
                                ("low", low.to_string()),
                                ("high", high.to_string()),
                            ]),
                        )}</menu-note>
                    }

                    <MenuItem
                        test="control-midi-range-done"
                        title={self.l10n.text("control-midi-range-done-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::EditRange(None))}
                    >
                        <icon
                            name="arrows-pointing-out"
                            class={class::MENU_GLYPH}
                            aria-hidden="true"
                        />
                        <span>{self.l10n.text("control-midi-range-done")}</span>
                    </MenuItem>
                </ContextMenu>
            };
        }

        html! {
            <>
            <ContextMenu
                key={address.to_string()}
                icon="squares-2x2"
                test="control-menu"
                prompt={self.l10n.text("control-menu")}
                label={label}
                {help}
                at={(aim.x, aim.y)}
                on_close={link.callback(|()| Msg::Close)}
            >
                <menu-group>
                    {for add}

                    <MenuItem
                        test="control-add-new"
                        title={self.l10n.text("control-add-to-new-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::AddToNew)}
                    >
                        <icon name="squares-plus" class={class::MENU_GLYPH} aria-hidden="true" />
                        <span>{self.l10n.text("control-add-to-new")}</span>
                    </MenuItem>

                    if reading.is_some() || pinned {
                        <MenuItem
                            test="control-systray"
                            title={self.l10n.text(if pinned {
                                "control-systray-remove-hint"
                            } else {
                                "control-systray-add-hint"
                            })}
                            onclick={link.callback(move |_: MouseEvent| Msg::Pin(!pinned))}
                        >
                            <icon name="map-pin" class={class::MENU_GLYPH} aria-hidden="true" />
                            <span>{self.l10n.text(if pinned {
                                "control-systray-remove"
                            } else {
                                "control-systray-add"
                            })}</span>
                        </MenuItem>
                    }

                    {for remove}
                </menu-group>

                if drawn.is_some() {
                    <separator />

                    <menu-label>{self.l10n.text("control-widget")}</menu-label>

                    <menu-group>
                        {for widgets}

                        <MenuItem
                            test="control-widget-default"
                            onclick={link.callback(|_: MouseEvent| Msg::SetWidget(None))}
                        >
                            <span>{self.l10n.text("control-widget-default")}</span>
                        </MenuItem>
                    </menu-group>
                }

                if reading.is_some() {
                    <separator />

                    <menu-label>{self.l10n.text("control-midi")}</menu-label>

                    <menu-group>
                        <MenuItem
                            active={armed}
                            pressed={armed}
                            test="control-midi-learn"
                            title={self.l10n.text(if armed {
                                "control-midi-learn-cancel-hint"
                            } else {
                                "control-midi-learn-hint"
                            })}
                            onclick={link.callback(move |_: MouseEvent| Msg::Learn(armed))}
                        >
                            <icon name="signal" class={class::MENU_GLYPH} aria-hidden="true" />
                            <span>{self.l10n.text(if armed {
                                "control-midi-learn-cancel"
                            } else {
                                "control-midi-learn"
                            })}</span>
                        </MenuItem>
                    </menu-group>
                }

                if !mappings.is_empty() {
                    <separator />

                    <menu-label data-test="control-midi-mappings">
                        {self.l10n.text("control-midi-mappings")}
                    </menu-label>

                    <menu-group>
                        {for mappings.iter().map(|(id, mapping)| {
                            let id = *id;
                            let controller = mapping.controller;

                            html! {
                                <menu-identity
                                    key={id.to_string()}
                                    data-test="control-midi-mapping"
                                >
                                    <MenuItem
                                        lead=true
                                        test="control-midi-controller"
                                        title={self.l10n.text("control-midi-controller-hint")}
                                        onclick={link.callback(move |_: MouseEvent| {
                                            Msg::OpenController(controller)
                                        })}
                                    >
                                        <icon
                                            name="signal"
                                            class={class::IDENTITY_GLYPH}
                                            aria-hidden="true"
                                        />
                                        <controllers::ControllerName
                                            {controller}
                                            class={classes!(class::FILL, class::IDENTITY_NAME)}
                                            fallback={self.l10n.text(controllers::missing_key(
                                                controller,
                                                "control-midi-mapping-orphan",
                                            ))}
                                        />
                                    </MenuItem>

                                    <span class={classes!(class::SEGMENTED, class::IDENTITY_ACTIONS)}>
                                        <button
                                            type="button"
                                            class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::IDENTITY_PRESS)}
                                            data-test="control-midi-mapping-open"
                                            title={self.l10n.text("control-midi-mapping-open-hint")}
                                            onclick={link.callback(move |_: MouseEvent| {
                                                Msg::OpenMapping(id)
                                            })}
                                        >
                                            <icon name="cog-6-tooth" aria-hidden="true" />
                                        </button>

                                        if ranged {
                                            <button
                                                type="button"
                                                class={classes!(plinth::class::BUTTON, class::IDENTITY_PRESS)}
                                                data-test="control-midi-range"
                                                title={self.l10n.text("control-midi-range-hint")}
                                                onclick={link.callback(move |_: MouseEvent| {
                                                    Msg::EditRange(Some(id))
                                                })}
                                            >
                                                <icon
                                                    name="arrows-pointing-out"
                                                    aria-hidden="true"
                                                />
                                            </button>
                                        }

                                        <button
                                            ref={(self.arm_clear == Some(id))
                                                .then(|| self.clear_anchor.clone())
                                                .unwrap_or_default()}
                                            type="button"
                                            class={classes!(plinth::class::BUTTON, plinth::class::ICON, plinth::class::DANGER, class::IDENTITY_PRESS)}
                                            data-test="control-midi-mapping-clear"
                                            title={self.l10n.text("control-midi-mapping-clear-hint")}
                                            onclick={link.callback(move |_: MouseEvent| {
                                                Msg::ArmClear(Some(id))
                                            })}
                                        >
                                            <icon name="trash" aria-hidden="true" />
                                        </button>
                                    </span>
                                </menu-identity>
                            }
                        })}
                    </menu-group>
                }

                <separator />

                <menu-group>
                    if reading.is_some() {
                        <MenuItem
                            test="control-reset"
                            title={self.l10n.text("control-reset-hint")}
                            onclick={link.callback(|_: MouseEvent| Msg::Reset)}
                        >
                            <icon name="arrow-path" class={class::MENU_GLYPH} aria-hidden="true" />
                            <span>{self.l10n.text("control-reset")}</span>
                        </MenuItem>
                    }

                    <MenuItem
                        title={address.to_string()}
                        test="control-copy-address"
                        onclick={link.callback(|_: MouseEvent| Msg::Copy)}
                    >
                        <icon name="clipboard-document" class={class::MENU_GLYPH} aria-hidden="true" />
                        <span>{self.l10n.text("control-copy-address")}</span>
                    </MenuItem>
                </menu-group>

                if let Some(doomed) = arming {
                    <Confirm
                        prompt={self.l10n.text("control-midi-clear-prompt")}
                        cost={self.l10n.text("control-midi-clear-cost")}
                        action={self.l10n.text("control-midi-clear-action")}
                        anchor={self.clear_anchor.clone()}
                        test="control-midi-clear-confirm"
                        onconfirm={link.callback(move |()| Msg::ClearMapping(doomed))}
                        oncancel={link.callback(|()| Msg::ArmClear(None))} />
                }
            </ContextMenu>
            </>
        }
    }
}

/// The l10n key naming one widget. A `match` rather than a formatted key, so a
/// widget added later is a compile error here rather than a missing string.
fn widget_key(widget: Widget) -> &'static str {
    match widget {
        Widget::Fader => "control-widget-fader",
        Widget::Slider => "control-widget-slider",
        Widget::Knob => "control-widget-knob",
        Widget::Toggle => "control-widget-toggle",
        Widget::Button => "control-widget-button",
        Widget::Menu => "control-widget-menu",
        Widget::Readout => "control-widget-readout",
        Widget::Meter => "control-widget-meter",
    }
}
