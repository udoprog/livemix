//! What the workspace draws: a window and its tab strip, the titlebar's own
//! controls, and the words a window wears. Split out of `mod.rs` as B2's second
//! pass, which is the half that actually shrinks the file.

use super::{
    Aim, AttrValue, Callback, Config, ConfigTarget, Confirm, Context, ContextMenu, Controllers,
    DockTarget, DragFrom, Dsp, Feeding, Flow, Group, Html, InlineToggle, Inspector, Keyboard,
    KeyboardEvent, Library, Logs, MIDDLE_BUTTON, MenuItem, MidiMappingConfig, MidiMappings,
    MidiMonitor, Mix, MixSettings, MouseEvent, Msg, Plugins, Press, Raw, Rc, RelatedItem,
    RelatedToolbar, ResizeEdges, Routing, Rta, Rules, SECONDARY_BUTTON, SessionConfig, SessionId,
    Settings, StripKey, Surface, SurfaceSettings, Tracks, Window, WindowKind, WindowManager, args,
    classes, controllers, html, menu_key, nodes,
};

impl WindowManager {
    /// The window's own menu, put up by a right-click on its titlebar or on a
    /// tab naming it, or by the menu key pressed on either. It stands where
    /// the click landed, or under whatever held the focus for the key.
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

        let maximize = (!self.shown_narrowed(&ui)).then(|| {
            row(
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
            )
        });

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

        let close = row(
            "window-menu-close",
            "x-mark",
            self.l10n.text("window-close"),
            |aim| Msg::Close(aim.kind),
        );

