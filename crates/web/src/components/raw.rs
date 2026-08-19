//! Every setting of one thing exactly as it is stored: the key it is keyed by,
//! and the payload kept against it.
//!
//! **One window for every keyed table.** Everything livemix stores keyed is
//! stored the same way — `<thing>_config`, key against JSON payload — so a
//! surface that can read one of them can read all of them, and what tells them
//! apart is only which row it is aimed at ([`api::RawTarget`]). This was the
//! settings window's last page, which could only ever show the two
//! application-level scopes; a page cannot be aimed at a strip, and a strip is
//! the thing whose stored form is most often worth looking at.
//!
//! **What is shown comes from the server and what is written goes through the
//! ordinary doors.** The rows are *asked for* rather than derived from the model
//! this browser holds, because the whole point of the window is to answer what
//! livemix has written down rather than what it is doing — the two disagreeing
//! is exactly the case somebody opens this for. A save, though, is the same
//! request the control that owns the setting sends: gain goes through
//! `update_state` and not through a second door that would skip the
//! exclusive-solo rule and the lock-free mirror the audio thread reads.
//!
//! So a save is followed by an ask, and the row then shows what the server made
//! of it. That is a feature rather than a round trip nobody wanted: a payload of
//! the wrong shape leaves the stored value standing, and the row says so by
//! going back to it.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use api::{ChannelMap, ConfigField, ConfigKey, Insertion, Kind, Polarity, ValueExt};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::{HtmlInputElement, HtmlTextAreaElement};
use yew::prelude::*;

use crate::Global;
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{Conflict, Mistake};

/// The shortest and tallest a payload's block is drawn at. Short enough that an
/// expanded row does not take the window over, tall enough that expanding one is
/// worth doing.
const MIN_AREA_ROWS: usize = 4;
const MAX_AREA_ROWS: usize = 24;

/// A stored payload laid out to be read.
///
/// What will not parse is handed back unchanged: it is a draft part-way through
/// being typed, and replacing what somebody is writing with an error message is
/// not an improvement on showing them what they wrote.
///
/// Laid out over the *text* rather than by re-encoding the value, because the
/// two are not the same document: musli writes a value the shortest way it can,
/// and what is on screen here is the row as the column holds it.
fn pretty(payload: &str) -> String {
    if api::value_from_json(payload).is_none() {
        return payload.to_owned();
    }

    let mut out = String::with_capacity(payload.len() * 2);
    let mut depth = 0usize;
    let mut chars = payload.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            // Copied across whole, escapes included: a brace inside a string is
            // a character and not a nesting.
            '"' => {
                out.push(c);
                let mut escaped = false;

                for c in chars.by_ref() {
                    out.push(c);

                    if escaped {
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == '"' {
                        break;
                    }
                }
            }
            '{' | '[' => {
                out.push(c);

                // An empty container stays on its line: two lines saying nothing
                // are not easier to read than `{}`.
                if chars.peek() == Some(&closer(c)) {
                    out.push(closer(c));
                    chars.next();
                    continue;
                }

                depth += 1;
                indent(&mut out, depth);
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                indent(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                indent(&mut out, depth);
            }
            ':' => out.push_str(": "),
            _ => out.push(c),
        }
    }

    out
}

/// The bracket that closes the one given.
fn closer(open: char) -> char {
    if open == '{' { '}' } else { ']' }
}

/// Break the line and stand the next one out to `depth`.
fn indent(out: &mut String, depth: usize) {
    out.push('\n');

    for _ in 0..depth {
        out.push_str("  ");
    }
}

/// How tall the block holding `value` is drawn: enough for what is in it,
/// within what one row may take of the window.
fn area_rows(value: &str) -> usize {
    value.lines().count().clamp(MIN_AREA_ROWS, MAX_AREA_ROWS)
}

