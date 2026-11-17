//! Every setting of one thing exactly as it is stored: the key it is keyed by,
//! and the payload kept against it.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use api::{
    ChannelMap, ConfigField, ConfigKey, ConfigSegment, ControlStrip, Direction, Insertion, Kind,
    PluginControl, Polarity, StripControl, TrackControl, ValueExt,
};

use plinth::{Align, Gap, Justify, cluster};
use web_sys::{HtmlInputElement, HtmlTextAreaElement};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{
    BarHost, Confirm, ControlAddress, ControlAddressExt, EntityTable, Note, RelatedItem,
    RelatedToolbar,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener};
use crate::ui::{Conflict, Mistake};

use self::form::{Form, Patch, Tree};
use self::typed::{Control, Typed};

mod form;
mod typed;

/// The shortest and tallest a payload's block is drawn at. Short enough that an
/// expanded row does not take the window over, tall enough that expanding one is
/// worth doing.
const MIN_AREA_ROWS: usize = 4;
const MAX_AREA_ROWS: usize = 24;

/// How tall the block holding `value` is drawn: enough for what is in it,
/// within what one row may take of the window.
fn area_rows(value: &str) -> usize {
    value.lines().count().clamp(MIN_AREA_ROWS, MAX_AREA_ROWS)
}

/// A stored payload part-way through being typed.
struct Draft {
    text: String,
    base: String,
    /// Whether it was made with the row's typed control rather than typed as
    /// JSON, which keeps the row on its control while it is edited.
    typed: bool,
}

/// How a row with a schema entry is drawn right now.
struct Shape<'a> {
    typed: Typed<'a>,
    /// Drawn as raw JSON: asked for, or what is stored does not fit.
    json: bool,
    /// What is in the row right now fits the control, so it can go back to it.
    typeable: bool,
    /// What is stored does not fit the control.
    misfit: bool,
}

pub(crate) enum Msg {
    SetL10n(Phrases),
    Stale,
    Entries(Option<Vec<api::RawEntry>>),
    Edit(ConfigKey, String),
    Typed(ConfigKey, String),
    Form(ConfigKey, Patch),
    Mode(ConfigKey),
    Save(ConfigKey),
    Revert(ConfigKey),
    Override(ConfigKey),
    Expand(ConfigKey),
    ArmRemove(Option<ConfigKey>),
    Remove(ConfigKey),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: api::RawTarget,
    /// The window's clear-filter square, when `target` is narrower than the
    /// whole payload. Built by the window manager, which alone knows what
    /// "whole" means here.
    #[prop_or_default]
    pub(crate) tools: Vec<RelatedItem>,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct Raw {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    _tracks: Listener<Change<api::TrackId>>,
    _plugins: Listener<Change<api::ChainHost>>,
    _config: Listener<Change<ConfigKey>>,
    _sessions: Listener<()>,
    _connection: Listener<()>,
    entries: Vec<api::RawEntry>,
    /// The address of each row that is a control, worked out once per answer
    /// from the server rather than on every keystroke typed into a row.
    addresses: BTreeMap<ConfigKey, String>,
    present: bool,
    asked: bool,
    waiting: bool,
    owed: bool,
    drafts: BTreeMap<ConfigKey, Draft>,
    expanded: BTreeSet<ConfigKey>,
    /// Rows with a typed control that were switched to raw JSON.
    as_json: BTreeSet<ConfigKey>,
    /// The row whose delete is waiting to be confirmed, and the press it was
    /// asked from.
    armed: Option<ConfigKey>,
    remove_anchor: NodeRef,
}

impl Component for Raw {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Stale));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Stale));
        let _dcas = global.on_dcas(ctx.link().callback(|_| Msg::Stale));
        let _tracks = global.on_tracks(ctx.link().callback(|_| Msg::Stale));
        let _plugins = global.on_plugins(ctx.link().callback(|_| Msg::Stale));
        let _config = global.on_config(ctx.link().callback(|_| Msg::Stale));
        let _sessions = global.on_sessions(ctx.link().callback(|()| Msg::Stale));
        let _connection = global.on_connection(ctx.link().callback(|()| Msg::Stale));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let mut this = Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _ports,
            _buses,
            _dcas,
            _tracks,
            _plugins,
            _config,
            _sessions,
            _connection,
            entries: Vec::new(),
            addresses: BTreeMap::new(),
            present: true,
            asked: false,
            waiting: false,
            owed: false,
            drafts: BTreeMap::new(),
            expanded: BTreeSet::new(),
            as_json: BTreeSet::new(),
            armed: None,
            remove_anchor: NodeRef::default(),
        };

        this.ask(ctx);
        this
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Props) -> bool {
        if ctx.props().target == old.target {
            return ctx.props().menus != old.menus || ctx.props().tools != old.tools;
        }

        self.drafts.clear();
        self.expanded.clear();
        self.as_json.clear();
        self.armed = None;
        self.entries.clear();
        self.addresses.clear();
        self.asked = false;
        self.ask(ctx);
        true
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Stale => {
                self.ask(ctx);
                false
            }
            Msg::Entries(entries) => {
                self.waiting = false;
                self.asked = true;

                match entries {
                    Some(entries) => {
                        self.present = true;
                        self.entries = entries;
                    }
                    None => {
                        self.present = false;
                        self.entries.clear();
                    }
                }

                let target = ctx.props().target;

                self.addresses = self
                    .entries
                    .iter()
                    .filter_map(|entry| {
                        let address = control_of(&self.global, &self.l10n, target, entry.key)?;
                        Some((entry.key, address.to_string()))
                    })
                    .collect();

                if std::mem::take(&mut self.owed) {
                    self.ask(ctx);
                }

                true
            }
            Msg::Edit(key, text) => self.edit(key, text, false),
            Msg::Typed(key, text) => self.edit(key, text, true),
            Msg::Form(key, patch) => self.patch(ctx.props().target, key, &patch),
            Msg::Mode(key) => self.switch_mode(ctx.props().target, key),
            Msg::Save(key) => {
                let Some(draft) = self.drafts.get(&key) else {
                    return false;
                };

                let Some(value) = api::value_from_json(&draft.text) else {
                    return false;
                };

                let value = match draft.typed {
                    true => self.saved(ctx.props().target, key, value),
                    false => value,
                };

                if self.conflict(key, draft) {
                    return false;
                }

                if !self.write(ctx, key, value) {
                    return false;
                }

                self.drafts.remove(&key);

                self.ask(ctx);
                true
            }
            Msg::Revert(key) => self.drafts.remove(&key).is_some(),
            Msg::Override(key) => {
                let base = self.stored(key).unwrap_or_default();

                let Some(draft) = self.drafts.get_mut(&key) else {
                    return false;
                };

                draft.base = base;
                true
            }
            Msg::Expand(key) => {
                if !self.expanded.remove(&key) {
                    self.expanded.insert(key);
                }

                true
            }
            Msg::ArmRemove(armed) => self.arm(ctx.props().target, armed),
            Msg::Remove(key) => {
                if self.confirmed(ctx.props().target, key) {
                    self.ask(ctx);
                }

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let target = ctx.props().target;

        if self.asked && !self.present {
            return html! {
                <p class={class::EMPTY_PAGE}>{self.l10n.text("raw-gone")}</p>
            };
        }

        let rows = self.entries.iter().map(|entry| self.row(ctx, entry));

        html! {
            <div class={class::FORM}>
                <RelatedToolbar
                    label={self.l10n.text("window-tools-label")}
                    host={ctx.props().menus.clone()}
                    items={ctx.props().tools.clone()}
                />

                {{
                    let hint = hint_of(target);

                    html! {
                        <Note
                            text={self.l10n.text(hint)}
                            detail={self.l10n.text(&format!("{hint}-detail"))}
                        />
                    }
                }}

                <EntityTable
                    class={class::RAW_LIST}
                    columns="fit-content(32%) minmax(0, 1fr) auto"
                    test="raw-table"
                    empty={(self.asked && self.entries.is_empty())
                        .then(|| self.l10n.text("raw-empty"))}
                >
                    { for rows }
                </EntityTable>
            </div>
        }
    }
}