        Some(html! {
            <ContextMenu
                key="context-menu"
                icon={kind.icon()}
                prompt={self.window_title(kind)}
                at={Some(at)}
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

    /// **The window's bar**: the one band under the titlebar carrying every
    /// menu that belongs to this window. The chrome draws the band and leaves
    /// a place in it at [`WindowManager::bar_host`] for a page to portal its
    /// menus into, so a page's menus stand in the window's chrome rather than
    /// in a second band inside the page.
    ///
    /// The chrome puts nothing of its own in the band: everything the window's
    /// own menu offers is a titlebar button or a right-click away. So a page
    /// that stands no menus leaves the band empty, and the stylesheet puts no
    /// empty strip up for it. That is decided by what the page actually
    /// portaled rather than by the window's kind, since a page's menus can come
    /// and go with what it is showing.
    ///
    /// The bar is drawn here, with the window's chrome, rather than by the
    /// window's page. A page is portaled into a host this function only leaves
    /// a place for, so chrome cannot reach into it; and a page that scrolls
    /// would carry its own bar away from the window the bar is about.
    ///
    /// That is why a page's menus come up to the band rather than the band
    /// going down into the page: the place left for them is a plain element
    /// out here that the chrome owns and never rebuilds, and what travels is
    /// only that element. Nothing of the page's state, its callbacks or the
    /// anchors its popovers hang from moves anywhere.
    ///
    /// Standing out here is also why the band is adjusted where it lands
    /// (`.window-panel > .related-toolbar`). The band's usual margin and
    /// padding are for one drawn inside a page: the margin holds the page's
    /// content off it, which out here would only open a seam onto the window's
    /// ground, and the padding is reached back out of the page's own by
    /// `--window-bleed`, which is not set out here and so falls to nothing. It
    /// is given the window body's own inset instead, which is where every
    /// page's content starts, so the first button lines up with the first
    /// square of whatever the page stands directly beneath it.
    ///
    /// That alignment holds only while no page pads itself on top of that
    /// inset, and a page that does cannot be followed from out here: the band
    /// is the body's sibling, so a `--window-bleed` a page raises for itself
    /// inherits downwards into the page and never reaches the band.
    ///
    /// So the claim is checked rather than only made. `chrome::edges` in the
    /// end-to-end suite reads both insets off a frame of every window in its
    /// tour and fails with the two figures side by side when they part, which
    /// is how a page rule that moves its own content inline is heard about now
    /// rather than by somebody reading a screenshot.
    fn window_bar(&self, id: api::WindowId) -> Html {
        html! {
            <RelatedToolbar
                label={self.l10n.text("window-bar-label")}
                slot={Html::VRef(self.bar_host(id).into())}
                items={Vec::new()}
            />
        }
    }

    /// A window's actual, stateful content: the same match on `kind` that
    /// used to sit inline in [`WindowManager::render_window`], pulled out so
    /// [`WindowManager::window_portals`] can render it into a stable list
    /// instead of into whichever shell happens to hold the window this
    /// render. The shell is rebuilt freely across docked/floating/maximized;
    /// this is the part that must not be.
    pub(super) fn window_body(
        &self,
        ctx: &Context<Self>,
        id: api::WindowId,
        window: &Window,
    ) -> Html {
        let link = ctx.link();
        let Window { kind, ui, .. } = window;
        let (kind, ui) = (*kind, ui.clone());

        match kind {
            WindowKind::Mix(view) => html! {
                <Mix
                    {view}
                    menus={self.page_menus(id)}
                    ready={ctx.props().ready}
                    onwebsocketerror={ctx.props().onwebsocketerror.clone()}
                    onsettings={link.callback(move |()| {
                        Msg::Press(WindowKind::MixSettings(view), Press::Show)
                    })}
                />
            },
            WindowKind::Surface(surface) => html! {
                <Surface
                    id={surface}
                    menus={self.page_menus(id)}
                    disabled={!ctx.props().ready}
                    onsettings={link.callback(move |()| {
                        Msg::Press(WindowKind::SurfaceSettings(surface), Press::Show)
                    })}
                />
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
                    tools={self.inspecting_tools(ctx, kind)}
                    menus={self.page_menus(id)}
                />
            },
            WindowKind::Tracks => html! {
                <Tracks menus={self.page_menus(id)} ready={ctx.props().ready} />
            },
            WindowKind::Rta => html! {
                <Rta
                    menus={self.page_menus(id)}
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
                    menus={self.page_menus(id)}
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
                    let (remove, confirm) = self.config_remove(ctx, target);
                    html! {
                        <Config {target} {remove} {confirm} menus={self.page_menus(id)} />
                    }
                }
                None => html! {
                    <p class="config-empty">{self.l10n.text("config-empty")}</p>
                },
            },
            WindowKind::Dsp => html! {
                <Dsp view={ui.dsp_view} onview={self.on_dsp_view.clone()} />
            },
            WindowKind::Logs => html! { <Logs jump={self.open_windows.log_jump_of()} /> },
            WindowKind::Keyboard => html! { <Keyboard /> },
            WindowKind::Player => self.player_body(ctx),
            WindowKind::Library => html! { <Library menus={self.page_menus(id)} /> },
            WindowKind::Midi(only) => html! { <MidiMappings {only} /> },
            WindowKind::MidiMapping(mapping) => html! {
                <MidiMappingConfig id={mapping} menus={self.page_menus(id)} />
            },
            WindowKind::MidiMonitor(only) => html! {
                <MidiMonitor {only} menus={self.page_menus(id)} />
            },
            WindowKind::Controllers(only) => html! { <Controllers {only} /> },
            WindowKind::Rules(rules) => html! {
                <Rules
                    filter={rules}
                    menus={self.page_menus(id)}
                    tools={vec![self.inspector_item(ctx)]}
                />
            },
            WindowKind::Raw(target) => html! {
                <Raw
                    {target}
                    menus={self.page_menus(id)}
                    tools={self.filter_tools(ctx, kind)}
                />
            },
            WindowKind::Inspector => {
                let toggled = Rc::new(ui.toggled.clone());
                let ontoggle = self.window_toggled(ctx, id);

                html! {
                    <Inspector
                        aim={self.open_windows.inspecting()}
                        {toggled}
                        {ontoggle}
                        menus={self.page_menus(id)}
                    />
                }
            }
            WindowKind::Session => match self.session_aim() {
                Some(session_id) => {
                    let current_session = ctx.props().session;
                    html! {
                        <SessionConfig
                            {session_id}
                            {current_session}
                            menus={self.page_menus(id)}
                        />
                    }
                }
                None => html! {
                    <p class="config-empty">{self.l10n.text("session-empty")}</p>
                },
            },
        }
    }

    /// Render one window (docked or floating) with its chrome; its body is
    /// rendered separately by [`WindowManager::window_body`] and portaled
    /// into the placeholder this leaves at `.window-body`.
    ///
    /// A side window on a page too narrow for its dock is drawn maximized and
    /// offers no maximize of its own, since there is nothing smaller for it to
    /// be restored to until the page is wider.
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

        let narrowed = self.shown_narrowed(&ui);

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

                if narrowed {
                    return Msg::Nothing;
                }

                return Msg::ToggleMaximize(id);
            }

