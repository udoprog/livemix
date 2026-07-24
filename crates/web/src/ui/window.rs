//! A small window manager for the top-right of the app, modelled on the X32's
//! on-screen display area.
//!
//! [`WindowManager`] hosts a set of panels that live *docked* in a top-right
//! region and can be *popped out* into a floating, draggable window (and popped
//! back in). Which panels exist is derived from application state — currently
//! the single RTA (realtime analyzer) panel, shown whenever any channel has
//! analysis enabled — while each panel's docked/floating placement is view state
//! owned here.
//!
//! Dragging reuses the full-viewport "catcher" idiom already used by the context
//! and control-group menus: while a drag is in progress a transparent overlay
//! captures `mousemove`/`mouseup`, so no manual event-listener lifecycle is
//! needed.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use api::ChainHost;
use musli_web::web03::prelude::*;
use web_sys::{HtmlElement, MouseEvent};
use yew::prelude::*;

use crate::components::{Plugins, Rta};
use crate::error::{Error, ErrorSink, Message};
use crate::state::Global;

/// Identifies a managed window. Add a variant here (plus its presence rule and
/// content in [`WindowManager::view`]) to host another panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum WindowId {
    /// The realtime analyzer.
    Rta,
    /// The plugin chains of one host.
    Plugins(ChainHost),
}

/// Which plugin windows are open, and how to open one.
///
/// The analyzer's presence is derived from state — it is up whenever something
/// is being analyzed — but a plugin window is opened deliberately, so the set
/// has to live somewhere both the mixer and the window manager can see. It is
/// owned by the app and handed down as context, which is also what lets the
/// window's own close button reach it.
#[derive(Clone, PartialEq)]
pub(crate) struct PluginWindows {
    open: Rc<BTreeSet<ChainHost>>,
    toggle: Callback<ChainHost>,
}

impl PluginWindows {
    pub(crate) fn new(open: Rc<BTreeSet<ChainHost>>, toggle: Callback<ChainHost>) -> Self {
        Self { open, toggle }
    }

    /// Open the window for a host, or close it if it is already open.
    #[inline]
    pub(crate) fn toggle(&self, host: ChainHost) {
        self.toggle.emit(host);
    }

    #[inline]
    pub(crate) fn is_open(&self, host: ChainHost) -> bool {
        self.open.contains(&host)
    }

    #[inline]
    fn iter(&self) -> impl Iterator<Item = ChainHost> + '_ {
        self.open.iter().copied()
    }
}

impl WindowId {
    /// The title shown in the window's titlebar.
    fn title(self, global: &Global) -> String {
        match self {
            WindowId::Rta => "RTA".to_owned(),
            WindowId::Plugins(ChainHost::Port { id }) => {
                let ports = global.ports().borrow();
                let name = ports.get(&id).map(|p| p.name.as_str()).unwrap_or("?");
                format!("FX · {name}")
            }
            WindowId::Plugins(ChainHost::Bus { id }) => {
                let buses = global.buses().borrow();
                let name = buses.get(&id).map(|b| b.name.as_str()).unwrap_or("?");
                format!("FX · {name} master")
            }
        }
    }
}

/// Per-window view state: where the window currently lives.
#[derive(Debug, Clone, Copy)]
struct WinUi {
    /// Whether the window is popped out into a floating box (vs docked).
    floating: bool,
    /// The floating box's top-left in viewport pixels. Only meaningful while
    /// `floating`; seeded from the docked rect on pop-out.
    x: f64,
    y: f64,
}

impl Default for WinUi {
    fn default() -> Self {
        Self {
            floating: false,
            x: 96.0,
            y: 96.0,
        }
    }
}

/// An in-progress titlebar drag.
#[derive(Debug, Clone, Copy)]
struct Drag {
    id: WindowId,
    /// Pointer offset from the window's top-left when the drag began, so the
    /// window tracks the cursor without jumping.
    dx: f64,
    dy: f64,
}