impl Raw {
    /// Ask the server what it holds, unless an ask is already out.
    fn ask(&mut self, ctx: &Context<Self>) {
        if self.waiting {
            self.owed = true;
            return;
        }

        self.waiting = true;
        self.global
            .raw_config(ctx.props().target, ctx.link().callback(Msg::Entries));
    }

    /// What is stored under one key right now, whatever is being typed over it.
    fn stored(&self, key: ConfigKey) -> Option<String> {
        self.entries
            .iter()
            .find(|entry| entry.key == key)?
            .value
            .to_json()
    }

    /// Whether what is stored has moved since this draft was started.
    fn conflict(&self, key: ConfigKey, draft: &Draft) -> bool {
        self.stored(key).unwrap_or_default() != draft.base
    }

    /// Put `text` in one row's draft, started against what is stored now.
    fn edit(&mut self, key: ConfigKey, text: String, typed: bool) -> bool {
        let base = self.stored(key).unwrap_or_default();

        match self.drafts.entry(key) {
            Entry::Vacant(e) => {
                e.insert(Draft { text, base, typed });
            }
            Entry::Occupied(e) => {
                let draft = e.into_mut();
                draft.text = text;
                draft.typed = typed;
            }
        }

        true
    }

    /// How a row is drawn, or `None` where it has no typed control and is
    /// only ever raw JSON.
    fn shape(&self, target: api::RawTarget, key: ConfigKey) -> Option<Shape<'_>> {
        if !self.settable(target, key) {
            return None;
        }

        let schema = self.global.schema();
        let typed = Typed::of(schema, schema.lookup(target.kind(), &key)?)?;
        let stored = &self.entries.iter().find(|entry| entry.key == key)?.value;
        let draft = self.drafts.get(&key);
        let misfit = !typed.fits(schema, stored);

        let typeable = match draft {
            Some(draft) => {
                api::value_from_json(&draft.text).is_some_and(|v| typed.fits(schema, &v))
            }
            None => !misfit,
        };

        let json = self.as_json.contains(&key)
            || match draft {
                Some(draft) => !draft.typed,
                None => misfit,
            };