            Msg::DragStart(id, DragFrom::Titlebar, e)
        });

        let on_menu_key = link.batch_callback(move |e: KeyboardEvent| {
            take_menu_key(&e).then(|| Msg::WindowMenuKey(id, e))
        });

        let on_aux_close = link.batch_callback(move |e: MouseEvent| {
            (e.button() == MIDDLE_BUTTON).then(|| {
                e.prevent_default();
                Msg::Close(kind)
            })
        });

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

        let (class, style) = if ui.maximized || narrowed {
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

        let close = html! {
            <InlineToggle
                class="window-btn"
                title={self.l10n.text("window-close")}
                test="window-close"
                onclick={on_close}
            >
                <icon name="x-mark" />
            </InlineToggle>
        };

        let restore = self.misplaced(kind, &ui).then(|| {
            html! {
                <InlineToggle
                    class="window-btn"
                    title={self.l10n.text("window-restore-layout")}
                    test="restore-layout"
                    onclick={on_restore}
                >
                    <icon name="arrow-uturn-left" />
                </InlineToggle>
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
                            joining.then_some("window-joining"),
                        )}
                        ref={self.title_ref(id)}
                        onmousedown={on_drag_start}
                        onauxclick={on_aux_close}
                        oncontextmenu={link.callback(move |e: MouseEvent| {
                            Msg::ShowWindowMenu(id, e)
                        })}
                        onkeydown={on_menu_key}
                        onmouseup={on_release}
                    >
                        {title}

                        {tabs}

                        <span
                            class="actions window-actions"
                            onmousedown={Callback::from(|e: MouseEvent| e.stop_propagation())}
                            onauxclick={Callback::from(|e: MouseEvent| e.stop_propagation())}
                        >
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
                            if !narrowed {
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
                            }
                            {close}
                        </span>
                    </row>
                    {self.window_bar(id)}
                    {Html::VRef(self.body_host(id).into())}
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
            ConfigTarget::Track(id) => {
                let tracks = self.global.tracks().borrow();
                let track = tracks.get(&id)?;

                (!track.name.is_empty()).then(|| track.name.clone())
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

    /// The noun the edit window's own buttons call its target by, when asking
    /// whether to delete it. The routes squares a title bar used to answer for
    /// now stand inside the window itself, on [`Config`]'s related toolbar, for
    /// every target and not just the two that carry wiring; the title bar keeps
    /// only the remove.
    fn config_noun(&self, target: ConfigTarget) -> Option<AttrValue> {
        let noun = match target {
            ConfigTarget::Port(_) => "config-noun-port",
            ConfigTarget::Bus(_) => "config-noun-bus",
            ConfigTarget::Track(_) => "config-noun-track",
            ConfigTarget::BusInput(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..) => return None,
        };

        Some(self.l10n.text(noun))
    }

    /// Whether the edit window's remove button must refuse a track: one with a
    /// take still recording, the same guard the lane's own menu applies.
    fn track_recording(&self, target: ConfigTarget) -> bool {
        let ConfigTarget::Track(id) = target else {
            return false;
        };

        self.global
            .tracks()
            .borrow()
            .get(&id)
            .is_some_and(|track| track.snippets.values().any(|snippet| snippet.recording))
    }

    /// The square that opens the inspector, offered by both windows that draw
    /// graph objects without being able to say what those objects publish.
    fn inspector_item(&self, ctx: &Context<Self>) -> RelatedItem {
        RelatedItem {
            test: "show-inspector",
            icon: WindowKind::Inspector.icon(),
            tooltip: self.l10n.text("window-inspector-open"),
            onpress: ctx
                .link()
                .callback(|_: MouseEvent| Msg::Press(WindowKind::Inspector, Press::Show)),
            ..Default::default()
        }
    }

    /// The square that widens a filtered window back to all of what it shows.
    fn clear_filter_item(
        &self,
        ctx: &Context<Self>,
        id: WindowKind,
        whole: WindowKind,
    ) -> RelatedItem {
        RelatedItem {
            test: "clear-filter",
            icon: "backspace",
            tooltip: self.l10n.text("window-clear-filter"),
            onpress: ctx
                .link()
                .callback(move |_: MouseEvent| Msg::Retarget(id, whole)),
            ..Default::default()
        }
    }

    /// The related-toolbar squares for [`Routing`]: a fixed inspector square,
    /// plus a clear-filter square when `id` is showing a part rather than the
    /// whole. Routing states its narrowing nowhere else, so the square is its
    /// only way out. [`Rules`] offers the inspector too but says what it is
    /// narrowed to in a filter bar, and the way out belongs on that line, so
    /// it stands the inspector square alone.
    fn inspecting_tools(&self, ctx: &Context<Self>, id: WindowKind) -> Vec<RelatedItem> {
        let clear = id
            .unfiltered()
            .map(|whole| self.clear_filter_item(ctx, id, whole));

        std::iter::once(self.inspector_item(ctx))
            .chain(clear)
            .collect()
    }

    /// The related-toolbar squares for a window that only ever offers a
    /// clear-filter, and only when it is actually showing a part.
    fn filter_tools(&self, ctx: &Context<Self>, id: WindowKind) -> Vec<RelatedItem> {
        id.unfiltered()
            .map(|whole| self.clear_filter_item(ctx, id, whole))
            .into_iter()
            .collect()
    }

    /// The remove square [`Config`] stands on its own related toolbar when
    /// `target` is something removable at all, and the confirm it arms once
    /// pressed. Kept together since both need the same noun, cost and
    /// recording guard.
    fn config_remove(
        &self,
        ctx: &Context<Self>,
        target: ConfigTarget,
    ) -> (Option<RelatedItem>, Option<Html>) {
        let Some(noun) = self.config_noun(target) else {
            return (None, None);
        };

        let link = ctx.link();
        let recording = self.track_recording(target);

        let item = RelatedItem {
            test: "config-remove",
            icon: "trash",
            tooltip: if recording {
                self.l10n.text("tracks-remove-track-recording")
            } else {
                AttrValue::from(
                    self.l10n
                        .msg("config-remove-hint", &args([("noun", noun.as_str())])),
                )
            },
            onpress: link.callback(|_: MouseEvent| Msg::ArmRemove(true)),
            pressed: Some(self.confirm_remove),
            danger: true,
            disabled: recording,
            node_ref: self.remove_anchor.clone(),
            ..Default::default()
        };

        let confirm = (self.confirm_remove && !recording).then(|| {
            let cost = match target {
                ConfigTarget::Track(id) => {
                    let takes = self
                        .global
                        .tracks()
                        .borrow()
                        .get(&id)
                        .map_or(0, |track| track.snippets.len());

                    self.l10n.msg(
                        "config-remove-cascade-track",
                        &args([("count", takes.to_string())]),
                    )
                }
                _ => self
                    .l10n
                    .msg("config-remove-cascade", &args([("noun", noun.as_str())])),
            };

            html! {
                <Confirm
                    prompt={self.l10n.text("config-remove-prompt")}
                    {cost}
                    action={self.l10n.text("config-remove")}
                    anchor={self.remove_anchor.clone()}
                    onconfirm={link.callback(|()| Msg::RemoveTarget)}
                    oncancel={link.callback(|()| Msg::ArmRemove(false))}
                    test="config-remove-confirm"
                />
            }
        });

        (Some(item), confirm)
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

                (e.button() == MIDDLE_BUTTON).then(|| {
                    e.prevent_default();
                    Msg::Close(kind)
                })
            });

            let onrelease = ctx.link().callback(|_: MouseEvent| Msg::DragEnd(true));

            let onkeydown = ctx.link().batch_callback(move |e: KeyboardEvent| {
                if take_menu_key(&e) {
                    return Some(Msg::WindowMenuKey(id, e));
                }

                matches!(e.key().as_str(), "Enter" | " ").then(|| {
                    e.prevent_default();
                    Msg::Focus(id)
                })
            });

            let close = html! {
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
            };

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

        let front = front.or_else(|| stack.first().copied())?;
        let row = self.tab_rows.get(&front);
        let fit = row.map(|row| row.fit());
        let hidden = row.map(|row| row.hidden()).unwrap_or_default();

        let strip = self.strip_ref(front);

        Some(html! {
            <row
                ref={strip.clone()}
                class={classes!(
                    "window-tabs",
                    "center",
                    fit.and_then(|fit| fit.class()),
                    hidden.classes(),
                )}
                role="tablist"
                onwheel={super::tab_fit::onwheel(strip)}
                onscroll={ctx.link().callback(move |_: web_sys::Event| Msg::TabsScrolled(front))}
            >
                { for tabs }
            </row>
        })
    }
}

/// Whether a key press on a titlebar or a tab asks for the window's menu, the
/// keyboard's way to what a right-click there puts up.
/// A press that does is taken here, so a tab's press never also reaches the
/// titlebar around it.
fn take_menu_key(e: &KeyboardEvent) -> bool {
    let menu = menu_key(
        &e.key(),
        e.shift_key(),
        e.ctrl_key() || e.alt_key() || e.meta_key(),
    );

    if menu {
        e.prevent_default();
        e.stop_propagation();
    }

    menu
}
