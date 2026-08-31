//! **Where a controller goes, wherever it is named.**
//!
//! Four ways in and nothing else: this opens wherever a controller is drawn,
//! and every row is somewhere to go, never something to change. Each row wears
//! the icon of the window it lands in, so the menu and the window agree.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::components::{ConfigTarget, controllers};
use crate::l10n::L10n;
use crate::ui::{ContextMenu, OpenWindows, WindowKind};

pub(crate) enum Msg {
    Controllers,
    Configure,
    Mappings,
    Traffic,
    Close,
    SetGlobal(Global),
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) controller: api::ControllerId,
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
                <button type="button" class="menu-item" data-test={test} onclick={on}>
                    <span class={classes!("icon", icon)} aria-hidden="true" />
                    <span>{self.l10n.text(label)}</span>
                </button>
            }
        };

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
                </menu-group>
            </ContextMenu>
        }
    }
}