        Some(Shape {
            typed,
            json,
            typeable,
            misfit,
        })
    }

    /// Switch one row between its typed control and raw JSON, keeping any
    /// draft. It goes back to the control only where what is in it fits.
    fn switch_mode(&mut self, target: api::RawTarget, key: ConfigKey) -> bool {
        let Some(shape) = self.shape(target, key) else {
            return false;
        };

        let (json, typeable) = (shape.json, shape.typeable);

        if !json {
            self.as_json.insert(key);

            if let Some(draft) = self.drafts.get_mut(&key) {
                draft.typed = false;
            }

            return true;
        }

        if !typeable {
            return false;
        }

        self.as_json.remove(&key);

        if let Some(draft) = self.drafts.get_mut(&key) {
            draft.typed = true;
        }

        true
    }

    /// The form a structured value is edited in, showing the draft where
    /// there is one, else what is stored.
    fn form(
        &self,
        ctx: &Context<Self>,
        key: ConfigKey,
        ty: &api::schema::Type,
        current: Option<&api::Value>,
    ) -> Html {
        let schema = self.global.schema();

        let tree = current
            .filter(|value| !typed::is_null(value))
            .and_then(Tree::of)
            .unwrap_or_else(|| form::default(schema, ty));

        let form = Form {
            schema,
            l10n: &self.l10n,
            onpatch: ctx.link().callback(move |patch| Msg::Form(key, patch)),
        };

        form.view(ty, &tree)
    }

    /// Make one change to a row's structured value through its form, into
    /// the row's draft.
    fn patch(&mut self, target: api::RawTarget, key: ConfigKey, patch: &Patch) -> bool {
        let Some(shape) = self.shape(target, key) else {
            return false;
        };

        let Control::Form(ty) = shape.typed.control else {
            return false;
        };

        let schema = self.global.schema();

        let current = match self.drafts.get(&key) {
            Some(draft) => api::value_from_json(&draft.text),
            None => self
                .entries
                .iter()
                .find(|entry| entry.key == key)
                .map(|entry| entry.value.clone()),
        };

        let mut tree = current
            .filter(|value| !typed::is_null(value))
            .and_then(|value| Tree::of(&value))
            .unwrap_or_else(|| form::default(schema, ty));

        if !patch.apply(&mut tree) {
            return false;
        }

        let Some(text) = tree.to_value().and_then(|value| value.to_json()) else {
            return false;
        };

        self.edit(key, text, true)
    }

    /// A value made with a row's form as it is saved: what a union's other
    /// variants left in it goes. See [`form::normalize`].
    fn saved(&self, target: api::RawTarget, key: ConfigKey, value: api::Value) -> api::Value {
        let Some(shape) = self.shape(target, key) else {
            return value;
        };

        let Control::Form(ty) = shape.typed.control else {
            return value;
        };

        Tree::of(&value)
            .and_then(|tree| form::normalize(self.global.schema(), ty, &tree).to_value())
            .unwrap_or(value)
    }

    /// The typed control of one row, showing `current`: the draft where there
    /// is one, else what is stored.
    fn control(
        &self,
        ctx: &Context<Self>,
        key: ConfigKey,
        typed: Typed<'_>,
        current: Option<&api::Value>,
    ) -> Html {
        let link = ctx.link();
        let null = current.is_none_or(typed::is_null);

        let onset = link.callback(move |value: api::Value| {
            Msg::Typed(key, value.to_json().unwrap_or_default())
        });

        let clear = (typed.optional && !null).then(|| {
            form::clear_press(
                &self.l10n,
                key.to_string(),
                link.callback(move |_: MouseEvent| Msg::Typed(key, String::from("null"))),
            )
        });

        html! {
            <>
                {form::scalar(&self.l10n, typed, current, onset)}
                {clear}
            </>
        }
    }

    /// One stored setting: what it is keyed by, what is kept against it, and
    /// what can be done about it.
    fn row(&self, ctx: &Context<Self>, entry: &api::RawEntry) -> Html {
        let target = ctx.props().target;
        let key = entry.key;
        let payload = entry.value.to_json().unwrap_or_default();
        let link = ctx.link();
        let draft = self.drafts.get(&key);
        let expanded = self.expanded.contains(&key);

        let value = match draft {
            Some(draft) => draft.text.clone(),
            None if expanded => entry.value.to_pretty_json().unwrap_or(payload),
            None => payload,
        };

        let settable = self.settable(target, key);
        let shape = self.shape(target, key);
        let json = shape.as_ref().is_none_or(|shape| shape.json);
        let misfit = shape.as_ref().is_some_and(|shape| shape.misfit) && json;

        let valid = api::value_from_json(&value).is_some();
        let conflict = draft.is_some_and(|draft| self.conflict(key, draft));
        let savable = draft.is_some() && valid && !conflict;

        let oninput = link.callback(move |e: InputEvent| {
            let input = e.target_unchecked_into::<HtmlInputElement>();
            Msg::Edit(key, input.value())
        });

        let onarea = link.callback(move |e: InputEvent| {
            let area = e.target_unchecked_into::<HtmlTextAreaElement>();
            Msg::Edit(key, area.value())
        });

        let onkeydown = link.batch_callback(move |e: KeyboardEvent| {
            if e.key() == "Escape" {
                return Some(Msg::Revert(key));
            }

            if e.key() != "Enter" || (expanded && !e.ctrl_key() && !e.meta_key()) {
                return None;
            }

            e.prevent_default();
            Some(Msg::Save(key))
        });

        let rows = area_rows(&value).to_string();
        let removal = self.removal(target, key);
        let armed = removal.is_some() && self.armed == Some(key);

        let address = self.addresses.get(&key).cloned();

        let typed_keys = link.batch_callback(move |e: KeyboardEvent| match e.key().as_str() {
            "Escape" => Some(Msg::Revert(key)),
            "Enter" if e.target_dyn_into::<HtmlInputElement>().is_some() => {
                e.prevent_default();
                Some(Msg::Save(key))
            }
            _ => None,
        });

        let current = || match draft {
            Some(draft) => api::value_from_json(&draft.text),
            None => Some(entry.value.clone()),
        };

        let structured = match &shape {
            Some(Shape {
                typed:
                    Typed {
                        control: Control::Form(ty),
                        ..
                    },
                ..
            }) => Some(*ty),
            _ => None,
        };

        let form = match structured {
            Some(ty) if !json => Some(self.form(ctx, key, ty, current().as_ref())),
            _ => None,
        };

        let field = match &shape {
            Some(_) if form.is_some() => Html::default(),
            Some(shape) if !json => self.control(ctx, key, shape.typed, current().as_ref()),
            _ if expanded => html! {
                <textarea
                    class={classes!(class::RAW_FIELD, class::RAW_AREA, (!valid).then_some(class::INVALID))}
                    data-test="raw-value"
                    rows={rows}
                    value={value}
                    readonly={!settable}
                    oninput={onarea}
                    onkeydown={onkeydown}
                />
            },
            _ => html! {
                <input
                    type="text"
                    class={classes!(class::RAW_FIELD, (!valid).then_some(class::INVALID))}
                    data-test="raw-value"
                    value={value}
                    readonly={!settable}
                    oninput={oninput}
                    onkeydown={onkeydown}
                />
            },
        };

        let mode = shape.as_ref().map(|shape| {
            let disabled = json && !shape.typeable;

            html! {
                <button
                    type="button"
                    class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::JOINED_PRESS, class::RAW_PRESS, json.then_some(class::ACTIVE), disabled.then_some(class::DISABLED))}
                    aria-pressed={json.to_string()}
                    data-test="raw-mode"
                    {disabled}
                    title={self.l10n.text(if json { "raw-typed-hint" } else { "raw-json-hint" })}
                    onclick={link.callback(move |_: MouseEvent| Msg::Mode(key))}
                >
                    <icon name="code-bracket" />
                </button>
            }
        });

        html! {
            <div class={class::RAW_ROW} data-test="raw-row" key={key.to_string()}>
                <div
                    class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::JOINED_CELL, class::RAW_KEY)}
                    data-test="raw-key"
                    data-control={address.clone()}
                    title={address}
                >
                    {key.to_string()}
                </div>
                <div class={classes!(cluster(Gap::Snug, Justify::Start, Align::Center, false, false), class::RAW_VALUE)} onkeydown={(!json).then_some(typed_keys)}>
                    {field}

                    if misfit {
                        <Mistake text={self.l10n.text("raw-misfit")} />
                    }

                    if !valid {
                        <Mistake text={self.l10n.text("raw-invalid")} />
                    }

                    if conflict {
                        <Conflict text={self.l10n.text("raw-conflict")} />
                    }
                </div>

                <div class={class::RAW_PRESSES}>
                    {mode}

                    if shape.is_none() || (json && structured.is_some()) {
                        <button
                            type="button"
                            class={classes!(plinth::class::BUTTON, class::JOINED_PRESS, class::RAW_PRESS, expanded.then_some(class::ACTIVE))}
                            aria-pressed={expanded.to_string()}
                            data-test="raw-expand"
                            title={self.l10n.text(if expanded { "raw-collapse-hint" } else { "raw-expand-hint" })}
                            onclick={link.callback(move |_: MouseEvent| Msg::Expand(key))}
                        >
                            <icon
                                name={if expanded { "arrows-pointing-in" } else { "arrows-pointing-out" }}
                            />
                        </button>
                    }

                    if conflict {
                        <button
                            type="button"
                            class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::JOINED_PRESS, class::RAW_PRESS)}
                            data-test="raw-accept"
                            title={self.l10n.text("raw-accept-hint")}
                            onclick={link.callback(move |_: MouseEvent| Msg::Revert(key))}
                        >
                            <icon name="arrow-down-tray" />
                        </button>

                        <button
                            type="button"
                            class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::JOINED_PRESS, class::RAW_PRESS)}
                            data-test="raw-override"
                            title={self.l10n.text("raw-override-hint")}
                            onclick={link.callback(move |_: MouseEvent| Msg::Override(key))}
                        >
                            <icon name="arrow-up-tray" />
                        </button>
                    }

                    if settable {
                        <button
                            type="button"
                            class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::JOINED_PRESS, class::RAW_PRESS)}
                            data-test="raw-save"
                            disabled={!savable}
                            title={self.l10n.msg("raw-save-hint", &args([("key", key.to_string())]))}
                            onclick={link.callback(move |_: MouseEvent| Msg::Save(key))}
                        >
                            <icon name="check" class={classes!(savable.then_some(class::PRIMARY))} />
                        </button>
                    }

                    if let Some(removal) = removal {
                        <button
                            ref={if armed { self.remove_anchor.clone() } else { NodeRef::default() }}
                            type="button"
                            class={classes!(plinth::class::BUTTON, plinth::class::ICON, class::JOINED_PRESS, class::JOINED_PRESS_DANGER, class::RAW_PRESS, armed.then_some(class::ACTIVE))}
                            aria-pressed={armed.to_string()}
                            data-test="raw-remove"
                            title={self.l10n.msg(removal_hint(removal), &args([("key", key.to_string())]))}
                            onclick={link.callback(move |_: MouseEvent| Msg::ArmRemove(Some(key)))}
                        >
                            <icon name="trash" class={class::DANGER} />
                        </button>
                    }
                </div>

                if let Some(form) = form {
                    {form}
                }

                if let (true, Some(removal)) = (armed, removal) {
                    {self.confirm(ctx, key, removal)}
                }
            </div>
        }
    }

    /// The question a delete press arms, saying which setting goes and whether
    /// it is forgotten or put back to its default.
    fn confirm(&self, ctx: &Context<Self>, key: ConfigKey, removal: api::RawRemoval) -> Html {
        let link = ctx.link();
        let named = args([("key", key.to_string())]);

        html! {
            <Confirm
                prompt={self.l10n.msg("raw-remove-prompt", &named)}
                cost={self.l10n.msg(removal_cost(removal), &named)}
                action={self.l10n.text("raw-remove")}
                anchor={self.remove_anchor.clone()}
                onconfirm={link.callback(move |()| Msg::Remove(key))}
                oncancel={link.callback(|()| Msg::ArmRemove(None))}
                test="raw-remove-confirm"
                restore_focus=true
            />
        }
    }

    /// What deleting one row would do, or `None` where this window offers no
    /// delete for it: the row says what the thing is, or it is a port setting
    /// that only applies on the other side of the graph from this port.
    fn removal(&self, target: api::RawTarget, key: ConfigKey) -> Option<api::RawRemoval> {
        let api::RawTarget::Port { id } = target else {
            return target.removal(&key);
        };

        let direction = self.global.ports().borrow().get(&id)?.direction;
        target.port_removal(&key, direction)
    }

    /// Ask before deleting one row, or stop asking with `None`. Nothing is
    /// sent until the question is answered; see [`Raw::confirmed`].
    fn arm(&mut self, target: api::RawTarget, armed: Option<ConfigKey>) -> bool {
        let armed = armed.filter(|&key| self.removal(target, key).is_some());
        let changed = self.armed != armed;
        self.armed = armed;
        changed
    }

    /// The question about one row was answered yes: delete it, reporting
    /// whether anything was sent.
    fn confirmed(&mut self, target: api::RawTarget, key: ConfigKey) -> bool {
        if self.armed.take() != Some(key) || !self.remove(target, key) {
            return false;
        }

        self.drafts.remove(&key);
        self.expanded.remove(&key);
        true
    }

    /// Send one confirmed delete to whatever owns the row, reporting whether
    /// there was anything that could take it.
    fn remove(&self, target: api::RawTarget, key: ConfigKey) -> bool {
        if self.removal(target, key).is_none() {
            return false;
        }

        match target {
            api::RawTarget::Global | api::RawTarget::Session => {
                let Some(scope) = target.scope() else {
                    return false;
                };

                self.global.remove_config(key, scope);
            }
            api::RawTarget::Controller { id } => {
                if key != api::Controller::key(id) {
                    return false;
                }

                self.global.remove_config(key, api::Controller::SCOPE);
            }
            _ => self.global.remove_raw(target, key),
        }

        true
    }

    /// Whether this window has a door onto one setting.
    fn settable(&self, target: api::RawTarget, key: ConfigKey) -> bool {
        self.dispatch(target, key, None)
    }

    /// Store one setting, reporting whether there was anywhere to put it.
    fn write(&self, ctx: &Context<Self>, key: ConfigKey, value: api::Value) -> bool {
        self.dispatch(ctx.props().target, key, Some(value))
    }

    /// The one place a stored key is turned back into the request that owns it.
    fn dispatch(&self, target: api::RawTarget, key: ConfigKey, value: Option<api::Value>) -> bool {
        if let api::RawTarget::Port { .. } = target
            && let Some(id) = api::graph_link_of(&key)
        {
            let Some(value) = value else {
                return true;
            };

            let Some(config) = api::GraphLinkConfig::decode(&value) else {
                return false;
            };

            self.global.set_graph_link_rule(id, config.rule);
            self.global.set_graph_link_enabled(id, config.enabled);

            if let Some(layout) = config.target.layout() {
                self.global.set_graph_link_layout(id, layout);
            }
            return true;
        }

        match target {
            api::RawTarget::Global | api::RawTarget::Session => {
                let Some(scope) = target.scope() else {
                    return false;
                };

                if let Some(value) = value {
                    self.global.set_config(key, value, scope);
                }

                true
            }
            api::RawTarget::Port { id } => self.port(id, key, value),
            api::RawTarget::Bus { id } => self.bus(id, key, value),
            api::RawTarget::Dca { id } => self.dca(id, key, value),
            api::RawTarget::Controller { id } => self.controller(id, key, value),
            api::RawTarget::Send { bus, port } => self.send(bus, port, key, value),
            api::RawTarget::BusOutput { bus, port } => {
                let Some(ConfigField::Channels) = ConfigField::from_key(&key) else {
                    return false;
                };

                if let Some(channels) = value.and_then(map_of) {
                    self.global.set_bus_output_channels(bus, port, channels);
                }

                true
            }
            api::RawTarget::DirectOut { from, to } => match ConfigField::from_key(&key) {
                Some(ConfigField::Channels) => {
                    if let Some(channels) = value.and_then(map_of) {
                        self.global.set_port_output_channels(from, to, channels);
                    }

                    true
                }
                Some(ConfigField::Insertion) => {
                    if let Some(insertion) = value.and_then(insertion_of) {
                        self.global.set_port_output_insertion(from, to, insertion);
                    }

                    true
                }
                _ => false,
            },
            api::RawTarget::Plugin { host, id } => self.plugin(host, id, key, value),
            api::RawTarget::Track { id } => self.track(id, key, value),
            api::RawTarget::Snippet { .. } | api::RawTarget::Recording { .. } => false,
        }
    }

    /// One controller's row, which is the single payload its whole identity is
    /// kept in rather than a field per setting. See [`Raw::dispatch`].
    fn controller(&self, id: api::ControllerId, key: ConfigKey, value: Option<api::Value>) -> bool {
        if key != api::Controller::key(id) {
            return false;
        }

        if let Some(value) = value {
            self.global.set_config(key, value, api::Controller::SCOPE);
        }

        true
    }

    /// One port's row. See [`Raw::dispatch`].
    fn port(&self, id: api::PortId, key: ConfigKey, value: Option<api::Value>) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name
            | ConfigField::Channel
            | ConfigField::Color
            | ConfigField::TextColor
            | ConfigField::Desktop
            | ConfigField::Device
            | ConfigField::AppHold
            | ConfigField::MidiEnabled
            | ConfigField::Width
            | ConfigField::StripLayout
            | ConfigField::Controller => {
                if let Some(value) = value {
                    self.global.set_port_config(id, key, value);
                }
            }
            ConfigField::Ord => {
                if let Some(order) = value.and_then(|v| v.to_i64()) {
                    self.global.set_port_order(id, order);
                }
            }
            ConfigField::Kind => {
                if let Some(kind) = value.and_then(kind_of) {
                    self.global.set_port_kind(id, kind);
                }
            }
            ConfigField::Trim => {
                if let Some(trim) = value.and_then(|v| v.as_f64()) {
                    self.global.set_port_trim(id, api::clamp_trim(trim as f32));
                }
            }
            ConfigField::Polarity => {
                if let Some(bits) = value.and_then(|v| v.to_i64())
                    && let Ok(bits) = u32::try_from(bits)
                {
                    let polarity = Polarity::from_bits(bits);
                    let channels = self
                        .global
                        .ports()
                        .borrow()
                        .get(&id)
                        .map(|p| p.kind.channels())
                        .unwrap_or_default();

                    for channel in 0..channels {
                        self.global
                            .set_port_polarity(id, channel, polarity.inverted(channel));
                    }
                }
            }
            ConfigField::Gain | ConfigField::Mute | ConfigField::Solo => {
                if let Some(value) = value {
                    let target = api::ControlTarget::Port { id };
                    let ports = self.global.ports().borrow();

                    let Some(fader) = ports.get(&id).map(|p| p.fader) else {
                        return true;
                    };

                    drop(ports);
                    self.fader(target, fader, field, &value);
                }
            }
            ConfigField::Balance => {
                if let Some(balance) = value.and_then(|v| v.as_f64()) {
                    self.global
                        .set_port_balance(id, api::clamp_balance(balance as f32));
                }
            }
            ConfigField::Analyze => {
                if let Some(analyze) = value.and_then(|v| v.as_bool()) {
                    self.global.set_port_analyze(id, analyze);
                }
            }
            ConfigField::Meter => {
                if let Some(meter) = value.and_then(insertion_of) {
                    self.global.set_port_meter(id, meter);
                }
            }
            ConfigField::Monitor => {
                if let Some(monitor) = value.and_then(|v| v.as_bool()) {
                    self.global.set_port_monitor(id, monitor);
                }
            }
            _ => return false,
        }

        true
    }

    /// One bus's row. See [`Raw::dispatch`].
    fn bus(&self, id: api::BusId, key: ConfigKey, value: Option<api::Value>) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name
            | ConfigField::Color
            | ConfigField::TextColor
            | ConfigField::Desktop
            | ConfigField::MidiEnabled
            | ConfigField::Width
            | ConfigField::StripLayout => {
                if let Some(value) = value {
                    self.global.set_bus_config(id, key, value);
                }
            }
            ConfigField::Ord => {
                if let Some(order) = value.and_then(|v| v.to_i64()) {
                    self.global.set_bus_order(id, order);
                }
            }
            ConfigField::Kind => {
                if let Some(kind) = value.and_then(kind_of) {
                    self.global.set_bus_kind(id, kind);
                }
            }
            ConfigField::Gain | ConfigField::Mute | ConfigField::Solo => {
                if let Some(value) = value {
                    let target = api::ControlTarget::Bus { id };
                    let buses = self.global.buses().borrow();

                    let Some(fader) = buses.get(&id).map(|b| b.fader) else {
                        return true;
                    };

                    drop(buses);
                    self.fader(target, fader, field, &value);
                }
            }
            ConfigField::Balance => {
                if let Some(balance) = value.and_then(|v| v.as_f64()) {
                    self.global
                        .set_bus_balance(id, api::clamp_balance(balance as f32));
                }
            }
            ConfigField::Analyze => {
                if let Some(analyze) = value.and_then(|v| v.as_bool()) {
                    self.global.set_bus_analyze(id, analyze);
                }
            }
            ConfigField::Meter => {
                if let Some(meter) = value.and_then(insertion_of) {
                    self.global.set_bus_meter(id, meter);
                }
            }
            _ => return false,
        }

        true
    }

    /// One DCA's row, which is a fader, a name and a pair of colours, plus the
    /// width, the arrangement and the place it is drawn as a strip with. See
    /// [`Raw::dispatch`].
    fn dca(&self, id: api::DcaId, key: ConfigKey, value: Option<api::Value>) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name
            | ConfigField::Color
            | ConfigField::TextColor
            | ConfigField::Desktop
            | ConfigField::Width
            | ConfigField::StripLayout => {
                if let Some(value) = value {
                    self.global.set_dca_config(id, key, value);
                }
            }
            ConfigField::Ord => {
                if let Some(order) = value.and_then(|v| v.to_i64()) {
                    self.global.set_dca_order(id, order);
                }
            }
            ConfigField::Gain | ConfigField::Mute | ConfigField::Solo => {
                if let Some(value) = value {
                    let target = api::ControlTarget::Dca { id };
                    let dcas = self.global.dcas().borrow();

                    let Some(fader) = dcas.get(&id).map(|d| d.fader) else {
                        return true;
                    };

                    drop(dcas);
                    self.fader(target, fader, field, &value);
                }
            }
            _ => return false,
        }

        true
    }

    /// One send's row, which is a strip's worth of settings: a send *is* a
    /// fader. See [`Raw::dispatch`].
    fn send(
        &self,
        bus: api::BusId,
        port: api::PortId,
        key: ConfigKey,
        value: Option<api::Value>,
    ) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Gain | ConfigField::Mute | ConfigField::Solo => {
                if let Some(value) = value {
                    let target = api::ControlTarget::BusInput { bus, port };
                    let buses = self.global.buses().borrow();

                    let Some(fader) = buses
                        .get(&bus)
                        .and_then(|b| b.inputs.get(&port))
                        .map(|i| i.fader)
                    else {
                        return true;
                    };

                    drop(buses);
                    self.fader(target, fader, field, &value);
                }
            }
            ConfigField::Balance => {
                if let Some(balance) = value.and_then(|v| v.as_f64()) {
                    self.global.set_bus_input_balance(
                        bus,
                        port,
                        api::clamp_balance(balance as f32),
                    );
                }
            }
            ConfigField::Analyze => {
                if let Some(analyze) = value.and_then(|v| v.as_bool()) {
                    self.global.set_bus_input_analyze(bus, port, analyze);
                }
            }
            ConfigField::Meter => {
                if let Some(meter) = value.and_then(insertion_of) {
                    self.global.set_bus_input_meter(bus, port, meter);
                }
            }
            ConfigField::Insertion => {
                if let Some(insertion) = value.and_then(insertion_of) {
                    self.global.set_bus_input_insertion(bus, port, insertion);
                }
            }
            ConfigField::Enabled | ConfigField::Channels => {
                if let Some(value) = value {
                    let channels = match field {
                        ConfigField::Channels => map_of(value),
                        _ => value.as_bool().map(|on| {
                            if on {
                                ChannelMap::AUTO
                            } else {
                                ChannelMap::NONE
                            }
                        }),
                    };

                    if let Some(channels) = channels {
                        self.global.set_bus_input_channels(bus, port, channels);
                    }
                }
            }
            _ => return false,
        }

        true
    }

    /// One effect's row: where it stands in its chain, and its parameters. See
    /// [`Raw::dispatch`].
    fn plugin(
        &self,
        host: api::ChainHost,
        id: api::PluginId,
        key: ConfigKey,
        value: Option<api::Value>,
    ) -> bool {
        let structural =
            ConfigField::from_key(&key).filter(|field| ConfigField::PLUGIN_ROW.contains(field));

        let Some(field) = structural else {
            let Some(named) = self.parameter(host, id, key) else {
                return false;
            };

            if let Some(value) = value {
                self.global.set_plugin_setting(host, id, named, value);
            }

            return true;
        };

        match field {
            ConfigField::Insertion | ConfigField::Ord => {
                if let Some(value) = value.and_then(|v| v.to_i64()) {
                    let plugins = self.global.plugins().borrow();
                    let Some(plugin) = plugins.chain(host).iter().find(|p| p.id == id) else {
                        return false;
                    };
                    let (insertion, order) = match field {
                        ConfigField::Insertion => {
                            (Insertion::from_stored(value), i64::from(plugin.order))
                        }
                        _ => (plugin.insertion, value),
                    };
                    drop(plugins);
                    self.global.set_plugin_position(host, id, insertion, order);
                }
            }
            ConfigField::Enabled => {
                if let Some(enabled) = value.and_then(|v| v.as_bool()) {
                    self.global.set_plugin_enabled(host, id, enabled);
                }
            }
            ConfigField::ChainIn | ConfigField::ChainOut => {
                let Some(value) = value else {
                    return true;
                };
                let Some(mask) = value.to_i64() else {
                    return false;
                };

                let side = match field {
                    ConfigField::ChainIn => Direction::Input,
                    _ => Direction::Output,
                };

                let wanted = mask.clamp(0, i64::from(u8::MAX)) as u8;

                let Some(standing) = self
                    .global
                    .plugins()
                    .borrow()
                    .chain(host)
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.ports.mask(side))
                else {
                    return false;
                };

                for index in 0..u8::BITS as u8 {
                    let bit = 1 << index;

                    if standing & bit == wanted & bit {
                        continue;
                    }

                    self.global
                        .set_plugin_chain_port(host, id, side, index, wanted & bit != 0);
                }
            }
            ConfigField::Name => {
                let Some(value) = value else {
                    return true;
                };
                let Some(name) = value.as_str().map(String::from) else {
                    return false;
                };

                self.global.set_plugin_name(host, id, &name);
            }
            ConfigField::PluginWidth => {
                let Some(value) = value else {
                    return true;
                };
                let Some(width) = value.to_i64() else {
                    return false;
                };

                self.global
                    .set_plugin_width(host, id, api::PluginWidth::from_stored(width));
            }
            ConfigField::ChainInChannels | ConfigField::ChainOutChannels => {
                let Some(value) = value else {
                    return true;
                };
                let Some(bits) = value.to_i64() else {
                    return false;
                };

                let side = match field {
                    ConfigField::ChainInChannels => Direction::Input,
                    _ => Direction::Output,
                };

                // One row holds every port's map on that side, so it is unpacked
                // here and written back a port at a time -- which is what the
                // protocol names.
                let wanted = api::ChainPorts::DEFAULT.from_channel_bits(side, bits);

                let declared = self
                    .global
                    .plugins()
                    .borrow()
                    .chain(host)
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.port_count(side));

                let Some(declared) = declared else {
                    return false;
                };

                for index in 0..declared {
                    self.global.set_plugin_chain_channels(
                        host,
                        id,
                        side,
                        index as u8,
                        wanted.channels(side, index),
                    );
                }
            }
            _ => return false,
        }

        true
    }

    /// The descriptor's own name for one of a plugin's parameters, when the key
    /// names one.
    fn parameter(
        &self,
        host: api::ChainHost,
        id: api::PluginId,
        key: ConfigKey,
    ) -> Option<&'static str> {
        let plugins = self.global.plugins().borrow();
        let plugin = plugins.chain(host).iter().find(|p| p.id == id)?;

        plugin
            .params()
            .iter()
            .find(|param| key.matches(param.key))
            .map(|param| param.key)
    }

    /// One lane's row. See [`Raw::dispatch`].
    fn track(&self, id: api::TrackId, key: ConfigKey, value: Option<api::Value>) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Ord => {
                if let Some(order) = value.and_then(|v| v.to_i64()) {
                    self.global.set_track_order(id, order);
                }
            }
            ConfigField::Capture => {
                if let Some(capture) = value.and_then(|v| v.to_i64()) {
                    self.global
                        .set_track_capture(id, api::TrackCapture::from_stored(capture));
                }
            }
            ConfigField::Name
            | ConfigField::Color
            | ConfigField::TextColor
            | ConfigField::Height
            | ConfigField::PlaybackInsertion
            | ConfigField::AudioLayout => {
                if let Some(value) = value {
                    self.global.set_track_config(id, key, value);
                }
            }
            ConfigField::Armed => {
                if let Some(armed) = value.and_then(|v| v.as_bool()) {
                    self.global.set_track_arm(id, armed);
                }
            }
            ConfigField::Fold => {
                if let Some(fold) = value.and_then(|v| v.to_i64()) {
                    self.global.set_track_fold(id, api::Fold::from_stored(fold));
                }
            }
            ConfigField::Gain | ConfigField::Mute | ConfigField::Solo => {
                if let Some(value) = value {
                    let tracks = self.global.tracks().borrow();

                    let Some((gain, muted, soloed)) =
                        tracks.get(&id).map(|t| (t.gain, t.muted, t.soloed))
                    else {
                        return true;
                    };

                    drop(tracks);

                    let (gain, muted, soloed) = match field {
                        ConfigField::Gain => (
                            value.as_f64().unwrap_or(f64::from(gain)) as f32,
                            muted,
                            soloed,
                        ),
                        ConfigField::Mute => (gain, value.as_bool().unwrap_or(muted), soloed),
                        _ => (gain, muted, value.as_bool().unwrap_or(soloed)),
                    };

                    self.global.set_track_state(id, gain, muted, soloed);
                }
            }
            ConfigField::Insertion | ConfigField::Channels => {
                if let Some(value) = value {
                    let tracks = self.global.tracks().borrow();

                    let Some((target, insertion, channels)) =
                        tracks.get(&id).map(|t| (t.target, t.insertion, t.channels))
                    else {
                        return true;
                    };

                    drop(tracks);

                    let (insertion, channels) = match field {
                        ConfigField::Insertion => {
                            (insertion_of(value).unwrap_or(insertion), channels)
                        }
                        _ => (insertion, map_of(value).unwrap_or(channels)),
                    };

                    self.global.set_track_tap(id, target, insertion, channels);
                }
            }
            ConfigField::FeedInsertion => {
                if let Some(insertion) = value.and_then(insertion_of) {
                    let tracks = self.global.tracks().borrow();
                    let feed = tracks.get(&id).and_then(|t| t.feed);
                    drop(tracks);

                    let Some(feed) = feed else {
                        return true;
                    };

                    self.global
                        .set_track_feed(id, Some(api::TrackFeed { insertion, ..feed }));
                }
            }
            _ => return false,
        }

        true
    }

    /// One of the three values a fader carries, sent as the three the request
    /// takes.
    fn fader(
        &self,
        target: api::ControlTarget,
        fader: crate::state::Fader,
        field: ConfigField,
        value: &api::Value,
    ) {
        let (gain, mute, solo) = match field {
            ConfigField::Gain => (
                value.as_f64().unwrap_or(f64::from(fader.gain)) as f32,
                fader.mute,
                fader.solo,
            ),
            ConfigField::Mute => (
                fader.gain,
                value.as_bool().unwrap_or(fader.mute),
                fader.solo,
            ),
            _ => (
                fader.gain,
                fader.mute,
                value.as_bool().unwrap_or(fader.solo),
            ),
        };

        self.global.update_state(target, gain, mute, solo);
    }
}