/// A stored payload part-way through being typed.
///
/// It carries what it was started *from* as well as what is in the field, which
/// is the whole of how a conflict is noticed: this is the one surface where two
/// browsers edit the same text, and everywhere else in livemix an edit is a
/// control whose last mover wins. Here the last mover would silently throw away
/// a payload somebody was part-way through writing, so the two answers are put
/// side by side and somebody says which wins.
struct Draft {
    /// What is in the field.
    text: String,
    /// What was stored when the first character was typed. A payload that no
    /// longer matches this is one somebody else wrote in the meantime.
    base: String,
}

pub(crate) enum Msg {
    SetL10n(L10n),
    /// Something that could have moved this row moved. Nothing is read from the
    /// model here: it is the *ask* that answers, and this only says one is owed.
    Stale,
    /// What the server holds, or `None` where the thing being asked about is not
    /// there at all.
    Entries(Option<Vec<api::RawEntry>>),
    /// A stored payload is being typed. Held as a draft rather than written, so
    /// that the states a payload passes through on the way to being valid JSON
    /// are not each sent and dropped.
    Edit(ConfigKey, String),
    /// Write the draft. Asked for by a press and by nothing else; see
    /// [`Raw::row`].
    Save(ConfigKey),
    /// Give the draft up and show what is stored. Also how a conflict is
    /// resolved in favour of the other browser: what it wrote is what the row
    /// goes back to showing.
    Revert(ConfigKey),
    /// Resolve a conflict the other way: keep what is being typed, against the
    /// value that arrived under it. Nothing is written; the draft is simply no
    /// longer in conflict, so it can be saved.
    Override(ConfigKey),
    /// Show a payload as a pretty-printed block rather than as one line, or put
    /// it back.
    Expand(ConfigKey),
    /// Forget the setting entirely, which only the two application-level scopes
    /// have a meaning for.
    Remove(ConfigKey),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Which row is being read. The window's identity rather than a setting
    /// inside it, so a press naming another thing is this window navigating.
    pub(crate) target: api::RawTarget,
}

pub(crate) struct Raw {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Everything this window watches. It watches all of it rather than the part
    /// its target belongs to, because the target is a prop and the listeners are
    /// made once: which of them matters is decided when one fires, by
    /// [`Raw::concerns`].
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    _tracks: Listener<Change<api::TrackId>>,
    _plugins: Listener<Change<api::ChainHost>>,
    _config: Listener<Change<ConfigKey>>,
    _sessions: Listener<()>,
    _connection: Listener<()>,
    /// What the server last answered, and whether the thing is there at all.
    entries: Vec<api::RawEntry>,
    present: bool,
    /// Whether the first answer has arrived. An empty table and a table that has
    /// not been asked for yet are not the same thing to draw.
    asked: bool,
    /// Whether an ask is in flight, and whether another is owed.
    ///
    /// A fader drag moves the model as fast as the pointer, and every one of
    /// those is a row of this window: without this, a drag with the window open
    /// is one request per frame. Coalesced, it is one in flight and one more
    /// when it lands.
    waiting: bool,
    owed: bool,
    /// Stored payloads part-way through being typed, by key.
    ///
    /// Transient, like `Rules::drafts` and for the same reason: this is what is
    /// being typed rather than what is set, and a half-written payload that
    /// outlived the window it was typed in would come back looking like a
    /// setting.
    drafts: BTreeMap<ConfigKey, Draft>,
    /// The rows showing their payload as a pretty-printed block.
    ///
    /// Kept here rather than in the row, because a row is a function of what was
    /// answered and this is a fact about how it is being *looked at*, and
    /// because a stored payload is a single line of JSON that is nearly always
    /// wider than the field it is in.
    expanded: BTreeSet<ConfigKey>,
}

