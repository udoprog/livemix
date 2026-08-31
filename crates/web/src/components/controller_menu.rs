//! **One controller, and everything that can be done to it, wherever it is
//! named.**
//!
//! A controller is named in four places -- the controllers page, the mappings
//! window's group headings, the traffic log's lines, and the source table beside
//! them -- and until now only the first could act on one. The other three drew a
//! name and offered nothing, so finding a surface in the log and wanting to see
//! what answers to it meant going and finding it again somewhere else.
//!
//! # It is a menu rather than a run of presses
//!
//! The controllers page carried these as seven buttons on its row, which is what
//! a page with room can do. A log line has no room, and a group heading has less
//! -- and the moment a line offers two of them it is choosing between a second
//! button and a menu. So it is a menu, and the page wears it too: one list to
//! keep in step rather than a row and three shorter copies of it.
//!
//! # Remove is on it everywhere
//!
//! Which is the one row that reads differently depending on where it is pressed.
//! On the controllers page the row disappears, which is the obvious result. In
//! the log the line stays -- it is a message that has already happened -- and in
//! the mappings window the mappings being read are what is left naming nothing.
//!
//! It is offered anyway, with the confirm it already had: that confirm names how
//! many mappings the removal will orphan, which is what makes it safe to press
//! from a window where the consequence is not on screen.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::components::{ConfigTarget, controllers};
use crate::l10n::{L10n, args};
use crate::ui::{
    ContextMenu, OpenWindows, RoutingAxis, RoutingEnd, RoutingFilter, RoutingKind, RoutingSignal,
    WindowKind,
};

pub(crate) enum Msg {
    Wire(api::PortId, api::Direction),
    Mappings,
    Configure,
    Feedback(bool),
    Share(bool),
    ArmRemove(bool),
    Remove,
    Close,
    SetGlobal(Global),
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) controller: api::ControllerId,
    /// Where the menu is drawn, which is where the pointer was.
    pub(crate) at: (f64, f64),
    pub(crate) on_close: Callback<()>,
}

pub(crate) struct ControllerMenu {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// **Whether Remove has been pressed once.** The confirm is a second press on
    /// the same row rather than a dialog, which is the shape the controllers page
    /// already uses; see `Confirm`.
    confirming: bool,
}

