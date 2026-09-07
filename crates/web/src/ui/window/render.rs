//! What the workspace draws: a window and its tab strip, the titlebar's own
//! controls, and the words a window wears. Split out of `mod.rs` as B2's second
//! pass, which is the half that actually shrinks the file.

use super::{
    Aim, AttrValue, Callback, Config, ConfigTarget, Confirm, Context, ContextMenu, Controllers,
    DockTarget, DragFrom, Dsp, Feeding, Flow, Group, Html, InlineToggle, Inspector, Keyboard,
    KeyboardEvent, Logs, MIDDLE_BUTTON, MenuItem, MidiMappingConfig, MidiMappings, MidiMonitor,
    Mix, MixSettings, MouseEvent, Msg, Plugins, Press, Raw, Rc, ResizeEdges, Routing, RoutingAxis,
    RoutingFilter, Rta, Rules, SECONDARY_BUTTON, SessionConfig, SessionId, Settings, StripKey,
    Surface, SurfaceSettings, Tracks, Window, WindowKind, WindowManager, Wired, args, classes,
    controllers, html, nodes,
};

impl WindowManager {
    /// The window's own menu, put up by a right-click on its titlebar or on a
    /// tab naming it.
    pub(super) fn window_menu(&self, ctx: &Context<Self>) -> Option<Html> {
        let Some((id, at)) = self.window_menu else {
            return None;
        };

        let Some(kind) = self.kind(id) else {
            return None;
        };

        let link = ctx.link();
        let ui = self.ui(id);

        let row =
            |test: &'static str, icon: &'static str, label: AttrValue, msg: fn(Aim) -> Msg| {
                let aim = Aim { id, kind };

                let onclick =
                    link.batch_callback(move |_: MouseEvent| vec![msg(aim), Msg::HideWindowMenu]);

                html! {
                    <MenuItem {test} {onclick}>
                        <icon name={icon} class="menu-glyph" aria-hidden="true" />
                        <span>{label}</span>
                    </MenuItem>
                }
            };

        let maximize = row(
            "window-menu-maximize",
            if ui.maximized {
                "arrows-pointing-in"
            } else {
                "arrows-pointing-out"
            },
            self.l10n.text(if ui.maximized {
                "window-restore"
            } else {
                "window-maximize"
            }),
            |aim| Msg::ToggleMaximize(aim.id),
        );

        let float = row(
            "window-menu-float",
            if ui.floating {
                "arrow-up-right"
            } else {
                "arrow-down-left"
            },
            self.l10n.text(if ui.floating {
                "window-dock"
            } else {
                "window-float"
            }),
            |aim| Msg::ToggleFloat(aim.id),
        );

        let restore = self.misplaced(kind, &ui).then(|| {
            row(
                "window-menu-restore",
                "arrow-uturn-left",
                self.l10n.text("window-restore-layout"),
                |aim| Msg::RestoreLayout(aim.id),
            )
        });

        let others = (self.group_members(Group::of(id, &ui)).len() > 1).then(|| {
            row(
                "window-menu-close-others",
                "x-mark",
                self.l10n.text("window-close-others"),
                |aim| Msg::CloseOthers(aim.id),
            )
        });

        let close = kind.closable().then(|| {
            row(
                "window-menu-close",
                "x-mark",
                self.l10n.text("window-close"),
                |aim| Msg::Close(aim.kind),
            )
        });

        Some(html! {
            <ContextMenu
                key="context-menu"
                icon={kind.icon()}
                prompt={self.window_title(kind)}
                at={at}
                on_close={link.callback(|()| Msg::HideWindowMenu)}
            >
                <menu-group>
                    {maximize}
                    {float}
                    {restore}
                </menu-group>
                <separator />
                <menu-group>
                    {others}
                    {close}
                </menu-group>
            </ContextMenu>
        })
    }