/// **The control a stored row is the value of**, where it is one: a strip's
/// gain is the `gain` row of its port, an effect's switch the `enabled` row of
/// the effect. Only a control the desk can actually read is answered, so a row
/// that only shares a control's name (a DCA has no trim) gives nothing.
pub(crate) fn control_of(
    global: &Global,
    l10n: &Phrases,
    target: api::RawTarget,
    key: ConfigKey,
) -> Option<ControlAddress> {
    use api::RawTarget as T;

    let field = match key.as_slice() {
        [ConfigSegment::Field(field)] => Some(*field),
        _ => None,
    };

    let strip = |strip: ControlStrip| {
        let control = match field? {
            ConfigField::Gain => StripControl::Gain,
            ConfigField::Mute => StripControl::Mute,
            ConfigField::Solo => StripControl::Solo,
            ConfigField::Trim => StripControl::Trim,
            ConfigField::OutputGain => StripControl::OutputGain,
            ConfigField::Balance => StripControl::Balance,
            ConfigField::Analyze => StripControl::Analyze,
            ConfigField::Monitor => StripControl::Monitor,
            _ => return None,
        };

        Some(ControlAddress::Strip { strip, control })
    };

    let address = match target {
        T::Port { id } => strip(ControlStrip::Port {
            direction: global.ports().borrow().get(&id)?.direction,
            port: id,
        })?,
        T::Bus { id } => strip(ControlStrip::Bus { bus: id })?,
        T::Dca { id } => strip(ControlStrip::Dca { dca: id })?,
        T::Send { bus, port } => strip(ControlStrip::Send { bus, port })?,
        T::Track { id } => ControlAddress::Track {
            track: id,
            control: match field? {
                ConfigField::Armed => TrackControl::Arm,
                ConfigField::Gain => TrackControl::Gain,
                ConfigField::Mute => TrackControl::Mute,
                ConfigField::Solo => TrackControl::Solo,
                _ => return None,
            },
        },
        T::Plugin { host, id } if field == Some(ConfigField::Enabled) => ControlAddress::Plugin {
            host,
            plugin: id,
            control: PluginControl::Enabled,
        },
        T::Plugin { host, id } => ControlAddress::Param {
            host,
            plugin: id,
            key,
        },
        _ => return None,
    };

    address.read(global, l10n).is_some().then_some(address)
}

