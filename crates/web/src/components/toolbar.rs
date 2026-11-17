//! The toolbar: the desk's global row of controls - the tutorial, the
//! session and surface selectors, the tool toggles - as one function
//! component under the workspace.

use api::SessionId;
use yew::prelude::*;

use crate::class;
use crate::ctx::use_ctx;
use crate::error::RcError;
use crate::l10n::{Locale, Phrases, args};
use crate::state::use_changes;
use crate::ui::{
    ContextMenu, LanguageSelector, MenuItem, OpenWindows, RoutingFilter, RulesFilter,
    SessionSelector, WindowKind,
};

use super::{
    Band, ClearSolo, Confirm, FIRST_VIEW, InlineToggle, Load, MixView, MixViewId, SurfaceId,
    SurfaceView, Swatch, Toggle, ToolbarClock, TransportBar,
};

use crate::Global;
use crate::toolbar::{ToolbarConfig, ToolbarItem};

#[derive(Properties, PartialEq)]
pub(crate) struct ToolbarProps {
    pub(crate) connected: bool,
    pub(crate) format: musli_web::api::Format,
    pub(crate) ready: bool,
    pub(crate) error: Option<RcError>,
    pub(crate) onclearerror: Callback<()>,
    pub(crate) lang: Locale,
    pub(crate) onsetlang: Callback<Locale>,
    pub(crate) graph: api::GraphConfig,
    pub(crate) session: SessionId,
    pub(crate) onsetsession: Callback<SessionId>,
    pub(crate) onshowtutorial: Callback<()>,
    pub(crate) toolbar: ToolbarConfig,
}

/// Which face of the windows menu is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Root,
    Mixers,
    Surfaces,
    SendTo(Made),
}

/// One thing somebody *made*: a mixer, a control surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Made {
    Mix(MixViewId),
    Surface(SurfaceId),
}

impl Made {
    /// The row this stands for, as the server names it: what crosses when it is
    /// sent to another session.
    fn item(self) -> api::SessionItem {
        match self {
            Self::Mix(id) => api::SessionItem::Mix { id },
            Self::Surface(id) => api::SessionItem::Surface { id },
        }
    }

    /// The run it is listed in, which is where a pane about one goes back to.
    fn pane(self) -> Pane {
        match self {
            Self::Mix(_) => Pane::Mixers,
            Self::Surface(_) => Pane::Surfaces,
        }
    }

    /// The window it is drawn in, which is where its picture comes from: what
    /// you press and what appears wear the same one.
    fn icon(self) -> &'static str {
        match self {
            Self::Mix(id) => WindowKind::Mix(id).icon(),
            Self::Surface(id) => WindowKind::Surface(id).icon(),
        }
    }

    /// Everything the two runs say differently, in one place.
    fn words(self) -> Words {
        match self {
            Self::Mix(_) => Words {
                open_hint: "mixers-open-hint",
                open_test: "mixers-open",
                configure_hint: "mixers-configure-hint",
                configure_test: "mixers-configure",
                send_hint: "mixers-send-hint",
                send_test: "mixers-send",
                send_title: "mixers-send-title",
                back_hint: "toolbar-mixers-back",
                forget_hint: "mixers-forget-hint",
                forget_test: "mixers-forget",
                forget_prompt: "mixers-forget-prompt",
                forget_cascade: "mixers-forget-cascade",
                forget_confirm: "mixers-forget-confirm",
            },
            Self::Surface(_) => Words {
                open_hint: "surfaces-open-hint",
                open_test: "surfaces-open",
                configure_hint: "surfaces-configure-hint",
                configure_test: "surfaces-configure",
                send_hint: "surfaces-send-hint",
                send_test: "surfaces-send",
                send_title: "surfaces-send-title",
                back_hint: "toolbar-surfaces-back",
                forget_hint: "surfaces-forget-hint",
                forget_test: "surfaces-forget",
                forget_prompt: "surfaces-forget-prompt",
                forget_cascade: "surfaces-forget-cascade",
                forget_confirm: "surfaces-forget-confirm",
            },
        }
    }
}

/// The message keys one kind of made thing answers to.
struct Words {
    open_hint: &'static str,
    open_test: &'static str,
    configure_hint: &'static str,
    configure_test: &'static str,
    send_hint: &'static str,
    send_test: &'static str,
    send_title: &'static str,
    back_hint: &'static str,
    forget_hint: &'static str,
    forget_test: &'static str,
    forget_prompt: &'static str,
    forget_cascade: &'static str,
    forget_confirm: &'static str,
}

