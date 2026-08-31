//! The menu a right-click on any control opens.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use crate::components::{
    Confirm, ControlAddress, ControlAddressExt, SurfaceId, SurfaceView, Swatch, Widget,
    controllers, midi_mappings, named,
};
use crate::l10n::{L10n, args};
use crate::ui::{ContextMenu, OpenWindows, WindowKind, copy};

/// What the menu is aimed at, and where the pointer was when it was asked for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Aim {
    address: ControlAddress,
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
    Learn(bool),
    EditRange(Option<api::MidiBindingId>),
    OpenMapping(api::MidiBindingId),
    OpenController(api::ControllerId),
    ClearMapping(api::MidiBindingId),
    ArmClear(Option<api::MidiBindingId>),
    SetView(SurfaceView),
    SetL10n(L10n),
}

pub(crate) struct ControlMenu {
    view: SurfaceView,
    _view_handle: ContextHandle<SurfaceView>,
    windows: OpenWindows,
    _windows_handle: ContextHandle<OpenWindows>,
    global: crate::Global,
    _global_handle: ContextHandle<crate::Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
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

        let (view, _view_handle) = link
            .context::<SurfaceView>(link.callback(Msg::SetView))
            .expect("missing surface view");

        let (windows, _windows_handle) = link
            .context::<OpenWindows>(link.callback(|_| Msg::Ignore))
            .expect("missing open windows");

        let (global, _global_handle) = link
            .context::<crate::Global>(link.callback(|_| Msg::Ignore))
            .expect("missing global");

        let (l10n, _l10n_handle) = link
            .context::<L10n>(link.callback(Msg::SetL10n))
            .expect("missing l10n");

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

            let address = event
                .target()
                .and_then(|target| target.dyn_into::<Element>().ok())
                .and_then(|element| element.closest("[data-control]").ok().flatten())
                .and_then(|element| element.get_attribute("data-control"))
                .and_then(|token| token.parse::<ControlAddress>().ok());

            let Some(address) = address else {
                return;
            };

            event.prevent_default();