impl Component for Raw {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        // One callback each rather than one cloned, because a topic carries what
        // moved and the topics carry different things; none of them is read
        // here, since it is the *ask* that answers.
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Stale));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Stale));
        let _dcas = global.on_dcas(ctx.link().callback(|_| Msg::Stale));
        let _tracks = global.on_tracks(ctx.link().callback(|_| Msg::Stale));
        let _plugins = global.on_plugins(ctx.link().callback(|_| Msg::Stale));
        let _config = global.on_config(ctx.link().callback(|_| Msg::Stale));
        let _sessions = global.on_sessions(ctx.link().callback(|()| Msg::Stale));
        // A socket that has just come up has answered nothing, and the ask that
        // was made while it was down went nowhere.
        let _connection = global.on_connection(ctx.link().callback(|()| Msg::Stale));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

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
            present: true,
            asked: false,
            waiting: false,
            owed: false,
            drafts: BTreeMap::new(),
            expanded: BTreeSet::new(),
        };

        this.ask(ctx);
        this
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Props) -> bool {
        if ctx.props().target == old.target {
            return false;
        }

        // A different row is a different set of keys, so nothing being typed
        // over the old one has anywhere to go.
        self.drafts.clear();
        self.expanded.clear();
        self.entries.clear();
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

                if std::mem::take(&mut self.owed) {
                    self.ask(ctx);
                }

                true
            }
            Msg::Edit(key, text) => {
                let base = self.stored(key).unwrap_or_default();

                match self.drafts.entry(key) {
                    // What the draft was started from is captured once, at the
                    // first character. Re-reading it on every keystroke would be
                    // reading the value a conflict is measured against *after*
                    // the conflict arrived, which is a conflict nothing can ever
                    // notice.
                    Entry::Vacant(e) => {
                        e.insert(Draft { text, base });
                    }
                    Entry::Occupied(e) => e.into_mut().text = text,
                }

                // Rendered, so that the marks beside the field and the state of
                // the save button answer the keystroke that made them true
                // rather than whatever renders next, which, on a window nothing
                // else is moving, may be nothing at all.
                //
                // Safe because the value about to be rendered *is* what the
                // field holds: Yew refreshes an input's value from the DOM
                // before writing it and skips the write when the two agree, so
                // there is nothing to put the caret back to the end of.
                true
            }
            Msg::Save(key) => {
                let Some(draft) = self.drafts.get(&key) else {
                    return false;
                };

                // Neither refusal is reported from here: both are already on the
                // row, as the mark that says why the button is disabled. This is
                // what makes the mark the only explanation there is, rather than
                // one of two that can disagree.
                let Some(value) = api::value_from_json(&draft.text) else {
                    return false;
                };

                if self.conflict(key, draft) {
                    return false;
                }

                if !self.write(ctx, key, value) {
                    return false;
                }

                self.drafts.remove(&key);

                // The row goes back to showing what is stored, and what is
                // stored is what the server made of the write rather than what
                // was typed.
                self.ask(ctx);
                true
            }
            Msg::Revert(key) => self.drafts.remove(&key).is_some(),
            // The other answer to the same question. Only the base moves: what
            // is in the field is what somebody typed and is not this window's to
            // rewrite, and with the base caught up there is nothing left in the
            // way of saving it.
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
            Msg::Remove(key) => {
                let Some(scope) = ctx.props().target.scope() else {
                    return false;
                };

                self.drafts.remove(&key);
                self.expanded.remove(&key);
                self.global.remove_config(key, scope);
                self.ask(ctx);
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let target = ctx.props().target;

        // A row that is not there at all is a strip somebody removed while this
        // was open, which is a different thing from a row with nothing written
        // in it and is said differently.
        if self.asked && !self.present {
            return html! {
                <p class="config-empty">{self.l10n.text("raw-gone")}</p>
            };
        }

        let rows = self.entries.iter().map(|entry| self.row(ctx, entry));

        html! {
            <div class="form">
                <span class="form-hint">{self.l10n.text(hint_of(target))}</span>

                <div class="data-table actionable form-wide" data-test="raw-table">
                    if self.asked && self.entries.is_empty() {
                        <span class="data-empty">{self.l10n.text("raw-empty")}</span>
                    } else {
                        { for rows }
                    }
                </div>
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
    ///
    /// As its JSON rather than as the value, because that is what the row draws
    /// and what a draft is compared against — and because two values are never
    /// compared for equality: what a payload *says* is the question here, and
    /// JSON is the one written form both ends agree on.
    fn stored(&self, key: ConfigKey) -> Option<String> {
        self.entries
            .iter()
            .find(|entry| entry.key == key)?
            .value
            .to_json()
    }

    /// Whether what is stored has moved since this draft was started.
    ///
    /// The comparison is against the payload the draft *began* from rather than
    /// against the draft itself: what matters is not that the two texts differ
    /// (of course they do, somebody is typing) but that the value being typed
    /// over is no longer the one that was on screen when they started.
    fn conflict(&self, key: ConfigKey, draft: &Draft) -> bool {
        self.stored(key).unwrap_or_default() != draft.base
    }

    /// One stored setting: what it is keyed by, what is kept against it, and
    /// what can be done about it.
    ///
    /// What is in the field is the *draft* where one is being typed and the
    /// stored payload otherwise. Typing does not write: a payload is edited a
    /// character at a time and most of the intermediate states are not JSON at
    /// all, so a write per keystroke would be a stream of values the server
    /// drops, ending in one it keeps.
    ///
    /// **Saving is a press, and nothing else is.** A payload is read and thought
    /// about before it is stored, and a field you can lose an arrangement out of
    /// by tabbing past it is one nobody can use to look at what is there. The
    /// two marks beside the field are the two reasons the press does nothing,
    /// said where the press is rather than after it.
    fn row(&self, ctx: &Context<Self>, entry: &api::RawEntry) -> Html {
        let target = ctx.props().target;
        let key = entry.key;
        let payload = entry.value.to_json().unwrap_or_default();
        let link = ctx.link();
        let draft = self.drafts.get(&key);
        let expanded = self.expanded.contains(&key);

        // A payload is stored as one line, which is how it should be stored and
        // not how it can be read. Expanding is therefore a way of *looking* at
        // one: what is shown is laid out, and what is saved is compact again.
        let value = match draft {
            Some(draft) => draft.text.clone(),
            None if expanded => pretty(&payload),
            None => payload,
        };

        // **A setting with no door is drawn as a reading.** Every write here
        // goes through the request the control that owns the setting sends, and
        // some of what is stored has no such request: a lane's position in its
        // run is a drag, a recording's length is however much audio reached the
        // disk. A field that swallowed what was typed into it would be worse
        // than one that says it cannot be typed in.
        let settable = self.settable(target, key);

        // Refused before it is sent rather than after. The server drops a
        // payload that is not JSON without saying so, so the row would simply
        // stay as it was: a field that quietly forgets what was typed into it.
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

        // Escape abandons, as it does in every field in the application, and
        // Enter stores, the same press the save button is, said with the hands
        // already on the keys.
        //
        // Plain Enter only in the one-line field, where it is what submitting
        // *is*. The expanded block is a payload laid out over several lines and
        // Enter is one of the characters in it, so there it takes the modifier a
        // multi-line field takes everywhere else.
        let onkeydown = link.batch_callback(move |e: KeyboardEvent| {
            if e.key() == "Escape" {
                return Some(Msg::Revert(key));
            }

            if e.key() != "Enter" || (expanded && !e.ctrl_key() && !e.meta_key()) {
                return None;
            }

            // Or the keystroke that stored the payload also writes a newline
            // into the field it was stored from.
            e.prevent_default();
            Some(Msg::Save(key))
        });

        let rows = area_rows(&value).to_string();
        let removable = target.scope().is_some();

        html! {
            <div class="data-row" key={key.to_string()}>
                <div class="data-key" data-test="raw-key">{key.to_string()}</div>
                <div class="data-value data-edit">
                    if expanded {
                        <textarea
                            class={classes!("data-input", "data-area", (!valid).then_some("invalid"))}
                            data-test="raw-value"
                            rows={rows}
                            value={value}
                            readonly={!settable}
                            oninput={onarea}
                            onkeydown={onkeydown}
                        />
                    } else {
                        <input
                            type="text"
                            class={classes!("data-input", (!valid).then_some("invalid"))}
                            data-test="raw-value"
                            value={value}
                            readonly={!settable}
                            oninput={oninput}
                            onkeydown={onkeydown}
                        />
                    }

                    if !valid {
                        <Mistake text={self.l10n.text("raw-invalid")} />
                    }

                    if conflict {
                        <Conflict text={self.l10n.text("raw-conflict")} />
                    }
                </div>

                // More than one thing can be done to a row, so the column holds
                // a run of them rather than one button: the grid gives this
                // column what it needs and every row's buttons line up whether
                // or not a row is offering all of them.
                <div class="data-actions">
                    <button
                        type="button"
                        class="data-action"
                        data-test="raw-expand"
                        title={self.l10n.text(if expanded { "raw-collapse-hint" } else { "raw-expand-hint" })}
                        onclick={link.callback(move |_: MouseEvent| Msg::Expand(key))}
                    >
                        <span class={classes!(
                            "icon",
                            if expanded { "arrows-pointing-in" } else { "arrows-pointing-out" }
                        )} />
                    </button>

                    // Both answers to a conflict, side by side, because there is
                    // no default one: taking theirs loses what was typed and
                    // keeping ours loses what they wrote, and only the person
                    // looking at both knows which of those is the mistake.
                    if conflict {
                        <button
                            type="button"
                            class="data-action"
                            data-test="raw-accept"
                            title={self.l10n.text("raw-accept-hint")}
                            onclick={link.callback(move |_: MouseEvent| Msg::Revert(key))}
                        >
                            <span class="icon arrow-down-tray" />
                        </button>

                        <button
                            type="button"
                            class="data-action"
                            data-test="raw-override"
                            title={self.l10n.text("raw-override-hint")}
                            onclick={link.callback(move |_: MouseEvent| Msg::Override(key))}
                        >
                            <span class="icon arrow-up-tray" />
                        </button>
                    }

                    // Shown even when it cannot be pressed, rather than
                    // withheld: a row being edited has somewhere the change is
                    // going, and a button that has gone is one you look for.
                    if settable {
                        <button
                            type="button"
                            class="data-action data-action-primary"
                            data-test="raw-save"
                            disabled={!savable}
                            title={self.l10n.msg("raw-save-hint", &args([("key", key.to_string())]))}
                            onclick={link.callback(move |_: MouseEvent| Msg::Save(key))}
                        >
                            <span class="icon check" />
                        </button>
                    }

                    // **Only the two application scopes have anything to
                    // remove.** Everywhere else off is a written `0` and a
                    // missing key is the default, so forgetting a row is not an
                    // edit that means anything: the next flush writes it back.
                    if removable {
                        <button
                            type="button"
                            class="data-action"
                            data-test="raw-remove"
                            title={self.l10n.msg("raw-remove-hint", &args([("key", key.to_string())]))}
                            onclick={link.callback(move |_: MouseEvent| Msg::Remove(key))}
                        >
                            <span class="icon trash" />
                        </button>
                    }
                </div>
            </div>
        }
    }

    /// Whether this window has a door onto one setting.
    ///
    /// Asked by trying it: [`Raw::write`] answers whether it wrote, so drawing
    /// the row and saving it cannot come to disagree about what is editable.
    /// Nothing is sent by asking — the probe is the value that is already there.
    fn settable(&self, target: api::RawTarget, key: ConfigKey) -> bool {
        self.dispatch(target, key, None)
    }

    /// Store one setting, reporting whether there was anywhere to put it.
    fn write(&self, ctx: &Context<Self>, key: ConfigKey, value: api::Value) -> bool {
        self.dispatch(ctx.props().target, key, Some(value))
    }

    /// The one place a stored key is turned back into the request that owns it.
    ///
    /// **Every write here is the same request the control makes.** A gain goes
    /// through `update_state` because that is what carries the exclusive-solo
    /// rule and writes the lock-free mirror the audio thread reads; a channel
    /// layout goes through `set_port_kind` because how wide a port is decides
    /// how much of the graph it occupies. A second door into either would be one
    /// that skips what the first one does.
    ///
    /// `value` is `None` for the question "is there a door", which is what the
    /// row asks to decide whether to draw a field or a reading. Both are the one
    /// match, so the two answers cannot drift.
    fn dispatch(&self, target: api::RawTarget, key: ConfigKey, value: Option<api::Value>) -> bool {
        // A rule is a whole `api::GraphLinkConfig` under `graph-link[0x1f]`, and
        // it is written by the request that owns each of its parts.
        if let api::RawTarget::Port { .. } = target
            && let Some(id) = api::graph_link_of(&key)
        {
            let Some(value) = value else {
                return true;
            };

            let Some(config) = value.decode::<api::GraphLinkConfig>() else {
                return false;
            };

            self.global.set_graph_link_rule(id, config.rule);
            self.global.set_graph_link_enabled(id, config.enabled);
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
            // A take and a recording are the two rows nothing here writes. Where
            // a take sits is a drag on the timeline and what a recording holds is
            // however much audio reached the disk — neither is a setting, and
            // there is no request that names one.
            api::RawTarget::Snippet { .. } | api::RawTarget::Recording { .. } => false,
        }
    }

    /// One port's row. See [`Raw::dispatch`].
    fn port(&self, id: api::PortId, key: ConfigKey, value: Option<api::Value>) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            // The settable half of the row, which is what `set_port_config`
            // exists for: a name, a channel, the colours, and the two questions
            // about how the strip meets the desktop.
            ConfigField::Name
            | ConfigField::Channel
            | ConfigField::Color
            | ConfigField::TextColor
            | ConfigField::Desktop
            | ConfigField::Device => {
                if let Some(value) = value {
                    self.global.set_port_config(id, key, value);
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
            // A whole mask, where the control sets one channel: this is the row
            // as it is stored, so what is typed is what is stored, and it is
            // sent as the per-channel presses that add up to it.
            ConfigField::Polarity => {
                if let Some(bits) = value.and_then(|v| v.as_i64()) {
                    let polarity = Polarity::from_bits(u32::try_from(bits).unwrap_or(0));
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
            ConfigField::SoloSafe => {
                if let Some(safe) = value.and_then(|v| v.as_bool()) {
                    self.global
                        .set_solo_safe(api::ControlTarget::Port { id }, safe);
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
            // Where a strip stands in its run is a drag, and the request that
            // carries it is a *delta*: there is nothing to hand it a position.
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
            | ConfigField::Desktop => {
                if let Some(value) = value {
                    self.global.set_bus_config(id, key, value);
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
            ConfigField::SoloSafe => {
                if let Some(safe) = value.and_then(|v| v.as_bool()) {
                    self.global
                        .set_solo_safe(api::ControlTarget::Bus { id }, safe);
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

    /// One DCA's row, which is a fader, a name and a pair of colours. See
    /// [`Raw::dispatch`].
    fn dca(&self, id: api::DcaId, key: ConfigKey, value: Option<api::Value>) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name
            | ConfigField::Color
            | ConfigField::TextColor
            | ConfigField::Desktop => {
                if let Some(value) = value {
                    self.global.set_dca_config(id, key, value);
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
            ConfigField::SoloSafe => {
                if let Some(safe) = value.and_then(|v| v.as_bool()) {
                    self.global
                        .set_solo_safe(api::ControlTarget::Dca { id }, safe);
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
            ConfigField::SoloSafe => {
                if let Some(safe) = value.and_then(|v| v.as_bool()) {
                    self.global
                        .set_solo_safe(api::ControlTarget::BusInput { bus, port }, safe);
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
            // A send with nothing routed is a send that is not enabled, so both
            // questions are the one request; see `set_bus_input_channels`.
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
        // A parameter is anything not in `PLUGIN_ROW`, which is exactly how the
        // schema tells the two apart in the one table they share.
        let structural =
            ConfigField::from_key(&key).filter(|field| ConfigField::PLUGIN_ROW.contains(field));

        let Some(field) = structural else {
            // **Written under the descriptor's own name for it.** A parameter
            // means what its plugin says it means, and the request carries the
            // key the descriptor declares — which is also what the server checks
            // a write against. Resolving it here rather than sending the key
            // back as it was read is what makes a parameter this build has no
            // descriptor for a *reading* instead of a write nothing accepts.
            let Some(named) = self.parameter(host, id, key) else {
                return false;
            };

            if let Some(value) = value {
                self.global.set_plugin_setting(host, id, named, value);
            }

            return true;
        };

        match field {
            ConfigField::Enabled => {
                if let Some(enabled) = value.and_then(|v| v.as_bool()) {
                    self.global.set_plugin_enabled(host, id, enabled);
                }
            }
            ConfigField::Output => {
                if let Some(output) = value.and_then(|v| v.as_i64()) {
                    self.global.set_plugin_output(
                        host,
                        id,
                        output.clamp(0, i64::from(u8::MAX)) as u8,
                    );
                }
            }
            // Where an effect stands in its chain — both `ord` and the side of
            // the fader it is on — is a *drop*, and the request that carries one
            // names a gap rather than a number.
            _ => return false,
        }

        true
    }

    /// The descriptor's own name for one of a plugin's parameters, when the key
    /// names one.
    ///
    /// A `&'static str` because that is what the request takes and what the
    /// descriptor holds; a key read back off the wire is a runtime path, and the
    /// two are matched by parsing rather than by text, so `band[0].gain` and
    /// `band [ 0 ] . gain` are the one parameter.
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
            ConfigField::Name
            | ConfigField::Color
            | ConfigField::TextColor
            | ConfigField::Height => {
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
                if let Some(fold) = value.and_then(|v| v.as_i64()) {
                    self.global.set_track_fold(id, api::Fold::from_stored(fold));
                }
            }
            // All three at once, like the lane's own controls send them: a lane
            // carries its fader, its mute and its solo in one request.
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
            // Where a lane records from and plays into is its tap, and the
            // request that carries it names the strip as well as the point.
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
    ///
    /// The other two are read out of the model rather than out of what the
    /// server answered, and they have to be: a knob-rate change is never
    /// reported back to the browser that made it, so the local copy is the only
    /// record of where the fader was left.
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

/// A stored channel layout, read the way the loader reads one.
fn kind_of(value: api::Value) -> Option<Kind> {
    Some(Kind::from_stored(value.as_i64()?))
}

/// A stored tap point, read the way the loader reads one.
fn insertion_of(value: api::Value) -> Option<Insertion> {
    Some(Insertion::from_stored(value.as_i64()?))
}

/// A stored channel map, read the way the loader reads one.
fn map_of(value: api::Value) -> Option<ChannelMap> {
    Some(ChannelMap::from_bits(u16::try_from(value.as_i64()?).ok()?))
}

/// What the window says about the rows it is showing.
///
/// One sentence per kind of row rather than one for all of them, because who a
/// change reaches is the thing a reader has to know before typing into one: a
/// machine setting reaches everybody connected, a session setting only the
/// browsers looking through this session, and a strip's is the desk itself.
fn hint_of(target: api::RawTarget) -> &'static str {
    match target {
        api::RawTarget::Global => "raw-global-hint",
        api::RawTarget::Session => "raw-session-hint",
        _ => "raw-thing-hint",
    }
}
