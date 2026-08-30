//! The menu a right-click on any control opens.
//!
//! One handler rather than one per control: every control that can be put on a
//! surface carries `data-control`, and this listens for `contextmenu` once over
//! the whole workspace, walking up with `closest("[data-control]")`. A handler per
//! control would be twenty-odd callbacks rebuilt on every render, and — the real
//! argument — a control added later gets this menu by saying what it is rather
//! than by being added to a hand-written list.
//!
//! The caveat on [`crate::ui::ContextMenu`]'s `anchor` is about assuming
//! `event.target()` is the element a handler was written on; nothing here does.
//!
//! Two presses: the first opens this and suppresses the browser's menu, and the
//! second gives the browser's, `prevent_default` being called on exactly one path.
//! That check comes first, since the menu's backdrop covers the viewport and
//! `closest` would find nothing under it anyway.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use crate::components::{
    ControlAddress, ControlAddressExt, SurfaceId, SurfaceView, Swatch, Widget, named,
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
    EditRange(bool),
    Mappings,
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
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, first: bool) {
        if !first {
            return;
        }

        let link = ctx.link().clone();
        let open = self.open.clone();

        let closure = Closure::<dyn FnMut(MouseEvent)>::new(move |event: MouseEvent| {
            // Asked first and synchronously: whether to suppress the browser's menu
            // has to be decided while the event is still being dispatched, hence a
            // shared cell rather than component state. A menu that is up means this
            // press is the browser's.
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

            // Not over a control: the browser's menu, exactly as before this
            // existed. `prevent_default` is reached on one path and one only.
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

        // The listener reads this rather than the field, so the two are put back
        // in step here — once, at the end, rather than in each of the arms that
        // clears the aim.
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
                true
            }
            Msg::Close => {
                if self.aim.is_none() {
                    return false;
                }

                self.aim = None;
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
            // The surface is made and then shown, in that order, which is what
            // the provider nesting in `main.rs` is arranged around: the window
            // manager places a window exactly once, and it cannot place one
            // showing a surface it has not been told about.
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
            // The control's own default value, read and written through the same
            // resolver everything else goes through.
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
            // Unaimed, like the inspector and the logs: it is a list, and one
            // filtered to the control that opened it would answer a different
            // question from the one somebody asks it — which is *what else*
            // answers to this knob.
            Msg::Mappings => {
                self.windows.show(WindowKind::Midi);
                self.aim = None;
                true
            }
            // **Armed here and let go of by looking away.** The strip is a few
            // pixels along a fader, so it takes no gesture until it is asked
            // for -- a strip that answered the wheel on the way past would turn
            // a scroll over a mixer into a range nobody meant to change. The
            // menu closes, since what happens next is the pointer on the strip.
            Msg::EditRange(armed) => {
                if let Some(address) = aimed {
                    self.global
                        .set_midi_range_edit((!armed).then_some(address));
                }

                self.aim = None;
                true
            }
            // The menu closes either way: what happens next is a hand on a
            // knob, and a menu standing over the mixer while somebody reaches
            // for the desk is in the way of the only thing left to do.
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

        // Read at render rather than watched: the menu is opened by a press, so
        // what it draws is only ever a moment old, and it closes on the press
        // that would change this.
        let armed = *self.global.midi_learn().borrow() == Some(address);
        let editing = *self.global.midi_range_edit().borrow() == Some(address);

        // **Only a control with a travel and something mapped to it.** A range
        // is a part of a travel, so a switch has none; and a range with no
        // mapping to hold it is a setting with nowhere to be stored.
        let ranged = reading
            .as_ref()
            .is_some_and(|reading| reading.max.saturating_sub(reading.min) > 1);

        // How many mappings already move this control. Counted rather than
        // asked as a yes-or-no, because two is the interesting answer: it is
        // what somebody opens the window to find.
        let mapped = self
            .global
            .configs()
            .borrow()
            .iter()
            .filter_map(|(key, payload)| {
                api::MidiMapping::id_of(key)?;
                api::MidiMapping::decode(payload)
            })
            .filter(|mapping| mapping.control == address)
            .count();

        // **What the control is, then which strip it is on** — in that order,
        // because the menu is about the control and the strip is which one of
        // them. It named the strip alone, so right-clicking a mute, a solo and a
        // trim on one channel opened three menus headed identically, and the
        // only way to tell what had been aimed at was to add it and look. The
        // sentence saying what the control *does* goes behind the heading rather
        // than across it; see `ContextMenu::help`.
        //
        // A control that is no longer there has neither, and the token is what
        // is left — the same thing a cell outliving what it names draws, and
        // what this menu's own last button copies.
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
                    // A parameter is inside a chain rather than on a strip, and
                    // its own name is already the plugin's word for it.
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

        // Where it can go: every surface not already holding it, and always a
        // new one — a workspace with no surfaces yet is the ordinary case, since
        // a surface is something somebody makes.
        let elsewhere = self
            .view
            .ids()
            .into_iter()
            .filter(|id| !holders.contains(id));

        // **Every row carries the surface's colour**, which is the only thing on
        // it that tells one surface from another: a session with three surfaces
        // nobody has named offered *Add to Surface* three times, and picking the
        // right one was a matter of trying them. A surface has a colour from the
        // moment it exists (`SurfaceView::color_of`), so this needs nothing to
        // have been set up first — which is the whole point, since not naming
        // them is exactly the case that was broken.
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

        // Only the widgets this control can honestly wear. A fader standing for
        // a mute is not among them, so it is not offered — a control that cannot
        // act is removed rather than drawn inert.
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

        html! {
            <>
            // Keyed by the address: the popover re-places itself only when its
            // measured size changes, so a menu moved to a new point at the same
            // size would otherwise stay where it was.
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
                        onclick={link.callback(|_: MouseEvent| Msg::AddToNew)}
                    >
                        {self.l10n.text("control-add-to-new")}
                    </button>

                    {for remove}
                </menu-group>

                if !holders.is_empty() {
                    <separator />

                    // A single control divided rather than a run of rows: what is
                    // being picked is one setting's value, so the answers are
                    // joined and each is centred in its own share. The one place a
                    // menu holds `.btn`s and not `.menu-item`s.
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

                // Offered on every control the menu can be opened on, which is
                // every control that can be put on a surface: the delegation is
                // what makes that true, and there is no list here to keep up
                // with it. A control that is gone is the one exception — there
                // is nothing left for a message to move.
                if reading.is_some() {
                    <separator />

                    <menu-group>
                        <button
                            class={classes!("menu-item", armed.then_some("active"))}
                            aria-pressed={armed.to_string()}
                            data-test="control-midi-learn"
                            onclick={link.callback(move |_: MouseEvent| Msg::Learn(armed))}
                        >
                            {self.l10n.text(if armed {
                                "control-midi-learn-cancel"
                            } else {
                                "control-midi-learn"
                            })}
                        </button>

                        // **Only where there is a range to edit**, which is a
                        // control with a travel that something is mapped to.
                        // The gesture is on the strip; this is what hands it
                        // over, and what says the strip is there at all.
                        if mapped > 0 && ranged {
                            <button
                                class={classes!("menu-item", editing.then_some("active"))}
                                aria-pressed={editing.to_string()}
                                data-test="control-midi-range"
                                onclick={link.callback(move |_: MouseEvent| Msg::EditRange(editing))}
                            >
                                {self.l10n.text(if editing {
                                    "control-midi-range-done"
                                } else {
                                    "control-midi-range"
                                })}
                            </button>
                        }

                        // Only where this control already answers to something,
                        // because the window is where a mapping is read and
                        // there is nothing to read otherwise. It is the count
                        // that makes the row worth offering at all: two knobs
                        // bound to one fader is the case somebody opens this to
                        // find, and the row says so before it is pressed.
                        if mapped > 0 {
                            <button
                                class="menu-item"
                                data-test="control-midi-mappings"
                                onclick={link.callback(|_: MouseEvent| Msg::Mappings)}
                            >
                                {self.l10n.msg(
                                    "control-midi-mappings",
                                    &args([("count", mapped.to_string())]),
                                )}
                            </button>
                        }
                    </menu-group>
                }

                <separator />

                <menu-group>
                    if reading.is_some() {
                        <button
                            class="menu-item"
                            data-test="control-reset"
                            onclick={link.callback(|_: MouseEvent| Msg::Reset)}
                        >
                            {self.l10n.text("control-reset")}
                        </button>
                    }

                    <button
                        class="menu-item"
                        title={address.to_string()}
                        data-test="control-copy-address"
                        onclick={link.callback(|_: MouseEvent| Msg::Copy)}
                    >
                        {self.l10n.text("control-copy-address")}
                    </button>
                </menu-group>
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