/// **What the bar shows is a setting; what it can do is not.** Every item
/// `ToolbarItem` names is drawn only where `props.toolbar` says so, but the
/// windows menu and the error mark are never among them, and the transport is
/// taken away with a class rather than left out: its keys are the desk's, and a
/// row that is not rendered is not listening for them.
#[function_component]
pub(crate) fn Toolbar(props: &ToolbarProps) -> Html {
    let l10n = use_ctx::<Phrases>();
    let global = use_ctx::<Global>();

    use_changes(|on| global.on_timings(on));
    use_changes(|on| global.on_clock(on));

    let windows = use_ctx::<OpenWindows>();

    // Visiting the row is what clears the mark: there is no dismiss of its
    // own now that pressing it always takes you to the log rather than
    // printing the error beside it.
    let on_error_click = {
        let windows = windows.clone();
        let onclearerror = props.onclearerror.clone();
        let seq = props.error.as_ref().and_then(|error| error.seq());

        use_callback(
            (windows, onclearerror, seq),
            |_: MouseEvent, (windows, onclearerror, seq)| {
                match seq {
                    Some(seq) => windows.jump_to_log(*seq),
                    None => windows.show(WindowKind::Logs),
                }

                onclearerror.emit(());
            },
        )
    };

    let windows_open = use_state(|| false);
    let windows_anchor = use_node_ref();

    let pane = use_state(|| Pane::Root);

    let sent = use_state(|| Option::<(Made, SessionId)>::None);

    let on_windows = {
        let windows_open = windows_open.clone();
        let pane = pane.clone();
        let sent = sent.clone();

        use_callback(*windows_open, move |_: MouseEvent, open| {
            pane.set(Pane::Root);
            sent.set(None);
            windows_open.set(!*open);
        })
    };

    let on_windows_close = {
        let windows_open = windows_open.clone();
        let pane = pane.clone();
        let sent = sent.clone();

        use_callback((), move |(), ()| {
            pane.set(Pane::Root);
            sent.set(None);
            windows_open.set(false);
        })
    };

    let forget = use_state(|| Option::<Made>::None);
    let forget_anchor = use_node_ref();

    let on_show_tutorial = {
        let windows_open = windows_open.clone();

        use_callback(
            props.onshowtutorial.clone(),
            move |_: MouseEvent, onshowtutorial| {
                windows_open.set(false);
                onshowtutorial.emit(());
            },
        )
    };

    let mix_view = use_ctx::<MixView>();
    let surface_view = use_ctx::<SurfaceView>();

    let on_add_mix = {
        let windows_open = windows_open.clone();

        use_callback(
            (windows.clone(), mix_view.clone()),
            move |_: MouseEvent, (windows, mix_view)| {
                windows_open.set(false);
                windows.show(WindowKind::Mix(mix_view.add_view()));
            },
        )
    };

    let on_add_surface = {
        let windows_open = windows_open.clone();

        use_callback(
            (windows.clone(), surface_view.clone()),
            move |_: MouseEvent, (windows, surface_view)| {
                windows_open.set(false);
                windows.show(WindowKind::Surface(surface_view.add_surface()));
            },
        )
    };

    let unmake = use_callback(
        (windows.clone(), mix_view.clone(), surface_view.clone()),
        move |made: Made, (windows, mix_view, surface_view)| match made {
            Made::Mix(id) => {
                windows.close(WindowKind::Mix(id));
                mix_view.remove_view(id);
            }
            Made::Surface(id) => {
                windows.close(WindowKind::Surface(id));
                surface_view.remove_surface(id);
            }
        },
    );

    // Deliberately not memoized: `Confirm`'s anchor popover only measures itself
    // in `rendered()` when its props compare unequal to the last render, and the
    // very first measurement can race the anchor's ref being attached. A fresh
    // `Callback` identity every render is what gives it another try.
    let on_forget = {
        let forget = forget.clone();
        let unmake = unmake.clone();

        Callback::from(move |(): ()| {
            if let Some(&made) = forget.as_ref() {
                unmake.emit(made);
            }

            forget.set(None);
        })
    };

    let on_forget_cancel = {
        let forget = forget.clone();
        Callback::from(move |(): ()| forget.set(None))
    };

    let window_row = |icon: &'static str,
                      label: &'static str,
                      hint: &'static str,
                      active: bool,
                      onclick: Callback<MouseEvent>| {
        html! {
            <MenuItem
                {active}
                pressed={active}
                title={l10n.text(hint)}
                test={hint}
                {onclick}
            >
                <icon name={icon} class={class::MENU_GLYPH} />
                <span class={class::FILL}>{l10n.text(label)}</span>
                if active {
                    <span class={class::MENU_OPEN_MARK} aria-hidden="true" />
                }
            </MenuItem>
        }
    };

    let help_row = {
        let on_show_tutorial = on_show_tutorial.clone();
        use_memo(on_show_tutorial.clone(), move |on_show_tutorial| {
            window_row(
                "book-open",
                "windows-help",
                "toolbar-help",
                false,
                on_show_tutorial.clone(),
            )
        })
    };

    // A window's row is memoized on its own onclick and open state, not just
    // built fresh: MenuItem's `children: Html` carries a fresh NodeRef every
    // render, so it can never compare equal on its own - stabilizing the
    // callback alone changes nothing unless the row's whole Html is memoized
    // against it, the way each `use_memo` below does. A hook has to be called
    // directly in the component body for the same reason a loop or an `if`
    // cannot hold one - a local macro's expansion is invisible to
    // `#[function_component]`'s own scan for them, so each entry is written
    // out rather than generated.
    let entry_tracks = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Tracks);
            })
        };

        let open = windows.showing(WindowKind::Tracks);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Tracks.icon(),
                "window-tracks",
                "toolbar-tracks",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_player = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Player);
            })
        };

        let open = windows.showing(WindowKind::Player);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Player.icon(),
                "tracks-take-player",
                "toolbar-player",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_library = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Library);
            })
        };

        let open = windows.showing(WindowKind::Library);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Library.icon(),
                "window-library",
                "toolbar-library",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_levels = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Levels);
            })
        };

        let open = windows.showing(WindowKind::Levels);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Levels.icon(),
                "window-levels",
                "toolbar-levels",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_routing = {
        let id = WindowKind::Routing(RoutingFilter::default());

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-routing",
                "toolbar-routing",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_rules = {
        let id = WindowKind::Rules(RulesFilter::All);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-rules",
                "toolbar-rules",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_controllers = {
        let id = WindowKind::Controllers(None);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-controllers",
                "toolbar-controllers",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_midi = {
        let id = WindowKind::Midi(None);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-midi",
                "toolbar-midi",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_midi_monitor = {
        let id = WindowKind::MidiMonitor(None);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-midi-monitor",
                "toolbar-midi-monitor",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_dsp = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Dsp);
            })
        };

        let open = windows.showing(WindowKind::Dsp);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Dsp.icon(),
                "window-dsp",
                "toolbar-dsp-window",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_controls = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Controls);
            })
        };

        let open = windows.showing(WindowKind::Controls);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Controls.icon(),
                "window-controls",
                "toolbar-controls",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_inspector = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Inspector);
            })
        };

        let open = windows.showing(WindowKind::Inspector);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Inspector.icon(),
                "window-inspector",
                "toolbar-inspector",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_raw = {
        let id = WindowKind::Raw(api::RawTarget::Global);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-raw",
                "toolbar-raw",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_keyboard = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Keyboard);
            })
        };

        let open = windows.showing(WindowKind::Keyboard);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Keyboard.icon(),
                "window-keyboard",
                "toolbar-keyboard",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_logs = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Logs);
            })
        };

        let open = windows.showing(WindowKind::Logs);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Logs.icon(),
                "window-logs",
                "toolbar-logs",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_settings = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Settings);
            })
        };

        let open = windows.showing(WindowKind::Settings);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Settings.icon(),
                "window-settings",
                "toolbar-settings",
                *open,
                onclick.clone(),
            )
        })
    };

    let made_row = |made: Made,
                    color: api::Color,
                    name: AttrValue,
                    armed: bool,
                    onopen: Callback<MouseEvent>,
                    onconfigure: Callback<MouseEvent>,
                    onsend: Callback<MouseEvent>,
                    onforget: Callback<MouseEvent>| {
        let words = made.words();

        html! {
            <menu-identity>
                <MenuItem
                    class={classes!(class::FILL, class::IDENTITY_NAME, class::IDENTITY_LABEL)}
                    test={words.open_test}
                    title={l10n.text(words.open_hint)}
                    onclick={onopen}
                >
                    <icon name={made.icon()} class={class::MENU_GLYPH} />
                    <Swatch color={color} label={name.clone()} />
                    <span class={classes!(class::FILL, class::IDENTITY_NAME)}>{name}</span>
                </MenuItem>
                <span class={classes!(class::SEGMENTED, class::IDENTITY_ACTIONS)}>
                    <button
                        type="button"
                        class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::IDENTITY_PRESS)}
                        data-test={words.configure_test}
                        title={l10n.text(words.configure_hint)}
                        onclick={onconfigure}
                    >
                        <icon name="cog-6-tooth" />
                    </button>
                    <button
                        type="button"
                        class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::IDENTITY_PRESS)}
                        data-test={words.send_test}
                        title={l10n.text(words.send_hint)}
                        aria-haspopup="menu"
                        onclick={onsend}
                    >
                        <icon name="arrow-right-on-rectangle" />
                    </button>
                    <button
                        ref={if armed { forget_anchor.clone() } else { NodeRef::default() }}
                        type="button"
                        class={classes!(sockel::class::BUTTON, sockel::class::ICON, sockel::class::DANGER, class::IDENTITY_PRESS)}
                        data-test={words.forget_test}
                        title={l10n.text(words.forget_hint)}
                        onclick={onforget}
                    >
                        <icon name="trash" />
                    </button>
                </span>
            </menu-identity>
        }
    };

    let back_row = |to: Pane, hint: &'static str| {
        let pane = pane.clone();
        let forget = forget.clone();

        window_row(
            "arrow-left",
            "windows-back",
            hint,
            false,
            Callback::from(move |_: MouseEvent| {
                forget.set(None);
                pane.set(to);
            }),
        )
    };

    let mixers_pane = || {
        let rows = mix_view.listed().into_iter().map(|id| {
            let made = Made::Mix(id);

            let onopen = {
                let windows = windows.clone();
                let windows_open = windows_open.clone();

                Callback::from(move |_: MouseEvent| {
                    windows_open.set(false);
                    windows.show(WindowKind::Mix(id));
                })
            };

            let onconfigure = {
                let windows = windows.clone();
                let windows_open = windows_open.clone();

                Callback::from(move |_: MouseEvent| {
                    windows_open.set(false);
                    windows.show(WindowKind::MixSettings(id));
                })
            };

            let onsend = {
                let pane = pane.clone();
                let forget = forget.clone();

                Callback::from(move |_: MouseEvent| {
                    forget.set(None);
                    pane.set(Pane::SendTo(made));
                })
            };

            let onforget = {
                let forget = forget.clone();
                Callback::from(move |_: MouseEvent| forget.set(Some(made)))
            };

            made_row(
                made,
                mix_view.color_of(id),
                mix_view.name_of(id, &l10n),
                *forget == Some(made),
                onopen,
                onconfigure,
                onsend,
                onforget,
            )
        });

        let list = if mix_view.listed().is_empty() {
            html! { <menu-note>{l10n.text("mixers-none")}</menu-note> }
        } else {
            html! { <menu-group>{for rows}</menu-group> }
        };

        html! {
            <>
                <menu-group>{back_row(Pane::Root, "toolbar-windows-back")}</menu-group>
                <separator />
                {list}

                <separator />
                <button
                    type="button"
                    class={class::MENU_GHOST}
                    data-test="toolbar-add-mix"
                    title={l10n.text("toolbar-add-mix")}
                    onclick={on_add_mix.clone()}
                >
                    <icon name="plus" />
                </button>
            </>
        }
    };

    let surfaces_pane = || {
        let rows = surface_view.ids().into_iter().map(|id| {
            let made = Made::Surface(id);

            let onopen = {
                let windows = windows.clone();
                let windows_open = windows_open.clone();

                Callback::from(move |_: MouseEvent| {
                    windows_open.set(false);
                    windows.show(WindowKind::Surface(id));
                })
            };

            let onconfigure = {
                let windows = windows.clone();
                let windows_open = windows_open.clone();

                Callback::from(move |_: MouseEvent| {
                    windows_open.set(false);
                    windows.show(WindowKind::SurfaceSettings(id));
                })
            };

            let onsend = {
                let pane = pane.clone();
                let forget = forget.clone();

                Callback::from(move |_: MouseEvent| {
                    forget.set(None);
                    pane.set(Pane::SendTo(made));
                })
            };

            let onforget = {
                let forget = forget.clone();
                Callback::from(move |_: MouseEvent| forget.set(Some(made)))
            };

            made_row(
                made,
                surface_view.color_of(id),
                surface_view.name_of(id, &l10n),
                *forget == Some(made),
                onopen,
                onconfigure,
                onsend,
                onforget,
            )
        });

        let list = if surface_view.ids().is_empty() {
            html! { <menu-note>{l10n.text("surfaces-none")}</menu-note> }
        } else {
            html! { <menu-group>{for rows}</menu-group> }
        };

        html! {
            <>
                <menu-group>{back_row(Pane::Root, "toolbar-windows-back")}</menu-group>
                <separator />
                {list}

                <separator />
                <button
                    type="button"
                    class={class::MENU_GHOST}
                    data-test="toolbar-add-surface"
                    title={l10n.text("toolbar-add-surface")}
                    onclick={on_add_surface.clone()}
                >
                    <icon name="plus" />
                </button>
            </>
        }
    };

    let send_pane = |made: Made| {
        let words = made.words();

        let value = match made {
            Made::Mix(id) => mix_view.encode(id),
            Made::Surface(id) => surface_view.encode(id),
        };

        let rows = global
            .sessions_ordered()
            .into_iter()
            .filter(|session| session.id != props.session)
            .map(|session| {
                let session_id = session.id;

                let name = if session.name.is_empty() {
                    l10n.text("session-unnamed").into()
                } else {
                    AttrValue::from(session.name.clone())
                };

                let sending = value.clone();

                let onsend = |keep: bool| {
                    let Some(value) = sending.clone() else {
                        return Callback::noop();
                    };

                    let global = global.clone();
                    let unmake = unmake.clone();
                    let pane = pane.clone();
                    let sent = sent.clone();

                    Callback::from(move |_: MouseEvent| {
                        let unmake = unmake.clone();
                        let pane = pane.clone();
                        let sent = sent.clone();

                        let on_landed = Callback::from(move |landed: bool| {
                            if !landed {
                                return;
                            }

                            if keep {
                                sent.set(Some((made, session_id)));
                                return;
                            }

                            unmake.emit(made);
                            pane.set(made.pane());
                        });

                        global.send_to_session(session_id, made.item(), value.clone(), on_landed);
                    })
                };

                let landed = *sent == Some((made, session_id));

                let dead = value.is_none().then_some(class::DISABLED);

                html! {
                    <menu-identity key={session_id}>
                        <span class={classes!(class::FILL, class::IDENTITY_NAME, class::IDENTITY_LABEL, class::SESSION_IDENTITY)} style={session.style.port_style()}>
                            <Swatch color={session.style.color} label={name.clone()} />
                            <span class={classes!(class::FILL, class::IDENTITY_NAME)}>{name.clone()}</span>
                        </span>
                        <button
                            type="button"
                            class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::IDENTITY_PRESS, dead, landed.then_some(sockel::class::PRIMARY))}
                            data-test="session-copy-here"
                            title={l10n.msg(
                                if landed { "send-copied" } else { "send-copy" },
                                &args([("session", name.to_string())]),
                            )}
                            onclick={onsend(true)}
                        >
                            <icon name={if landed { "check" } else { "document-duplicate" }} />
                        </button>
                        <button
                            type="button"
                            class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::IDENTITY_PRESS, dead)}
                            data-test="session-move-here"
                            title={l10n.msg("send-move", &args([("session", name.to_string())]))}
                            onclick={onsend(false)}
                        >
                            <icon name="arrow-right-on-rectangle" />
                        </button>
                    </menu-identity>
                }
            })
            .collect::<Vec<_>>();

        let list = if rows.is_empty() {
            html! { <menu-note>{l10n.text("send-none")}</menu-note> }
        } else {
            html! { <menu-group>{for rows}</menu-group> }
        };

        html! {
            <>
                <menu-group>{back_row(made.pane(), words.back_hint)}</menu-group>
                <separator />
                <menu-note>{l10n.text("send-hint")}</menu-note>
                {list}
            </>
        }
    };

    let run_row = |icon: &'static str,
                   label: &'static str,
                   hint: &'static str,
                   onclick: Callback<MouseEvent>| {
        html! {
            <MenuItem
                title={l10n.text(hint)}
                test={hint}
                opens=true
                {onclick}
            >
                <icon name={icon} class={class::MENU_GLYPH} />
                <span class={class::FILL}>{l10n.text(label)}</span>
                <icon name="chevron-right" class={class::MENU_GLYPH} />
            </MenuItem>
        }
    };

    let entry_run_mixers = {
        let onclick = {
            let pane = pane.clone();
            use_callback((), move |_: MouseEvent, ()| pane.set(Pane::Mixers))
        };

        use_memo(onclick.clone(), move |onclick| {
            run_row(
                WindowKind::Mix(FIRST_VIEW).icon(),
                "windows-mix",
                "toolbar-mixers",
                onclick.clone(),
            )
        })
    };

    let entry_run_surfaces = {
        let onclick = {
            let pane = pane.clone();
            use_callback((), move |_: MouseEvent, ()| pane.set(Pane::Surfaces))
        };

        use_memo(onclick.clone(), move |onclick| {
            run_row(
                WindowKind::Surface(SurfaceId::EMPTY).icon(),
                "windows-surface",
                "toolbar-surfaces",
                onclick.clone(),
            )
        })
    };

    let (menu_icon, menu_prompt, menu_help, menu_body): (_, AttrValue, AttrValue, _) = match *pane {
        Pane::Mixers => (
            WindowKind::Mix(FIRST_VIEW).icon(),
            l10n.text("mixers-title").into(),
            l10n.text("mixers-hint").into(),
            mixers_pane(),
        ),
        Pane::Surfaces => (
            WindowKind::Surface(SurfaceId::EMPTY).icon(),
            l10n.text("surfaces-title").into(),
            l10n.text("surfaces-hint").into(),
            surfaces_pane(),
        ),
        Pane::SendTo(made) => (
            made.icon(),
            AttrValue::from(l10n.msg(
                made.words().send_title,
                &args([(
                    "name",
                    match made {
                        Made::Mix(id) => mix_view.name_of(id, &l10n).to_string(),
                        Made::Surface(id) => surface_view.name_of(id, &l10n).to_string(),
                    },
                )]),
            )),
            l10n.text("send-help").into(),
            send_pane(made),
        ),
        Pane::Root => (
            "bars-3",
            l10n.text("windows-prompt").into(),
            l10n.text("windows-hint").into(),
            html! {
                <>
                    <menu-label>{l10n.text("windows-desk")}</menu-label>
                    <menu-group>
                        {(*entry_run_mixers).clone()}
                        {(*entry_run_surfaces).clone()}
                        {(*entry_tracks).clone()}
                        {(*entry_player).clone()}
                        {(*entry_library).clone()}
                        {(*entry_levels).clone()}
                    </menu-group>
                    <menu-label>{l10n.text("windows-routing")}</menu-label>
                    <menu-group>
                        {(*entry_routing).clone()}
                        {(*entry_rules).clone()}
                    </menu-group>
                    <menu-label>{l10n.text("windows-control")}</menu-label>
                    <menu-group>
                        {(*entry_controls).clone()}
                        {(*entry_controllers).clone()}
                        {(*entry_midi).clone()}
                        {(*entry_midi_monitor).clone()}
                        {(*entry_keyboard).clone()}
                    </menu-group>
                    <menu-label>{l10n.text("windows-underneath")}</menu-label>
                    <menu-group>
                        {(*entry_dsp).clone()}
                        {(*entry_inspector).clone()}
                        {(*entry_raw).clone()}
                        {(*entry_logs).clone()}
                    </menu-group>
                    <menu-label>{l10n.text("windows-about")}</menu-label>
                    <menu-group>
                        {(*entry_settings).clone()}
                        {(*help_row).clone()}
                    </menu-group>
                </>
            },
        ),
    };

    let (icon, icon_color, title) = if props.connected {
        ("signal", class::SUCCESS, l10n.text("toolbar-connected"))
    } else {
        (
            "signal-slash",
            class::DANGER,
            l10n.text("toolbar-disconnected"),
        )
    };

    let dsp = (props.ready && props.toolbar.shows(ToolbarItem::Dsp)).then(|| {
        let t = global.timings().borrow();

        let total = t.health.total();

        let load = Load::new(&t, &global.clock().borrow());

        let (color, title) = match (load, total) {
            (Some(load), _) if load.band() == Band::Over => (
                Band::Over.text(),
                AttrValue::from(l10n.msg(
                    "toolbar-dsp-over",
                    &args([("percent", load.percent()), ("budget", load.budget())]),
                )),
            ),
            (_, 1..) => (
                class::TEXT_DANGER,
                AttrValue::from(l10n.msg(
                    "toolbar-dsp-glitches",
                    &args([("count", total.to_string())]),
                )),
            ),
            (Some(load), _) if load.band() == Band::Tight => (
                Band::Tight.text(),
                AttrValue::from(l10n.msg(
                    "toolbar-dsp-tight",
                    &args([("percent", load.percent()), ("budget", load.budget())]),
                )),
            ),
            _ => (class::TEXT_SUCCESS, l10n.text("toolbar-dsp-open").into()),
        };

        let open = windows.contains(WindowKind::Dsp);

        let ondsp = {
            let windows = windows.clone();
            Callback::from(move |_: MouseEvent| windows.toggle_window(WindowKind::Dsp))
        };

        html! {
            <Toggle
                class={class::TOOLBAR_ITEM}
                {title}
                test="toolbar-dsp"
                active={open}
                pressed={open}
                onclick={ondsp}
            >
                <icon name={WindowKind::Dsp.icon()} class={color} />
                if total > 0 {
                    <span class={classes!(class::TOOLBAR_COUNT, color)}>{total.to_string()}</span>
                }
            </Toggle>
        }
    });

    let showing = &props.toolbar;

    html! {
        <toolbar>
            if showing.shows(ToolbarItem::Connection) {
                <icon name={icon} class={icon_color} {title} />
                if props.format != musli_web::api::Format::Descriptive {
                    <span class="text">{"/"}</span>
                    <span
                        class={class::CHIP}
                        data-test="toolbar-format"
                        title={l10n.msg("toolbar-format", &args([("format", props.format.name())]))}
                    >
                        {props.format.name()}
                    </span>
                }
            }

            if let Some(error) = &props.error {
                if showing.shows(ToolbarItem::Connection) {
                    <span class="text">{"/"}</span>
                }
                <InlineToggle
                    class={class::TOOLBAR_GLYPH}
                    title={l10n.text(error.message.key())}
                    test="toolbar-error"
                    onclick={on_error_click}
                >
                    <icon name="exclamation-triangle" class={class::DANGER} />
                </InlineToggle>
            }

            if showing.shows(ToolbarItem::Clock) {
                <ToolbarClock config={props.graph} />
            }
            {dsp}

            <TransportBar
                ready={props.ready}
                class={classes!(
                    class::TOOLBAR_TRANSPORT,
                    (!showing.shows(ToolbarItem::Transport)).then_some(class::AWAY),
                )}
                shortcuts={true}
            />
            <InlineToggle
                node_ref={windows_anchor.clone()}
                class={class::TOOLBAR_GLYPH}
                title={l10n.text("windows-open")}
                test="toolbar-windows"
                expanded={*windows_open}
                onclick={on_windows}
            >
                <icon name="bars-3" />
            </InlineToggle>
            if *windows_open {
                <ContextMenu
                    icon={menu_icon}
                    prompt={menu_prompt}
                    help={menu_help}
                    anchor={windows_anchor.clone()}
                    on_close={on_windows_close}
                >
                    {menu_body}
                </ContextMenu>
            }

            if let Some(what) = *forget {
                <Confirm
                    prompt={l10n.text(what.words().forget_prompt)}
                    cost={l10n.text(what.words().forget_cascade)}
                    action={l10n.text("config-remove")}
                    anchor={forget_anchor.clone()}
                    onconfirm={on_forget}
                    oncancel={on_forget_cancel}
                    test={what.words().forget_confirm}
                />
            }

            <span class={class::TOOLBAR_END}>
                if showing.shows(ToolbarItem::Solo) {
                    <ClearSolo ready={props.ready} />
                }
                if showing.shows(ToolbarItem::Session) {
                    <SessionSelector
                        current={props.session}
                        ready={props.ready}
                        onselect={props.onsetsession.clone()} />
                }
                if showing.shows(ToolbarItem::Language) {
                    <LanguageSelector current={props.lang} onselect={props.onsetlang.clone()} />
                }
            </span>
        </toolbar>
    }
}