pub(crate) enum Msg {
    SetWs(ws::Handle),
    SetGlobal(Global),
    SetPluginWindows(PluginWindows),
    /// Toggle a window between docked and floating.
    ToggleFloat(WindowId),
    /// Begin dragging a floating window from its titlebar.
    DragStart(WindowId, MouseEvent),
    /// Update the dragged window's position.
    DragMove(MouseEvent),
    /// Finish the current drag.
    DragEnd,
    /// Close a window. For the RTA this disables analysis on every target,
    /// which is what makes the (auto-shown) window go away.
    Close(WindowId),
    WebSocketError(ws::Error),
    /// A reply to a request we sent.
    OnResponse(Result<ws::RawPacket, ws::Error>),
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(err: ws::Error) -> Self {
        Msg::WebSocketError(err)
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct WindowManager {
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    global: Global,
    _global_handle: ContextHandle<Global>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    plugin_windows: PluginWindows,
    _plugin_windows_handle: ContextHandle<PluginWindows>,
    /// Placement state per window, created lazily on first interaction.
    windows: HashMap<WindowId, WinUi>,
    /// The current titlebar drag, if any.
    drag: Option<Drag>,
    /// The docked RTA element, measured to seed the floating position on
    /// pop-out.
    dock_ref: NodeRef,
    /// Retains the in-flight "disable analysis" requests issued on close so they
    /// are not cancelled before the server replies.
    close_reqs: Vec<ws::Request>,
}

impl WindowManager {
    /// Whether the RTA window should be present: true when any port or bus has
    /// analysis enabled.
    fn rta_active(&self) -> bool {
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();
        ports.values().any(|p| p.analyze) || buses.values().any(|b| b.analyze)
    }

    /// The placement for a window, or the default (docked) if untouched.
    fn ui(&self, id: WindowId) -> WinUi {
        self.windows.get(&id).copied().unwrap_or_default()
    }

    /// Render one window (docked or floating) with its chrome and body.
    fn render_window(&self, ctx: &Context<Self>, id: WindowId, ui: WinUi) -> Html {
        let link = ctx.link();

        let on_toggle_float = link.callback(move |_| Msg::ToggleFloat(id));
        let on_close = link.callback(move |_| Msg::Close(id));
        let on_drag_start = link.callback(move |e: MouseEvent| Msg::DragStart(id, e));

        let body = match id {
            WindowId::Rta => html! { <Rta /> },
            WindowId::Plugins(host) => html! { <Plugins {host} /> },
        };

        let (class, style, node_ref) = if ui.floating {
            (
                classes!("window", "window-floating"),
                Some(format!("left: {}px; top: {}px;", ui.x, ui.y)),
                NodeRef::default(),
            )
        } else {
            (classes!("window"), None, self.dock_ref.clone())
        };

        let toggle_glyph = if ui.floating { "\u{21f2}" } else { "\u{21f1}" };
        let toggle_title = if ui.floating { "Dock" } else { "Pop out" };

        html! {
            <div {class} style={style} ref={node_ref}>
                <div class="window-title" onmousedown={on_drag_start}>
                    <span class="window-title-text">{id.title(&self.global)}</span>
                    <span
                        class="window-actions"
                        onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
                    >
                        <span
                            class="window-btn"
                            title={toggle_title}
                            onclick={on_toggle_float}
                        >{toggle_glyph}</span>
                        <span class="window-btn" title="Close" onclick={on_close}>{"\u{2715}"}</span>
                    </span>
                </div>
                <div class="window-body">{body}</div>
            </div>
        }
    }

    /// Disable analysis on every currently-analyzed target.
    fn close_rta(&mut self, ctx: &Context<Self>) {
        self.close_reqs.clear();

        // Snapshot the ids first so the borrows are released before we send.
        let mut port_ids = Vec::new();
        let mut bus_ids = Vec::new();

        {
            let ports = self.global.ports().borrow();
            let buses = self.global.buses().borrow();

            port_ids.extend(ports.values().filter(|p| p.analyze).map(|p| p.id));
            bus_ids.extend(buses.values().filter(|b| b.analyze).map(|b| b.id));
        }

        for port_id in port_ids {
            let request = self
                .ws
                .request()
                .body(api::SetPortAnalyzeRequest {
                    port_id,
                    analyze: false,
                })
                .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                .send();
            self.close_reqs.push(request);
        }

        for bus_id in bus_ids {
            let request = self
                .ws
                .request()
                .body(api::SetBusAnalyzeRequest {
                    bus_id,
                    analyze: false,
                })
                .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                .send();
            self.close_reqs.push(request);
        }
    }
}

impl Component for WindowManager {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (ws, _ws_handle) = ctx
            .link()
            .context::<ws::Handle>(ctx.link().callback(Msg::SetWs))
            .expect("missing ws handle");

        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(ctx.link().callback(Msg::SetGlobal))
            .expect("missing global");
        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect("missing error sink");

        let (plugin_windows, _plugin_windows_handle) = ctx
            .link()
            .context::<PluginWindows>(ctx.link().callback(Msg::SetPluginWindows))
            .expect("missing plugin windows");

        Self {
            ws,
            _ws_handle,
            global,
            _global_handle,
            errors,
            _errors_handle,
            plugin_windows,
            _plugin_windows_handle,
            windows: HashMap::new(),
            drag: None,
            dock_ref: NodeRef::default(),
            close_reqs: Vec::new(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetWs(ws) => {
                self.ws = ws;
                false
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetPluginWindows(plugin_windows) => {
                self.plugin_windows = plugin_windows;
                true
            }
            Msg::ToggleFloat(id) => {
                let mut ui = self.ui(id);

                if !ui.floating {
                    // Popping out: seed the floating box at the docked rect so it
                    // appears in place before the user drags it.
                    if let Some(el) = self.dock_ref.cast::<HtmlElement>() {
                        let rect = el.get_bounding_client_rect();
                        ui.x = rect.left();
                        ui.y = rect.top();
                    }
                }

                ui.floating = !ui.floating;
                self.windows.insert(id, ui);
                true
            }
            Msg::DragStart(id, e) => {
                let ui = self.ui(id);

                // Only floating windows are draggable; a docked window has a
                // fixed slot.
                if !ui.floating {
                    return false;
                }

                e.prevent_default();

                self.drag = Some(Drag {
                    id,
                    dx: e.client_x() as f64 - ui.x,
                    dy: e.client_y() as f64 - ui.y,
                });

                true
            }
            Msg::DragMove(e) => {
                let Some(drag) = self.drag else {
                    return false;
                };

                let mut ui = self.ui(drag.id);
                ui.x = (e.client_x() as f64 - drag.dx).max(0.0);
                ui.y = (e.client_y() as f64 - drag.dy).max(0.0);
                self.windows.insert(drag.id, ui);
                true
            }
            Msg::DragEnd => {
                let was = self.drag.take();
                was.is_some()
            }
            Msg::Close(id) => {
                match id {
                    // The analyzer is up because something is being analyzed, so
                    // closing it means turning that off rather than hiding it.
                    WindowId::Rta => self.close_rta(ctx),
                    WindowId::Plugins(host) => self.plugin_windows.toggle(host),
                }
                false
            }
            Msg::WebSocketError(error) => {
                self.errors.emit(Error::from(error));
                false
            }
            Msg::OnResponse(response) => match self.try_update(Msg::OnResponse(response)) {
                Ok(()) => false,
                Err(error) => {
                    self.errors.emit(error);
                    false
                }
            },
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        // Determine which windows are present, then split by placement.
        let mut docked = Vec::new();
        let mut floating = Vec::new();

        let present = self
            .rta_active()
            .then_some(WindowId::Rta)
            .into_iter()
            .chain(self.plugin_windows.iter().map(WindowId::Plugins));

        for id in present {
            let ui = self.ui(id);
            let node = self.render_window(ctx, id, ui);

            if ui.floating {
                floating.push(node);
            } else {
                docked.push(node);
            }
        }

        let dragging = self.drag.is_some();

        let catcher = dragging.then(|| {
            html! {
                <div
                    class="window-drag-catcher"
                    onmousemove={ctx.link().callback(Msg::DragMove)}
                    onmouseup={ctx.link().callback(|_| Msg::DragEnd)}
                    onmouseleave={ctx.link().callback(|_| Msg::DragEnd)}
                />
            }
        });

        // Render the dock only when it holds something, so its grid column
        // collapses and the mixer reclaims the width when no panel is docked.
        let dock = (!docked.is_empty()).then(|| {
            html! {
                <div class="window-dock">
                    { for docked }
                </div>
            }
        });

        html! {
            <>
                { dock }
                { for floating }
                { catcher }
            </>
        }
    }
}

impl WindowManager {
    fn try_update(&self, msg: Msg) -> Result<(), Error> {
        let Msg::OnResponse(response) = msg else {
            unreachable!("only response messages are fallible")
        };
        let packet = response.map_err(|error| Error::new(Message::ClosingRta, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(Message::ClosingRta, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }
}
