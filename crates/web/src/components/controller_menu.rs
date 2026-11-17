//! **Where a controller goes, wherever it is named.**
//!
//! This opens wherever a controller is drawn, and every row is somewhere to go,
//! never something to change. Each row wears the icon of the window it lands in,
//! so the menu and the window agree.
//!
//! The last two rows are a controller's own ports, and are the only way to what
//! either of them has stored: a controller's ports are kept out of the mixer, so
//! neither has a strip, and a strip's menu is where every other port's stored
//! settings are reached from.
//!
//! The controller's own stored row stands with the rows above that separator,
//! not with those two. It is there whether or not the controller has any ports,
//! and it is about the menu's subject rather than about something the subject
//! is reached through -- which is also what keeps its words apart from theirs.

use api::Direction;
use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{ConfigTarget, controllers};
use crate::ctx::link_ctx;
use crate::l10n::Phrases;
use crate::state::{Change, Listener};
use crate::ui::{ContextMenu, MenuItem, OpenWindows, WindowKind};

pub(crate) enum Msg {
    PortsChanged,
    Controllers,
    Configure,
    Mappings,
    Traffic,
    Raw(api::RawTarget),
    Close,
    SetGlobal(Global),
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) controller: api::ControllerId,
    pub(crate) at: (f64, f64),
    pub(crate) on_close: Callback<()>,
}

pub(crate) struct ControllerMenu {
    _ports: Listener<Change<api::PortId>>,
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
}

impl Component for ControllerMenu {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) =
            link_ctx::<Self, Global>(link, link.callback(Msg::SetGlobal));

        let _ports = global.on_ports(link.callback(|_| Msg::PortsChanged));

        let (l10n, _l10n_handle) = link_ctx::<Self, Phrases>(link, link.callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx::<Self, OpenWindows>(link, link.callback(Msg::SetOpenWindows));

        Self {
            _ports,
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let id = ctx.props().controller;

        match msg {
            Msg::PortsChanged => true,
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
            Msg::Controllers => {
                self.open_windows.show(WindowKind::Controllers(Some(id)));
                ctx.props().on_close.emit(());
                false
            }
            Msg::Configure => {
                self.open_windows.edit(ConfigTarget::Controller(id));
                ctx.props().on_close.emit(());
                false
            }
            Msg::Mappings => {
                self.open_windows.show(WindowKind::Midi(Some(id)));
                ctx.props().on_close.emit(());
                false
            }
            Msg::Traffic => {
                self.open_windows.show(WindowKind::MidiMonitor(Some(
                    api::MidiSubject::Controller { id },
                )));

                ctx.props().on_close.emit(());
                false
            }
            Msg::Raw(target) => {
                self.open_windows.show(WindowKind::Raw(target));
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

        let row = |test: &'static str,
                   icon: &'static str,
                   label: &'static str,
                   on: Callback<MouseEvent>| {
            html! {
                <MenuItem {test} onclick={on}>
                    <icon name={icon} class={class::MENU_GLYPH} aria-hidden="true" />
                    <span>{self.l10n.text(label)}</span>
                </MenuItem>
            }
        };

        let stored = |test: &'static str, target: api::RawTarget| {
            row(
                test,
                WindowKind::Raw(target).icon(),
                test,
                link.callback(move |_: MouseEvent| Msg::Raw(target)),
            )
        };

        let raw = |direction: Direction, key: &'static str| {
            let port = controllers::side(&self.global, id, direction)?;
            Some(stored(key, api::RawTarget::Port { id: port }))
        };

        let control = raw(Direction::Input, "controller-menu-raw-control");
        let feedback = raw(Direction::Output, "controller-menu-raw-feedback");
        let ports = control.is_some() || feedback.is_some();

        html! {
            <ContextMenu
                icon={WindowKind::Controllers(None).icon()}
                prompt={controllers::label(id, &held)}
                at={ctx.props().at}
                on_close={link.callback(|()| Msg::Close)}
            >
                <menu-group>
                    {row(
                        "controller-menu-config",
                        "cog-6-tooth",
                        "controller-menu-config",
                        link.callback(|_: MouseEvent| Msg::Configure),
                    )}
                    {row(
                        "controller-menu-controllers",
                        WindowKind::Controllers(None).icon(),
                        "controller-menu-controllers",
                        link.callback(|_: MouseEvent| Msg::Controllers),
                    )}
                    {row(
                        "controller-menu-mappings",
                        WindowKind::Midi(None).icon(),
                        "controller-menu-mappings",
                        link.callback(|_: MouseEvent| Msg::Mappings),
                    )}
                    {row(
                        "controller-menu-traffic",
                        WindowKind::MidiMonitor(None).icon(),
                        "controller-menu-traffic",
                        link.callback(|_: MouseEvent| Msg::Traffic),
                    )}
                    {stored(
                        "controller-menu-raw",
                        api::RawTarget::Controller { id },
                    )}
                </menu-group>
                if ports {
                    <separator />

                    <menu-group>
                        {control}
                        {feedback}
                    </menu-group>
                }
            </ContextMenu>
        }
    }
}