            link.send_message(Msg::Open(Aim {
                address,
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
        let aimed = self.aim.as_ref().map(|aim| aim.address);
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
    fn answer(&mut self, msg: Msg, aimed: Option<ControlAddress>) -> bool {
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
                if let Some(address) = aimed {
                    for id in self.view.holding(address) {
                        let config = self.view.config(id);

                        if let Some(index) = config.find(address) {
                            self.view.set_config(id, config.with_widget(index, widget));
                        }
                    }
                }

                self.aim = None;
                true
            }
            Msg::Reset => {
                if let Some(address) = aimed
                    && let Some(reading) = address.read(&self.global)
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
                self.global.set_midi_filter(Some(id));
                self.windows.show(WindowKind::Midi);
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
        let reading = address.read(&self.global);
        let holders = self.view.holding(address);

        let armed = *self.global.midi_learn().borrow() == Some(address);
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

                let label = match address.strip() {
                    Some(_) => AttrValue::from(self.l10n.msg(
                        "control-subject",
                        &args([
                            ("control", named.name.to_string()),
                            ("strip", reading.label.clone()),
                        ]),
                    )),
                    None => named.name,
                };

                (label, Some(named.hint))
            }
            None => (AttrValue::from(address.to_string()), None),
        };

        let current = holders
            .first()
            .and_then(|&id| {
                let config = self.view.config(id);
                config
                    .find(address)
                    .map(|index| config.cells[index].widget())
            })
            .unwrap_or_else(|| address.default_widget());

        let elsewhere = self
            .view
            .ids()
            .into_iter()
            .filter(|id| !holders.contains(id));

        let add = elsewhere.map(|id| {
            let name = self.view.name_of(id, &self.l10n);
            let onclick = link.callback(move |_: MouseEvent| Msg::Add(id));

            html! {
                <button class="menu-item" data-test="control-add" {onclick}>
                    <Swatch color={self.view.color_of(id)} />
                    <span class="fill">
                        {self.l10n.msg("control-add-to", &args([("name", name.to_string())]))}
                    </span>
                </button>
            }
        });

        let remove = holders.iter().map(|&id| {
            let name = self.view.name_of(id, &self.l10n);
            let onclick = link.callback(move |_: MouseEvent| Msg::Remove(id));

            html! {
                <button class="menu-item danger" data-test="control-remove" {onclick}>
                    <Swatch color={self.view.color_of(id)} />
                    <span class="fill">
                        {self.l10n.msg("control-remove-from", &args([("name", name.to_string())]))}
                    </span>
                </button>
            }
        });

        let widgets = address.widgets().iter().map(|&widget| {
            let onclick = link.callback(move |_: MouseEvent| Msg::SetWidget(Some(widget)));

            html! {
                <button
                    class={classes!("btn", (widget == current).then_some("active"))}
                    aria-pressed={(widget == current).to_string()}
                    data-test="control-widget"
                    data-widget={widget.name()}
                    {onclick}
                >
                    {self.l10n.text(widget_key(widget))}
                </button>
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
                    class="control-menu"
                    prompt={self.l10n.text("control-midi-range")}
                    label={label}
                    {help}
                    at={(aim.x, aim.y)}
                    on_close={link.callback(|()| Msg::Close)}
                >
                    <menu-group data-test="control-menu-range">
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

                        <button
                            class="menu-item"
                            data-test="control-midi-range-done"
                            title={self.l10n.text("control-midi-range-done-hint")}
                            onclick={link.callback(|_: MouseEvent| Msg::EditRange(None))}
                        >
                            <span class="icon arrows-pointing-out" aria-hidden="true" />
                            <span>{self.l10n.text("control-midi-range-done")}</span>
                        </button>
                    </menu-group>
                </ContextMenu>
            };
        }

        html! {
            <>
            <ContextMenu
                key={address.to_string()}
                icon="squares-2x2"
                class="control-menu"
                prompt={self.l10n.text("control-menu")}
                label={label}
                {help}
                at={(aim.x, aim.y)}
                on_close={link.callback(|()| Msg::Close)}
            >
                <menu-group data-test="control-menu">
                    {for add}

                    <button
                        class="menu-item"
                        data-test="control-add-new"
                        title={self.l10n.text("control-add-to-new-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::AddToNew)}
                    >
                        <span class="icon squares-plus" aria-hidden="true" />
                        <span>{self.l10n.text("control-add-to-new")}</span>
                    </button>

                    {for remove}
                </menu-group>

                if !holders.is_empty() {
                    <separator />

                    <menu-group class="segmented">
                        {for widgets}

                        <button
                            class="btn"
                            data-test="control-widget-default"
                            onclick={link.callback(|_: MouseEvent| Msg::SetWidget(None))}
                        >
                            {self.l10n.text("control-widget-default")}
                        </button>
                    </menu-group>
                }

                if reading.is_some() {
                    <separator />

                    <menu-label>{self.l10n.text("control-midi")}</menu-label>

                    <menu-group>
                        <button
                            class={classes!("menu-item", armed.then_some("active"))}
                            aria-pressed={armed.to_string()}
                            data-test="control-midi-learn"
                            title={self.l10n.text(if armed {
                                "control-midi-learn-cancel-hint"
                            } else {
                                "control-midi-learn-hint"
                            })}
                            onclick={link.callback(move |_: MouseEvent| Msg::Learn(armed))}
                        >
                            <span class="icon signal" aria-hidden="true" />
                            <span>{self.l10n.text(if armed {
                                "control-midi-learn-cancel"
                            } else {
                                "control-midi-learn"
                            })}</span>
                        </button>
                    </menu-group>
                }

                if !mappings.is_empty() {
                    <separator />

                    <menu-label>{self.l10n.text("control-midi-mappings")}</menu-label>

                    <menu-group>
                        {for mappings.iter().map(|(id, mapping)| {
                            let id = *id;
                            let controller = mapping.controller;
                            let held = controllers::held(&self.global, controller);

                            let name = held.as_ref().map_or_else(
                                || self.l10n.text("control-midi-mapping-orphan").to_string(),
                                |held| controllers::label(controller, held),
                            );

                            html! {
                                <menu-identity
                                    key={id.to_string()}
                                    data-test="control-midi-mapping"
                                >
                                    <button
                                        type="button"
                                        class="menu-item"
                                        data-test="control-midi-controller"
                                        title={self.l10n.text("control-midi-controller-hint")}
                                        onclick={link.callback(move |_: MouseEvent| {
                                            Msg::OpenController(controller)
                                        })}
                                    >
                                        <span class="icon signal" aria-hidden="true" />
                                        <span
                                            class="fill midi-device"
                                            style={held.as_ref().map(|held| {
                                                held.style().port_style().to_string()
                                            })}
                                        >{name}</span>
                                    </button>

                                    <span class="segmented">
                                        <button
                                            type="button"
                                            class="btn"
                                            data-test="control-midi-mapping-open"
                                            title={self.l10n.text("control-midi-mapping-open-hint")}
                                            onclick={link.callback(move |_: MouseEvent| {
                                                Msg::OpenMapping(id)
                                            })}
                                        >
                                            <span class="icon cog-6-tooth" aria-hidden="true" />
                                        </button>

                                        if ranged {
                                            <button
                                                type="button"
                                                class="btn"
                                                data-test="control-midi-range"
                                                title={self.l10n.text("control-midi-range-hint")}
                                                onclick={link.callback(move |_: MouseEvent| {
                                                    Msg::EditRange(Some(id))
                                                })}
                                            >
                                                <span
                                                    class="icon arrows-pointing-out"
                                                    aria-hidden="true"
                                                />
                                            </button>
                                        }

                                        <button
                                            ref={(self.arm_clear == Some(id))
                                                .then(|| self.clear_anchor.clone())
                                                .unwrap_or_default()}
                                            type="button"
                                            class="btn btn-danger"
                                            data-test="control-midi-mapping-clear"
                                            title={self.l10n.text("control-midi-mapping-clear-hint")}
                                            onclick={link.callback(move |_: MouseEvent| {
                                                Msg::ArmClear(Some(id))
                                            })}
                                        >
                                            <span class="icon trash" aria-hidden="true" />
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
                        <button
                            class="menu-item"
                            data-test="control-reset"
                            title={self.l10n.text("control-reset-hint")}
                            onclick={link.callback(|_: MouseEvent| Msg::Reset)}
                        >
                            <span class="icon arrow-path" aria-hidden="true" />
                            <span>{self.l10n.text("control-reset")}</span>
                        </button>
                    }

                    <button
                        class="menu-item"
                        title={address.to_string()}
                        data-test="control-copy-address"
                        onclick={link.callback(|_: MouseEvent| Msg::Copy)}
                    >
                        <span class="icon clipboard" aria-hidden="true" />
                        <span>{self.l10n.text("control-copy-address")}</span>
                    </button>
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
        Widget::Knob => "control-widget-knob",
        Widget::Toggle => "control-widget-toggle",
        Widget::Button => "control-widget-button",
        Widget::Readout => "control-widget-readout",
        Widget::Meter => "control-widget-meter",
    }
}