    /// Render one window (docked or floating) with its chrome and body.
    pub(super) fn render_window(
        &self,
        ctx: &Context<Self>,
        id: api::WindowId,
        window: &Window,
        tabs: Option<Html>,
        share: Option<f64>,
    ) -> Html {
        let link = ctx.link();
        let Window { kind, ui, .. } = window;
        let (kind, ui) = (*kind, ui.clone());

        let on_toggle_float = link.callback(move |_| Msg::ToggleFloat(id));
        let on_focus = link.callback(move |_: MouseEvent| Msg::Focus(id));
        let on_maximize = link.callback(move |_| Msg::ToggleMaximize(id));
        let on_restore = link.callback(move |_| Msg::RestoreLayout(id));
        let on_close = link.callback(move |_| Msg::Close(kind));
        let on_release = link.callback(|_: MouseEvent| Msg::DragEnd(true));

        let on_drag_start = link.callback(move |e: MouseEvent| {
            if e.button() == MIDDLE_BUTTON {
                e.prevent_default();
                return Msg::Nothing;
            }

            if e.button() == SECONDARY_BUTTON {
                return Msg::Nothing;
            }

            if e.detail() >= 2 {
                e.prevent_default();
                return Msg::ToggleMaximize(id);
            }

            Msg::DragStart(id, DragFrom::Titlebar, e)
        });

        let on_aux_close = link.batch_callback(move |e: MouseEvent| {
            (e.button() == MIDDLE_BUTTON && kind.closable()).then(|| {
                e.prevent_default();
                Msg::Close(kind)
            })
        });

        let body = match kind {
            WindowKind::Mix(view) => html! {
                <Mix
                    {view}
                    ready={ctx.props().ready}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            WindowKind::Surface(surface) => html! {
                <Surface id={surface} disabled={!ctx.props().ready} />
            },
            WindowKind::MixSettings(view) => html! {
                <MixSettings {view} />
            },
            WindowKind::SurfaceSettings(surface) => html! {
                <SurfaceSettings id={surface} />
            },
            WindowKind::Routing(filter) => html! {
                <Routing
                    ready={ctx.props().ready}
                    filter_from={filter.from}
                    filter_to={filter.to}
                    filter_effect={filter.effect}
                    kinds={ui.routing_kinds}
                    onkinds={link.callback(move |kinds| Msg::SetRoutingKinds(id, kinds))}
                    open={Rc::new(ui.routing_open.clone())}
                    onopen={self.window_routing_open(ctx, id)}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                />
            },
            WindowKind::Tracks => html! {
                <Tracks ready={ctx.props().ready} />
            },
            WindowKind::Rta => html! {
                <Rta
                    floating={ui.floating}
                    attack={Some(ui.rta_attack)}
                    release={Some(ui.rta_release)}
                    onattack={self.on_rta_attack.clone()}
                    onrelease={self.on_rta_release.clone()}
                    hidden={ui.rta_hidden.clone()}
                    onfilter={self.on_rta_filter.clone()}
                    mode={Some(ui.rta_view)}
                    onview={self.on_rta_view.clone()}
                    split={ui.rta_split}
                    onsplit={self.on_rta_split.clone()}
                />
            },
            WindowKind::Settings => html! {
                <Settings
                    tab={ui.settings_tab}
                    device={ui.settings_device.clone()}
                    meters={ctx.props().meters}
                    analyzer={ctx.props().analyzer}
                    graph={ctx.props().graph}
                    solo={ctx.props().solo}
                    server={ctx.props().server.clone()}
                    tracks={ctx.props().tracks.clone()}
                    theme={ctx.props().theme}
                    toolbar={ctx.props().toolbar.clone()}
                    ontab={self.on_settings_tab.clone()}
                    onresetlayout={self.on_reset_layout.clone()}
                />
            },
            WindowKind::Plugin(host, plugin) => {
                let section = ui.section;
                let onsection = self.plugin_section(ctx, WindowKind::Plugin(host, plugin));
                html! {
                    <Plugins {host} focus={plugin} {section} {onsection} />
                }
            }
            WindowKind::Config => match self.config_aim() {
                Some(target) => {
                    html! { <Config {target} /> }
                }
                None => html! {
                    <p class="config-empty">{self.l10n.text("config-empty")}</p>
                },
            },
            WindowKind::Dsp => html! {
                <Dsp view={ui.dsp_view} onview={self.on_dsp_view.clone()} />
            },
            WindowKind::Logs => html! { <Logs /> },
            WindowKind::Keyboard => html! { <Keyboard /> },
            WindowKind::Midi(only) => html! { <MidiMappings {only} /> },
            WindowKind::MidiMapping(id) => html! { <MidiMappingConfig {id} /> },
            WindowKind::MidiMonitor(only) => html! { <MidiMonitor {only} /> },
            WindowKind::Controllers(only) => html! { <Controllers {only} /> },
            WindowKind::Rules(rules) => html! { <Rules filter={rules} /> },
            WindowKind::Raw(target) => html! { <Raw {target} /> },
            WindowKind::Inspector => {
                let toggled = Rc::new(ui.toggled.clone());
                let ontoggle = self.window_toggled(ctx, id);

                html! {
                    <Inspector
                        aim={self.open_windows.inspecting()}
                        {toggled}
                        {ontoggle}
                    />
                }
            }
            WindowKind::Session => match self.session_aim() {
                Some(session_id) => html! { <SessionConfig {session_id} /> },
                None => html! {
                    <p class="config-empty">{self.l10n.text("session-empty")}</p>
                },
            },
        };

        let resize_handles = ui.floating.then(|| {
            ResizeEdges::ALL
                .into_iter()
                .map(|(edge, edges)| {
                    let onmousedown =
                        link.callback(move |e: MouseEvent| Msg::ResizeStart(id, edges, e));

                    html! {
                        <div
                            class={classes!("window-resize-handle", format!("window-resize-{edge}"))}
                            {onmousedown}
                        />
                    }
                })
                .collect::<Html>()
        });

        let dragging = self.drag.is_some_and(|drag| drag.id == id && drag.moved);

        let title = tabs.is_none().then(|| {
            html! {
                <row class="window-title-lone center">
                    {self.window_icon(kind)}
                    <span class="window-title-text">{self.window_title(kind)}</span>
                </row>
            }
        });

        let joining = matches!(
            self.dock_target,
            Some(DockTarget::Tab { group, .. }) if group == Group::of(id, &ui)
        );

        let (class, style) = if ui.maximized {
            (
                classes!(
                    "window",
                    "gap-none",
                    "window-maximized",
                    dragging.then_some("window-dragging"),
                ),
                None,
            )
        } else if ui.floating {
            (
                classes!(
                    "window",
                    "gap-none",
                    "window-floating",
                    dragging.then_some("window-dragging"),
                ),
                Some(format!(
                    "left: {}px; top: {}px; width: {}px; height: {}px; z-index: {};",
                    ui.x,
                    ui.y,
                    ui.width,
                    ui.height,
                    600 + ui.z.min(399)
                )),
            )
        } else {
            (
                classes!("window", "gap-none", dragging.then_some("window-dragging")),
                share.map(|share| format!("flex: 0 0 {share}%; min-height: 0;")),
            )
        };

        let toggle_icon = if ui.floating {
            "arrow-up-right"
        } else {
            "arrow-down-left"
        };
        let toggle_title = self.l10n.text(if ui.floating {
            "window-dock"
        } else {
            "window-float"
        });

        let close = kind.closable().then(|| {
            html! {
                <span
                    class="window-btn"
                    title={self.l10n.text("window-close")}
                    data-test="window-close"
                    onclick={on_close}
                >
                    <icon name="x-mark" />
                </span>
            }
        });

        let restore = self.misplaced(kind, &ui).then(|| {
            html! {
                <span
                    class="window-btn"
                    title={self.l10n.text("window-restore-layout")}
                    data-test="restore-layout"
                    onclick={on_restore}
                >
                    <icon name="arrow-uturn-left" />
                </span>
            }
        });

        html! {
            <column
                key={id.get()}
                data-window={self.window_key(kind)}
                {class}
                style={style}
                ref={self.window_ref(id)}
            >
                <column class="window-panel gap-none" onmousedown={on_focus}>
                    <row
                        class={classes!(
                            "window-title",
                            "center",
                            "gap-sm",
                            joining.then_some("window-joining"),
                        )}
                        ref={self.title_ref(id)}
                        onmousedown={on_drag_start}
                        onauxclick={on_aux_close}
                        oncontextmenu={link.callback(move |e: MouseEvent| {
                            Msg::ShowWindowMenu(id, e)
                        })}
                        onmouseup={on_release}
                    >
                        {title}

                        {tabs}

                        <span
                            class="actions window-actions"
                            onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
                            onauxclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
                        >
                            {self.window_tools(ctx, kind)}
                            {restore}
                            <InlineToggle
                                class="window-btn"
                                pressed={ui.floating}
                                test="window-float"
                                title={toggle_title}
                                onclick={on_toggle_float}
                            >
                                <icon name={toggle_icon} />
                            </InlineToggle>
                            <InlineToggle
                                class={classes!("window-btn", ui.maximized.then_some("active"))}
                                pressed={ui.maximized}
                                test="window-maximize"
                                title={self.l10n.text(if ui.maximized {
                                    "window-restore"
                                } else {
                                    "window-maximize"
                                })}
                                onclick={on_maximize}
                            >
                                <icon
                                    name={if ui.maximized { "arrows-pointing-in" } else { "arrows-pointing-out" }}
                                />
                            </InlineToggle>
                            {close}
                        </span>
                    </row>
                    <div class="window-body">{body}</div>
                    {resize_handles}
                </column>
            </column>
        }
    }

    /// What a window is called in its titlebar and on its tab.
    pub(super) fn window_icon(&self, kind: WindowKind) -> Html {
        let style = match kind {
            WindowKind::Surface(id) => {
                api::Style::new(api::Color::EMPTY, self.surfaces.color_of(id))
                    .icon_style()
                    .to_string()
            }
            WindowKind::Mix(view) if self.view.feeding(view).is_none() => {
                api::Style::new(api::Color::EMPTY, self.view.color_of(view))
                    .icon_style()
                    .to_string()
            }
            _ => String::new(),
        };

        html! {
            <icon
                name={kind.icon()} class="window-glyph"
                {style}
                aria-hidden="true" />
        }
    }

    pub(super) fn window_title(&self, id: WindowKind) -> AttrValue {
        if let WindowKind::Surface(surface) = id {
            return self.surfaces.name_of(surface, &self.l10n);
        }

        if let WindowKind::SurfaceSettings(surface) = id {
            let name = self.surfaces.name_of(surface, &self.l10n);

            return AttrValue::from(self.l10n.msg(
                "window-surface-settings-target",
                &args([("name", name.as_str())]),
            ));
        }

        if let WindowKind::Mix(view) = id {
            if let Some(feeding) = self.view.feeding(view) {
                let named = match feeding {
                    Feeding::Dca(dca_id) => {
                        let dcas = self.global.dcas().borrow();
                        dcas.get(&dca_id)
                            .map(|dca| (dca.name.clone(), "window-mix-connect"))
                    }
                    Feeding::Routes(strip, flow) => {
                        let name = match strip {
                            StripKey::Port(_, id) => {
                                let ports = self.global.ports().borrow();
                                ports.get(&id).map(|port| port.name.clone())
                            }
                            StripKey::Bus(id) => {
                                let buses = self.global.buses().borrow();
                                buses.get(&id).map(|bus| bus.name.clone())
                            }
                            StripKey::Dca(_) => None,
                        };

                        name.map(|name| {
                            (
                                name,
                                match flow {
                                    Flow::Receives => "window-mix-receives",
                                    Flow::Sends => "window-mix-sends",
                                },
                            )
                        })
                    }
                };

                if let Some((name, message)) = named {
                    return AttrValue::from(
                        self.l10n.msg(message, &args([("name", name.as_str())])),
                    );
                }
            }

            return self.view.name_of(view, &self.l10n);
        }

        if let WindowKind::MixSettings(view) = id {
            let name = self.view.name_of(view, &self.l10n);

            return AttrValue::from(self.l10n.msg(
                "window-mix-settings-target",
                &args([("name", name.as_str())]),
            ));
        }

        if let WindowKind::Session = id {
            let Some(name) = self.session_aim().and_then(|id| self.session_name(id)) else {
                return self.l10n.text("window-session");
            };

            return AttrValue::from(
                self.l10n
                    .msg("window-session-target", &args([("name", name.as_str())])),
            );
        }

        let WindowKind::Config = id else {
            return id.title(&self.global, &self.l10n);
        };

        let Some(name) = self
            .config_aim()
            .and_then(|target| self.config_name(target))
        else {
            return self.l10n.text("window-config");
        };

        AttrValue::from(
            self.l10n
                .msg("window-config-target", &args([("name", name.as_str())])),
        )
    }

    /// What the strip the edit window is aimed at is called.
    fn config_name(&self, target: ConfigTarget) -> Option<String> {
        match target {
            ConfigTarget::Port(port_id) => {
                Some(self.global.ports().borrow().get(&port_id)?.name.clone())
            }
            ConfigTarget::BusInput(bus_id, port_id) => {
                let from = self.global.ports().borrow().get(&port_id)?.name.clone();
                let to = self.global.buses().borrow().get(&bus_id)?.name.clone();

                Some(self.l10n.msg(
                    "config-route-name",
                    &args([("from", from.as_str()), ("to", to.as_str())]),
                ))
            }
            ConfigTarget::Bus(bus_id) => {
                Some(self.global.buses().borrow().get(&bus_id)?.name.clone())
            }
            ConfigTarget::Dca(dca_id) => {
                Some(self.global.dcas().borrow().get(&dca_id)?.name.clone())
            }
            ConfigTarget::Controller(id) => {
                let held = controllers::held(&self.global, id)?;
                Some(controllers::label(id, &held))
            }
            ConfigTarget::Node(id) => {
                let held = nodes::held(&self.global, id)?;
                Some(held.label(&held.node).to_owned())
            }
        }
    }

    /// What a session is called, or the placeholder the picker gives an unnamed
    /// one: a session with no name is the common case right after making one,
    /// and a titlebar reading `Session · ` says less than nothing.
    fn session_name(&self, session_id: SessionId) -> Option<AttrValue> {
        let sessions = self.global.sessions().borrow();
        let session = sessions.get(&session_id)?;

        if session.name.is_empty() {
            return Some(self.l10n.text("session-unnamed"));
        }

        Some(AttrValue::from(session.name.clone()))
    }

    /// What the edit window's own buttons act on: the end whose wiring it can
    /// follow, what that end carries, and the noun to call it when asking
    /// whether to delete it.
    fn config_actions(&self, target: ConfigTarget) -> Option<(Wired, api::Carries, AttrValue)> {
        match target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();
                let port = ports.get(&port_id)?;

                Some((
                    Wired::Port(port.direction, port_id),
                    port.capabilities(),
                    self.l10n.text("config-noun-port"),
                ))
            }
            ConfigTarget::Bus(bus_id) => {
                let buses = self.global.buses().borrow();
                let bus = buses.get(&bus_id)?;

                Some((
                    Wired::Bus(bus_id),
                    bus.capabilities(),
                    self.l10n.text("config-noun-bus"),
                ))
            }
            ConfigTarget::BusInput(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..) => None,
        }
    }

    /// The button that opens the inspector, offered by both windows that draw
    /// graph objects without being able to say what those objects publish.
    fn inspector_button(&self, ctx: &Context<Self>) -> Html {
        html! {
            <span
                class="window-btn"
                title={self.l10n.text("window-inspector-open")}
                data-test="show-inspector"
                onclick={ctx.link().callback(|_: MouseEvent| {
                    Msg::Press(WindowKind::Inspector, Press::Show)
                })}
            >
                <icon name={WindowKind::Inspector.icon()} />
            </span>
        }
    }

    /// The button that opens what this window's subject has actually got stored.
    fn raw_button(&self, ctx: &Context<Self>, target: api::RawTarget) -> Html {
        let window = WindowKind::Raw(target);

        html! {
            <span
                class="window-btn"
                title={self.l10n.text("window-raw-open")}
                data-test="show-raw"
                onclick={ctx.link().callback(move |_: MouseEvent| Msg::Press(window, Press::Show))}
            >
                <icon name={window.icon()} />
            </span>
        }
    }

    /// The button that widens a filtered window back to all of what it shows.
    fn clear_filter(&self, ctx: &Context<Self>, id: WindowKind, whole: WindowKind) -> Html {
        html! {
            <span
                class="window-btn"
                title={self.l10n.text("window-clear-filter")}
                data-test="clear-filter"
                onclick={ctx.link().callback(move |_: MouseEvent| Msg::Retarget(id, whole))}
            >
                <icon name="backspace" />
            </span>
        }
    }

    fn window_tools(&self, ctx: &Context<Self>, id: WindowKind) -> Html {
        let link = ctx.link();

        if let WindowKind::Routing(_) = id {
            let clear = id
                .unfiltered()
                .map(|whole| self.clear_filter(ctx, id, whole));

            return html! {
                <>
                    {self.inspector_button(ctx)}
                    {clear}
                </>
            };
        }

        if let WindowKind::Rules(_) = id {
            let clear = id
                .unfiltered()
                .map(|whole| self.clear_filter(ctx, id, whole));

            return html! {
                <>
                    {self.inspector_button(ctx)}
                    {clear}
                </>
            };
        }

        if let WindowKind::Plugin(host, plugin) = id {
            let routes = WindowKind::Routing(RoutingFilter::effect(host, plugin));

            return html! {
                <>
                    <span
                        class="window-btn"
                        title={self.l10n.text("window-routing-open")}
                        data-test="show-routes"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Press(routes, Press::Show)
                        })}
                    >
                        <icon name={routes.icon()} />
                    </span>
                    {self.raw_button(ctx, api::RawTarget::Plugin { host, id: plugin })}
                </>
            };
        }

        if id == WindowKind::Settings {
            return self.raw_button(ctx, api::RawTarget::Global);
        }

        if id == WindowKind::Session && self.session_aim() == Some(ctx.props().session) {
            return self.raw_button(ctx, api::RawTarget::Session);
        }

        if let Some(whole) = id.unfiltered() {
            return self.clear_filter(ctx, id, whole);
        }

        if id == WindowKind::Config
            && let Some(target) = self.config_aim()
            && let Some((wired, signal, noun)) = self.config_actions(target)
        {
            let confirm = self.confirm_remove.then(|| {
                html! {
                    <Confirm
                        prompt={self.l10n.text("config-remove-prompt")}
                        cost={self.l10n.msg(
                            "config-remove-cascade",
                            &args([("noun", noun.as_str())]),
                        )}
                        action={self.l10n.text("config-remove")}
                        anchor={self.remove_anchor.clone()}
                        onconfirm={link.callback(|()| Msg::RemoveTarget)}
                        oncancel={link.callback(|()| Msg::ArmRemove(false))}
                        test="config-remove-confirm"
                    />
                }
            });

            let wiring = |axis: RoutingAxis, test, hint, icon| {
                let routes = wired.matrix(axis, signal);

                html! {
                    <span
                        class="window-btn"
                        title={self.l10n.msg(hint, &args([("noun", noun.as_str())]))}
                        data-test={test}
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Press(WindowKind::Routing(routes), Press::Show)
                        })}
                    >
                        <icon name={icon} />
                    </span>
                }
            };

            return html! {
                <>
                    {wiring(
                        RoutingAxis::To,
                        "config-routes-in",
                        "config-routes-in-hint",
                        "arrow-right-end-on-rectangle",
                    )}
                    {wiring(
                        RoutingAxis::From,
                        "config-routes-out",
                        "config-routes-out-hint",
                        "arrow-right-start-on-rectangle",
                    )}
                    <InlineToggle
                        node_ref={self.remove_anchor.clone()}
                        class={classes!("window-btn", self.confirm_remove.then_some("active"))}
                        pressed={self.confirm_remove}
                        title={self.l10n.msg(
                            "config-remove-hint",
                            &args([("noun", noun.as_str())]),
                        )}
                        test="config-remove"
                        onclick={link.callback(|_: MouseEvent| Msg::ArmRemove(true))}
                    >
                        <icon name="trash" />
                    </InlineToggle>
                    {confirm}
                </>
            };
        }

        if let WindowKind::Surface(surface) = id {
            let editing = self.surfaces.editing(surface);

            return html! {
                <>
                    <InlineToggle
                        class={classes!("window-btn", editing.then_some("active"))}
                        pressed={editing}
                        title={self.l10n.text(if editing {
                            "surface-editing-hint"
                        } else {
                            "surface-edit-hint"
                        })}
                        test="surface-edit"
                        onclick={
                            link.callback(move |_: MouseEvent| {
                                Msg::SetSurfaceEditing(surface, !editing)
                            })
                        }
                    >
                        <icon name="pencil-square" />
                    </InlineToggle>
                    <span
                        class="window-btn"
                        title={self.l10n.text("surface-settings-hint")}
                        data-test="surface-settings"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Press(WindowKind::SurfaceSettings(surface), Press::Show)
                        })}
                    >
                        <icon name="cog-6-tooth" />
                    </span>
                </>
            };
        }

        let WindowKind::Mix(view) = id else {
            return html!();
        };

        let editing = self.view.editing(view);

        html! {
            <>
                <InlineToggle
                    class={classes!("window-btn", editing.then_some("active"))}
                    pressed={editing}
                    title={self.l10n.text(if editing { "mix-editing-hint" } else { "mix-edit-hint" })}
                    test="mix-edit"
                    onclick={link.callback(move |_: MouseEvent| Msg::SetEditing(view, !editing))}
                >
                    <icon name="pencil-square" />
                </InlineToggle>
                <span
                    class="window-btn"
                    title={self.l10n.text("mix-settings-hint")}
                    data-test="mix-settings"
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::Press(WindowKind::MixSettings(view), Press::Show)
                    })}
                >
                    <icon name="cog-6-tooth" />
                </span>
            </>
        }
    }

    /// The row of tabs one box wears, when more than one window is taking turns
    /// in it.
    pub(super) fn render_tabs(
        &self,
        ctx: &Context<Self>,
        stack: &[api::WindowId],
        front: Option<api::WindowId>,
        dropping: Option<usize>,
    ) -> Option<Html> {
        if stack.len() < 2 && dropping.is_none() {
            return None;
        }

        let carried = self
            .drag
            .filter(|drag| drag.moved)
            .map(|drag| drag.id)
            .filter(|id| stack.contains(id));

        let mark = dropping.map(|slot| {
            let mut remaining = slot;

            for (index, id) in stack.iter().enumerate() {
                if carried == Some(*id) {
                    continue;
                }

                if remaining == 0 {
                    return index;
                }

                remaining -= 1;
            }

            stack.len()
        });

        let ghost = mark
            .and(self.drag)
            .and_then(|drag| self.kind(drag.id))
            .map(|kind| {
                html! {
                    <row key="tab-ghost" class="tab tab-ghost center" aria-hidden="true">
                        {self.window_icon(kind)}
                        <span class="tab-text">{self.window_title(kind)}</span>
                    </row>
                }
            });

        let mut tabs = Vec::with_capacity(stack.len() + 1);

        for (index, id) in stack.iter().copied().enumerate() {
            if mark == Some(index) {
                tabs.extend(ghost.clone());
            }

            if carried == Some(id) && mark.is_some() {
                continue;
            }

            let Some(kind) = self.kind(id) else {
                continue;
            };

            let onclick = ctx.link().callback(move |_: MouseEvent| Msg::Focus(id));

            let ondrag = ctx.link().callback(move |e: MouseEvent| {
                e.stop_propagation();

                if e.button() == MIDDLE_BUTTON {
                    e.prevent_default();
                    return Msg::Nothing;
                }

                if e.button() == SECONDARY_BUTTON {
                    return Msg::Nothing;
                }

                Msg::DragStart(id, DragFrom::Tab, e)
            });

            let onauxclick = ctx.link().batch_callback(move |e: MouseEvent| {
                e.stop_propagation();

                (e.button() == MIDDLE_BUTTON && kind.closable()).then(|| {
                    e.prevent_default();
                    Msg::Close(kind)
                })
            });

            let onrelease = ctx.link().callback(|_: MouseEvent| Msg::DragEnd(true));

            let onkeydown = ctx.link().batch_callback(move |e: KeyboardEvent| {
                matches!(e.key().as_str(), "Enter" | " ").then(|| {
                    e.prevent_default();
                    Msg::Focus(id)
                })
            });

            let close = kind.closable().then(|| {
                html! {
                    <button
                        type="button"
                        class="tab-close"
                        title={self.l10n.text("window-close")}
                        data-test="tab-close"
                        onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
                        onclick={ctx.link().callback(move |e: MouseEvent| {
                            e.stop_propagation();
                            Msg::Close(kind)
                        })}
                    >
                        <icon name="x-mark" aria-hidden="true" />
                    </button>
                }
            });

            tabs.push(html! {
                <row
                    key={id.get() as u128}
                    role="tab"
                    tabindex="0"
                    ref={self.tab_ref(id)}
                    class={classes!(
                        "tab",
                        "center",
                        (front == Some(id)).then_some("active"),
                        (carried == Some(id)).then_some("tab-dragging"),
                    )}
                    aria-selected={(front == Some(id)).to_string()}
                    data-tab={self.window_key(kind)}
                    title={self.window_title(kind)}
                    onmousedown={ondrag}
                    onmouseup={onrelease}
                    oncontextmenu={ctx.link().callback(move |e: MouseEvent| {
                        Msg::ShowWindowMenu(id, e)
                    })}
                    {onkeydown}
                    {onauxclick}
                    {onclick}
                >
                    {self.window_icon(kind)}
                    <span class="tab-text">{self.window_title(kind)}</span>
                    {close}
                </row>
            });
        }

        if mark == Some(stack.len()) {
            tabs.extend(ghost);
        }

        Some(html! {
            <row class="window-tabs center gap-sm" role="tablist">
                { for tabs }
            </row>
        })
    }
}