fn kind_of(value: api::Value) -> Option<Kind> {
    Some(Kind::from_stored(value.to_i64()?))
}

/// A stored tap point, read the way the loader reads one.
fn insertion_of(value: api::Value) -> Option<Insertion> {
    Some(Insertion::from_stored(value.to_i64()?))
}

/// A stored channel map, read the way the loader reads one.
fn map_of(value: api::Value) -> Option<ChannelMap> {
    Some(ChannelMap::from_bits(u16::try_from(value.to_i64()?).ok()?))
}

/// What hovering a delete press says it does.
fn removal_hint(removal: api::RawRemoval) -> &'static str {
    match removal {
        api::RawRemoval::Remove => "raw-remove-hint",
        api::RawRemoval::Reset => "raw-reset-hint",
    }
}

/// What confirming a delete costs, which is the one thing the two kinds differ
/// in.
fn removal_cost(removal: api::RawRemoval) -> &'static str {
    match removal {
        api::RawRemoval::Remove => "raw-remove-cost",
        api::RawRemoval::Reset => "raw-reset-cost",
    }
}

/// What the window says about the rows it is showing.
fn hint_of(target: api::RawTarget) -> &'static str {
    match target {
        api::RawTarget::Global => "raw-global-hint",
        api::RawTarget::Session => "raw-session-hint",
        _ => "raw-thing-hint",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A strip's stored control rows answer with the control they hold**,
    /// and every other row, or a strip the desk does not have, with nothing.
    #[test]
    fn a_stored_row_names_the_control_it_holds() {
        let global = Global::new(crate::error::ErrorSink::new(Callback::noop()));
        let l10n = crate::l10n::phrases(api::Locale::EN_US);
        crate::components::address_field::tests::add_port(&global, 7, "Kick");

        let port = api::RawTarget::Port {
            id: api::PortId::new(7),
        };

        let gain = control_of(&global, &l10n, port, ConfigField::Gain.key());

        assert_eq!(
            gain,
            Some(ControlAddress::Strip {
                strip: ControlStrip::Port {
                    direction: Direction::Input,
                    port: api::PortId::new(7),
                },
                control: StripControl::Gain,
            })
        );

        assert_eq!(
            control_of(&global, &l10n, port, ConfigField::Name.key()),
            None
        );

        let gone = api::RawTarget::Port {
            id: api::PortId::new(8),
        };

        assert_eq!(
            control_of(&global, &l10n, gone, ConfigField::Gain.key()),
            None
        );
    }

    fn raw() -> Raw {
        let global = Global::new(crate::error::ErrorSink::new(Callback::noop()));
        Raw {
            _ports: global.on_ports(Callback::noop()),
            _buses: global.on_buses(Callback::noop()),
            _dcas: global.on_dcas(Callback::noop()),
            _tracks: global.on_tracks(Callback::noop()),
            _plugins: global.on_plugins(Callback::noop()),
            _config: global.on_config(Callback::noop()),
            _sessions: global.on_sessions(Callback::noop()),
            _connection: global.on_connection(Callback::noop()),
            global,
            _global_handle: None,
            l10n: crate::l10n::phrases(api::Locale::EN_US),
            _l10n_handle: None,
            entries: Vec::new(),
            addresses: BTreeMap::new(),
            present: true,
            asked: false,
            waiting: false,
            owed: false,
            drafts: BTreeMap::new(),
            expanded: BTreeSet::new(),
            as_json: BTreeSet::new(),
            armed: None,
            remove_anchor: NodeRef::default(),
        }
    }

    /// **A stored value that does not fit its control opens as raw JSON**, and
    /// the row goes back to its control only once what is in it fits. A row
    /// with no schema entry has no control to go to.
    #[test]
    fn a_misfit_opens_as_json_and_returns_once_it_fits() {
        let mut raw = raw();
        let target = api::RawTarget::Session;
        let key = ConfigField::Name.key();
        let layout = ConfigField::Layout.key();

        raw.entries = vec![
            api::RawEntry {
                key,
                value: api::Value::i64(5),
            },
            api::RawEntry {
                key: layout,
                value: api::Value::from(true),
            },
        ];

        let shape = |raw: &Raw| {
            let shape = raw.shape(target, key).unwrap();
            (shape.json, shape.typeable, shape.misfit)
        };

        assert!(raw.shape(target, layout).is_none());
        assert!(!raw.switch_mode(target, layout));

        assert_eq!(shape(&raw), (true, false, true));
        assert!(
            !raw.switch_mode(target, key),
            "nothing the control can show"
        );

        raw.edit(key, String::from("\"Kick\""), false);
        assert_eq!(shape(&raw), (true, true, true), "text typed stays text");
        assert!(raw.switch_mode(target, key));
        assert_eq!(shape(&raw), (false, true, true));
        assert!(raw.switch_mode(target, key));
        assert_eq!(shape(&raw), (true, true, true));

        raw.drafts.clear();
        raw.as_json.clear();
        raw.entries[0].value = api::Value::from(String::from("Kick"));
        assert_eq!(shape(&raw), (false, true, false));

        raw.edit(key, String::from("\"Snare\""), true);
        assert_eq!(shape(&raw), (false, true, false));
    }

    /// **A graph link's form edits the row's draft**, keeping it on its form,
    /// and what a switched-away variant left is dropped only as it is saved.
    #[test]
    fn a_form_edit_drafts_and_saves_the_variant_alone() {
        let mut raw = raw();
        let target = api::RawTarget::Port {
            id: api::PortId::new(1),
        };
        let key = api::graph_link_key(api::GraphLinkId::new(1));

        raw.entries = vec![api::RawEntry {
            key,
            value: api::value_from_json(
                r#"{"version":2,"direction":"in","enabled":true,"exclusive":false,"rule":{"type":"eq","property":"node.name","value":"Kick"},"target":{"type":"port","channel":0}}"#,
            )
            .unwrap(),
        }];

        let shape = raw.shape(target, key).unwrap();
        assert!(shape.typed.control.is_form());
        assert_eq!((shape.json, shape.misfit), (false, false));

        let pick = Patch {
            path: vec![form::Step::Field(String::from("rule"))],
            edit: form::Edit::Variant {
                tag: String::from("type"),
                name: String::from("set"),
                fill: Vec::new(),
            },
        };

        assert!(raw.patch(target, key, &pick));
        let draft = raw.drafts.get(&key).unwrap();
        assert!(draft.typed);
        assert!(draft.text.contains(r#""value":"Kick""#));
        assert!(!raw.shape(target, key).unwrap().json);

        let saved = raw.saved(target, key, api::value_from_json(&draft.text).unwrap());
        let saved = saved.to_json().unwrap();
        assert!(
            saved.contains(r#""rule":{"type":"set","property":"node.name"}"#),
            "{saved}"
        );
    }

    #[test]
    fn rows_that_say_what_a_thing_is_offer_no_delete() {
        let mut raw = raw();
        let port = api::RawTarget::Port {
            id: api::PortId::new(1),
        };

        for field in [
            ConfigField::Kind,
            ConfigField::Ord,
            ConfigField::Channel,
            ConfigField::Device,
            ConfigField::Controller,
            ConfigField::ControllerManaged,
        ] {
            assert_eq!(port.removal(&field.key()), None, "{field:?}");
            assert!(!raw.arm(port, Some(field.key())), "{field:?} armed");
            assert_eq!(raw.armed, None);
        }

        for (target, fields) in [
            (
                api::RawTarget::BusOutput {
                    bus: api::BusId::new(1),
                    port: api::PortId::new(1),
                },
                ConfigField::BUS_OUTPUT_ROW.as_slice(),
            ),
            (
                api::RawTarget::DirectOut {
                    from: api::PortId::new(1),
                    to: api::PortId::new(2),
                },
                ConfigField::DIRECT_OUT_ROW.as_slice(),
            ),
            (
                api::RawTarget::Recording {
                    id: api::RecordingId::new(1),
                },
                ConfigField::RECORDING_ROW.as_slice(),
            ),
        ] {
            for field in fields {
                assert_eq!(target.removal(&field.key()), None, "{target:?} {field:?}");
            }
        }

        assert_eq!(
            port.removal(&ConfigField::Color.key()),
            Some(api::RawRemoval::Remove)
        );
        assert_eq!(
            port.removal(&ConfigField::Gain.key()),
            Some(api::RawRemoval::Reset)
        );
    }

    #[test]
    fn a_port_offers_no_delete_for_the_other_sides_settings() {
        let mut raw = raw();
        let input = api::PortId::new(1);
        let output = api::PortId::new(2);

        for (id, direction) in [(input, Direction::Input), (output, Direction::Output)] {
            let mut ports = raw.global.ports().borrow_mut();
            let crate::state::Entry::Vacant(entry) = ports.entry(id) else {
                unreachable!()
            };

            entry.insert(crate::state::Port {
                direction,
                id,
                order: 0,
                name: String::new(),
                channel: api::Channel::default(),
                kind: Kind::Stereo,
                midi_enabled: false,
                carries: api::Carries::configured(Kind::Stereo, false),
                style: api::Style::default(),
                controllers: Vec::new(),
                analyze: false,
                meter: Insertion::PostFaderEffects,
                trim: 1.0,
                output_gain: 1.0,
                output_delay: 0,
                report_latency: None,
                auto_output_delay: false,
                polarity: Polarity::FLAT,
                balance: 0.0,
                monitor: false,
                connected: true,
                disconnectable: false,
                record: false,
                fader: crate::state::Fader {
                    gain: 1.0,
                    mute: false,
                    solo: false,
                },
                desktop: false,
                device: false,
                app_hold: api::AppHold::Suggest,
                width: api::STRIP_UNITS,
                layout: None,
                outputs: Default::default(),
            });
        }

        let input = api::RawTarget::Port { id: input };
        let output = api::RawTarget::Port { id: output };

        for field in [
            ConfigField::OutputGain,
            ConfigField::OutputDelay,
            ConfigField::AutoOutputDelay,
            ConfigField::ReportLatency,
            ConfigField::Monitor,
        ] {
            assert_eq!(raw.removal(input, field.key()), None, "input {field:?}");
            assert!(!raw.arm(input, Some(field.key())), "input {field:?} armed");
            assert!(
                raw.removal(output, field.key()).is_some(),
                "output {field:?}"
            );
        }

        for field in [ConfigField::Trim, ConfigField::Polarity] {
            assert_eq!(raw.removal(output, field.key()), None, "output {field:?}");
            assert!(raw.removal(input, field.key()).is_some(), "input {field:?}");
        }

        for field in [ConfigField::Gain, ConfigField::Color, ConfigField::Balance] {
            assert!(raw.removal(input, field.key()).is_some(), "input {field:?}");
            assert!(
                raw.removal(output, field.key()).is_some(),
                "output {field:?}"
            );
        }
    }

    #[test]
    fn a_delete_asks_before_it_sends() {
        let mut raw = raw();
        let target = api::RawTarget::Global;
        let key = ConfigField::Layout.key();
        raw.global
            .configs()
            .borrow_mut()
            .insert(key, api::Value::from(true));
        let stored = |raw: &Raw| raw.global.configs().borrow().contains_key(&key);

        assert!(raw.arm(target, Some(key)));
        assert!(stored(&raw), "arming sent the delete");

        assert!(raw.arm(target, None));
        assert!(!raw.confirmed(target, key), "a cancelled delete was sent");
        assert!(stored(&raw));

        assert!(raw.arm(target, Some(key)));
        assert!(raw.confirmed(target, key));
        assert!(!stored(&raw), "the confirmed delete was not sent");
        assert_eq!(raw.armed, None);
    }

    #[test]
    fn send_plugin_and_track_rows_offer_their_save_action() {
        let raw = raw();
        let host = api::ChainHost::Bus {
            id: api::BusId::new(1),
        };
        let rows = [
            (
                api::RawTarget::Send {
                    bus: api::BusId::new(1),
                    port: api::PortId::new(1),
                },
                ConfigField::SEND_ROW.as_slice(),
            ),
            (
                api::RawTarget::Plugin {
                    host,
                    id: api::PluginId::new(1),
                },
                ConfigField::PLUGIN_ROW.as_slice(),
            ),
            (
                api::RawTarget::Track {
                    id: api::TrackId::new(1),
                },
                ConfigField::TRACK_ROW.as_slice(),
            ),
        ];
        let mut readonly = Vec::new();
        for (target, fields) in rows {
            for field in fields {
                if !raw.settable(target, field.key()) {
                    readonly.push(format!("{target:?}: {field:?}"));
                }
            }
        }
        assert!(
            readonly.is_empty(),
            "stored rows have no save action: {readonly:?}"
        );
    }

    #[test]
    fn plugin_rows_write_settings_and_move_to_stored_positions() {
        let raw = raw();
        let host = api::ChainHost::Bus {
            id: api::BusId::new(1),
        };
        let id = api::PluginId::new(1);
        let target = api::RawTarget::Plugin { host, id };
        for (index, insertion) in [
            Insertion::PreFader,
            Insertion::PreFader,
            Insertion::PostFader,
        ]
        .into_iter()
        .enumerate()
        {
            raw.global.plugins().borrow_mut().update(
                host,
                crate::state::Plugin {
                    id: api::PluginId::new(index as u64 + 1),
                    kind: api::PluginKind::Eq,
                    name: String::new(),
                    insertion,
                    order: index as u32,
                    enabled: true,
                    width: api::PluginWidth::FOLLOW,
                    settings: BTreeMap::new(),
                    keys: Vec::new(),
                    ports: api::ChainPorts::DEFAULT,
                    taps: Vec::new(),
                },
            );
        }
        let write =
            |field: ConfigField, value| assert!(raw.dispatch(target, field.key(), Some(value)));
        write(ConfigField::Name, api::value_of(&"Raw EQ").unwrap());
        write(ConfigField::PluginWidth, api::Value::i64(1));
        write(ConfigField::Enabled, api::Value::from(false));
        for field in [
            ConfigField::ChainIn,
            ConfigField::ChainOut,
            ConfigField::ChainInChannels,
            ConfigField::ChainOutChannels,
        ] {
            let bits = match field {
                ConfigField::ChainInChannels | ConfigField::ChainOutChannels => {
                    i64::from(ChannelMap::NONE.to_bits())
                }
                _ => 0,
            };
            write(field, api::Value::i64(bits));
        }
        {
            let plugins = raw.global.plugins().borrow();
            let plugin = plugins.chain(host).iter().find(|p| p.id == id).unwrap();
            assert_eq!(plugin.name, "Raw EQ");
            assert_eq!(plugin.width, api::PluginWidth::fixed(1));
            assert!(!plugin.enabled);
            for side in [Direction::Input, Direction::Output] {
                assert_eq!(plugin.ports.mask(side), 0);
                assert_eq!(plugin.ports.channels(side, 0), ChannelMap::NONE);
            }
        }
        let standing = || {
            raw.global
                .plugins()
                .borrow()
                .chain(host)
                .iter()
                .map(|p| (p.id, p.insertion, p.order))
                .collect::<Vec<_>>()
        };
        let ids = |values: Vec<_>| values.into_iter().map(|(id, _, _)| id).collect::<Vec<_>>();
        let one = api::PluginId::new(1);
        let two = api::PluginId::new(2);
        let three = api::PluginId::new(3);
        write(ConfigField::Ord, api::Value::i64(1));
        assert_eq!(ids(standing()), [two, one, three]);
        write(ConfigField::Ord, api::Value::i64(i64::MAX));
        assert_eq!(
            ids(standing()),
            [two, one, three],
            "ord stays on its fader side"
        );
        write(
            ConfigField::Insertion,
            api::Value::i64(Insertion::PostFaderEffects.to_stored()),
        );
        assert_eq!(standing()[1], (one, Insertion::PostFader, 1));
        write(ConfigField::Ord, api::Value::i64(i64::MAX));
        assert_eq!(ids(standing()), [two, three, one]);
        write(
            ConfigField::Insertion,
            api::Value::i64(Insertion::PreFaderEffects.to_stored()),
        );
        assert_eq!(standing()[1], (one, Insertion::PreFader, 1));
        write(ConfigField::Ord, api::Value::i64(-99));
        assert_eq!(ids(standing()), [one, two, three]);
        assert_eq!(
            standing().iter().map(|p| p.2).collect::<Vec<_>>(),
            [0, 1, 2]
        );
    }

    #[test]
    fn track_rows_write_capture_and_renumber_lanes() {
        let raw = raw();
        for order in 0..3 {
            let id = api::TrackId::new(u64::from(order) + 1);
            let mut tracks = raw.global.tracks().borrow_mut();
            let crate::state::Entry::Vacant(entry) = tracks.entry(id) else {
                unreachable!()
            };
            entry.insert(crate::state::Track {
                id,
                order,
                name: String::new(),
                style: Default::default(),
                target: None,
                insertion: Insertion::PreFader,
                playback_insertion: Insertion::PreFader,
                audio_layout: api::TrackAudioLayout::MISSING,
                channels: ChannelMap::AUTO,
                feed: None,
                fold: Default::default(),
                capture: api::TrackCapture::Both,
                armed: false,
                gain: 1.0,
                muted: false,
                soloed: false,
                height: 0,
                snippets: BTreeMap::new(),
            });
        }
        let id = api::TrackId::new(3);
        let target = api::RawTarget::Track { id };
        for capture in api::TrackCapture::ALL {
            assert!(raw.dispatch(
                target,
                ConfigField::Capture.key(),
                Some(api::Value::i64(capture.to_stored()))
            ));
            assert_eq!(
                raw.global.tracks().borrow().get(&id).unwrap().capture,
                capture
            );
        }
        let order = || {
            raw.global
                .tracks()
                .borrow()
                .values()
                .map(|t| (t.id, t.order))
                .collect::<Vec<_>>()
        };
        assert!(raw.dispatch(target, ConfigField::Ord.key(), Some(api::Value::i64(-99))));
        assert_eq!(
            order(),
            [
                (id, 0),
                (api::TrackId::new(1), 1),
                (api::TrackId::new(2), 2)
            ]
        );
        assert!(raw.dispatch(
            target,
            ConfigField::Ord.key(),
            Some(api::Value::i64(i64::MAX))
        ));
        assert_eq!(
            order(),
            [
                (api::TrackId::new(1), 0),
                (api::TrackId::new(2), 1),
                (id, 2)
            ]
        );
    }
}