impl Component for ControllerMenu {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) = link
            .context::<Global>(link.callback(Msg::SetGlobal))
            .expect("missing global");

        let (l10n, _l10n_handle) = link
            .context::<L10n>(link.callback(Msg::SetL10n))
            .expect("missing l10n");

        let (open_windows, _open_windows_handle) = link
            .context::<OpenWindows>(link.callback(Msg::SetOpenWindows))
            .expect("missing open windows");

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            confirming: false,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let id = ctx.props().controller;

        match msg {
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            // The routing matrix, aimed at the one port and narrowed to the
            // devices: the press means "what feeds this", not "show me routing".
            Msg::Wire(port, direction) => {
                self.open_windows.show_routing(RoutingFilter::wiring(
                    match direction {
                        api::Direction::Input => RoutingAxis::To,
                        api::Direction::Output => RoutingAxis::From,
                    },
                    RoutingEnd::port(port),
                    RoutingKind::Control(direction),
                    &[RoutingKind::Devices],
                    Some(RoutingSignal::Midi),
                ));

                ctx.props().on_close.emit(());
                false
            }
            // Narrowed *and* opened, which is the whole of the press: a window
            // opened on everything would leave the reader doing the narrowing
            // the press was for.
            Msg::Mappings => {
                self.global.set_midi_filter(Some(id));
                self.open_windows.show(WindowKind::Midi);
                ctx.props().on_close.emit(());
                false
            }
            Msg::Configure => {
                self.open_windows.edit(ConfigTarget::Controller(id));
                ctx.props().on_close.emit(());
                false
            }
            Msg::Feedback(feedback) => {
                controllers::set_feedback(&self.global, id, feedback);
                ctx.props().on_close.emit(());
                false
            }
            Msg::Share(advertise) => {
                controllers::edit(&self.global, id, |held| {
                    if held.advertise == advertise {
                        return false;
                    }

                    held.advertise = advertise;
                    true
                });

                ctx.props().on_close.emit(());
                false
            }
            Msg::ArmRemove(armed) => {
                self.confirming = armed;
                true
            }
            Msg::Remove => {
                controllers::remove(&self.global, id);
                ctx.props().on_close.emit(());
                false
            }
            Msg::Close => {
                ctx.props().on_close.emit(());
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let id = ctx.props().controller;

        let Some(held) = controllers::held(&self.global, id) else {
            return Html::default();
        };

        let name = controllers::label(id, &held);

        // How many mappings the removal would leave naming nothing, which is
        // what the confirm is for.
        let mappings = crate::components::midi_mappings::mappings(&self.global)
            .into_iter()
            .filter(|(_, mapping)| mapping.controller == id)
            .count();

        let row =
            |test: &'static str, icon: &'static str, label: String, on: Callback<MouseEvent>| {
                html! {
                    <button type="button" class="menu-item" data-test={test} onclick={on}>
                        <span class={classes!("icon", icon)} aria-hidden="true" />
                        <span>{label}</span>
                    </button>
                }
            };

        html! {
            <ContextMenu
                icon="signal"
                prompt={name}
                at={ctx.props().at}
                on_close={link.callback(|()| Msg::Close)}
            >
                <menu-group>
                    if let Some(port) = controllers::side(&held, api::Direction::Input) {
                        {row(
                            "controller-menu-wire-in",
                            "arrow-right-end-on-rectangle",
                            self.l10n.text("controllers-set-control-device").to_string(),
                            link.callback(move |_: MouseEvent| {
                                Msg::Wire(port, api::Direction::Input)
                            }),
                        )}
                    }

                    if let Some(port) = controllers::side(&held, api::Direction::Output) {
                        {row(
                            "controller-menu-wire-out",
                            "arrow-right-start-on-rectangle",
                            self.l10n.text("controllers-set-feedback-device").to_string(),
                            link.callback(move |_: MouseEvent| {
                                Msg::Wire(port, api::Direction::Output)
                            }),
                        )}
                    }
                </menu-group>

                <menu-group>
                    {row(
                        "controller-menu-mappings",
                        "link",
                        self.l10n.text("controller-menu-mappings").to_string(),
                        link.callback(|_: MouseEvent| Msg::Mappings),
                    )}
                    {row(
                        "controller-menu-config",
                        "cog-6-tooth",
                        self.l10n.text("controller-menu-config").to_string(),
                        link.callback(|_: MouseEvent| Msg::Configure),
                    )}
                </menu-group>

                <menu-group>
                    <button
                        type="button"
                        class={classes!("menu-item", held.feedback.then_some("active"))}
                        data-test="controller-menu-feedback"
                        aria-pressed={held.feedback.to_string()}
                        onclick={link.callback({
                            let feedback = held.feedback;
                            move |_: MouseEvent| Msg::Feedback(!feedback)
                        })}
                    >
                        <span class="icon arrow-uturn-left" aria-hidden="true" />
                        <span>{self.l10n.text("controller-menu-feedback")}</span>
                    </button>
                    <button
                        type="button"
                        class={classes!("menu-item", held.advertise.then_some("active"))}
                        data-test="controller-menu-share"
                        aria-pressed={held.advertise.to_string()}
                        onclick={link.callback({
                            let advertise = held.advertise;
                            move |_: MouseEvent| Msg::Share(!advertise)
                        })}
                    >
                        <span class="icon globe-alt" aria-hidden="true" />
                        <span>{self.l10n.text("controller-menu-share")}</span>
                    </button>
                </menu-group>

                // **Remove, and what it costs said before it happens.** The
                // second press is the confirm; see the module header for why it
                // is offered from windows where the row will not disappear.
                <menu-group>
                    if self.confirming {
                        <menu-note>{self.l10n.msg(
                            "controllers-remove-cost",
                            &args([("mappings", mappings.to_string())]),
                        )}</menu-note>
                        {row(
                            "controller-menu-remove-confirm",
                            "trash",
                            self.l10n.text("controllers-remove-prompt").to_string(),
                            link.callback(|_: MouseEvent| Msg::Remove),
                        )}
                    } else {
                        {row(
                            "controller-menu-remove",
                            "trash",
                            self.l10n.text("controller-menu-remove").to_string(),
                            link.callback(|_: MouseEvent| Msg::ArmRemove(true)),
                        )}
                    }
                </menu-group>
            </ContextMenu>
        }
    }
}
