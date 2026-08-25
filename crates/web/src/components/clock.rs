//! The graph clock: the buffer size in the toolbar, and the vocabulary the
//! settings page describing it is written in.
//!
//! The quantum is the one setting livemix keeps that is not its own to keep. It
//! belongs to the whole PipeWire graph (every node in it runs the same number
//! of frames per cycle), so what the graph is doing and what livemix asks of it
//! are always reported apart: a wanted quantum that has not been applied must
//! never look like the one in force.
//!
//! The toolbar carries the size itself rather than a way in to the settings.
//! It is the one clock setting worth reaching for without going looking, and
//! the number belongs on screen beside the DSP indicator, because a glitch and
//! a buffer size are read together or not at all. Picking a size there both
//! stores it and writes it to the graph, which is what "set the buffer size"
//! means to someone who pressed a number in a toolbar. Everything else about
//! the clock (whether the size is held, what the graph reports) is a page in
//! the settings window.

use api::{GraphClockEvent, GraphConfig};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::NumberField;
use crate::l10n::{L10n, args};
use crate::state::Listener;
use crate::ui::ContextMenu;

/// The latency a quantum amounts to at a rate, to two decimals of a
/// millisecond.
///
/// `None` before the graph has told us its rate, because a quantum without one
/// is a number of frames and not an amount of time.
pub(crate) fn latency_ms(quantum: u32, rate: Option<u32>) -> Option<String> {
    let rate = rate.filter(|&rate| rate != 0)?;
    let ms = f64::from(quantum) * 1000.0 / f64::from(rate);
    Some(format!("{ms:.2}"))
}

/// A quantum, with the latency it amounts to at `rate`, which is the number the
/// quantum is actually chosen for.
pub(crate) fn frames(l10n: &L10n, quantum: Option<u32>, rate: Option<u32>) -> AttrValue {
    let Some(quantum) = quantum else {
        return l10n.text("clock-unknown");
    };

    let Some(ms) = latency_ms(quantum, rate) else {
        return AttrValue::from(l10n.msg("clock-frames", &args([("frames", quantum.to_string())])));
    };

    AttrValue::from(l10n.msg(
        "clock-frames-latency",
        &args([("frames", quantum.to_string()), ("ms", ms)]),
    ))
}

pub(crate) fn hz(l10n: &L10n, rate: Option<u32>) -> AttrValue {
    match rate {
        Some(rate) => AttrValue::from(l10n.msg("clock-hz", &args([("rate", rate.to_string())]))),
        None => l10n.text("clock-unknown"),
    }
}

/// The window a negotiated quantum is held to, and the ceiling nothing may
/// pass. Reported as one line because no one of these means much alone.
///
/// **A graph's, and an interval rather than a list.** Any size inside the window
/// is one the daemon takes, so there is no unit to count in and nothing to round
/// to. A device is the other case — it counts in multiples of its own, which
/// turns its range into a handful of reachable sizes — and that range is read off
/// the device, on the row that names it. See `clock-limits-value-step`.
pub(crate) fn limits(l10n: &L10n, clock: &GraphClockEvent) -> AttrValue {
    let unknown = || l10n.text("clock-unknown");

    let (Some(min), Some(max)) = (clock.min_quantum, clock.max_quantum) else {
        return unknown();
    };

    AttrValue::from(
        l10n.msg(
            "clock-limits-value",
            &args([
                ("min", min.to_string()),
                ("max", max.to_string()),
                (
                    "limit",
                    clock
                        .quantum_limit
                        .map_or_else(|| unknown().to_string(), |l| l.to_string()),
                ),
            ]),
        ),
    )
}

#[derive(Properties, PartialEq)]
pub(crate) struct SizesProps {
    /// The trigger the menu hangs off.
    pub(crate) anchor: NodeRef,
    /// The size currently wanted, which is the one marked.
    pub(crate) quantum: Option<u32>,
    /// The rate the graph reports, which is what turns a size into a latency.
    pub(crate) rate: Option<u32>,
    /// What the device this is about will actually run at, where it said.
    ///
    /// **`None` is a size that is nobody's device's.** A graph quantum is one
    /// the daemon takes anywhere inside its window, and the *desk's* own block
    /// size is livemix's, held to livemix's bounds and squared against no
    /// endpoint — so both get the powers of two everything thinks in. A device
    /// is the case the list has to answer for: it counts in multiples of a
    /// fundamental, so most of those powers are rounded on the way in and the
    /// device's own sizes are not on the menu at all. See
    /// [`api::graph::Periods::offered`].
    #[prop_or_default]
    pub(crate) periods: Option<api::graph::Periods>,
    pub(crate) on_pick: Callback<Option<u32>>,
    pub(crate) on_close: Callback<()>,
}

/// The buffer sizes on offer, and a field for one that is not among them.
///
/// Ten sizes will not fit across a panel as a row of buttons, and a row that
/// has to shrink to fit is a row of numbers too small to aim at. The one in use
/// is shown by whatever opens this, and the rest are a click away, where there
/// is room to say what each of them costs in latency.
///
/// **The offered sizes are powers of two and a real buffer size need not be
/// one.** Every device and every other client thinks in powers of two, so they
/// are what the list is; but a WASAPI endpoint counts in multiples of a
/// fundamental that is very often 480 — ten milliseconds at 48 kHz — and a graph
/// can be told to run at anything inside its limits. So the set is *nearly*
/// closed, which is [`crate::components::Select`]'s own argument for a field
/// under the answers, and [`NumberField`] is that field.
///
/// Shared by the toolbar and the settings page so that the sizes, and what
/// each is worth, are described in exactly one place.
#[function_component(BufferSizes)]
pub(crate) fn buffer_sizes(props: &SizesProps) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");

    // The latency is the reason a size is picked at all, so it is set beside
    // each one rather than left to be worked out from the size after the fact.
    let option = |label: AttrValue, ms: Option<String>, active: bool, quantum: Option<u32>| {
        let on_pick = props.on_pick.clone();
        let onclick = Callback::from(move |_: MouseEvent| on_pick.emit(quantum));

        html! {
            <button
                type="button"
                class={classes!("menu-option", active.then_some("active"))}
                aria-pressed={active.to_string()}
                {onclick}
            >
                <span class="fill">{label}</span>

                if let Some(ms) = ms {
                    <span class="clock-option-latency">
                        {l10n.msg("clock-latency", &args([("ms", ms)]))}
                    </span>
                }
            </button>
        }
    };

    let auto = option(l10n.text("clock-auto"), None, props.quantum.is_none(), None);

    // **What this device will take, where it said, and the powers of two
    // otherwise.** A graph has no unit and no range worth narrowing to; a device
    // has both, and offering it 16 when its floor is 128 — or 480 when it counts
    // in 128s and would give back 384 — is a menu whose every answer is put
    // right somewhere the person who picked it cannot see.
    let sizes = match props.periods {
        Some(periods) => periods.offered(&GraphConfig::CHOICES),
        None => GraphConfig::CHOICES.to_vec(),
    };

    let offered = sizes.into_iter().map(|quantum| {
        option(
            AttrValue::from(l10n.msg("clock-frames", &args([("frames", quantum.to_string())]))),
            latency_ms(quantum, props.rate),
            props.quantum == Some(quantum),
            Some(quantum),
        )
    });

    // Committing what was typed puts the menu away exactly as picking a row
    // does, which is `NumberSelect`'s rule and for the same reason: one gesture,
    // one answer, one menu going down.
    let on_commit = {
        let on_pick = props.on_pick.clone();
        let on_close = props.on_close.clone();

        Callback::from(move |quantum: u32| {
            on_close.emit(());
            on_pick.emit(Some(quantum));
        })
    };

    html! {
        <ContextMenu anchor={props.anchor.clone()} on_close={props.on_close.clone()}>
            <div class="menu-list clock-options">
                {auto}
                { for offered }

                // Under the answers rather than among them: it is the way to say
                // something the list cannot, not one more thing the list says.
                // Blank while the size is `Auto`, which is the honest reading —
                // there is no number set, and showing the one the graph happens
                // to be running would be the field claiming an answer nobody
                // gave.
                <div class="clock-option-custom">
                    <NumberField<u32>
                        value={props.quantum}
                        min={GraphConfig::MIN_QUANTUM}
                        max={GraphConfig::MAX_QUANTUM}
                        {on_commit}
                        title={l10n.text("clock-custom")}
                        test="clock-size-custom"
                    />
                </div>
            </div>
        </ContextMenu>
    }
}

pub(crate) enum Msg {
    /// Something this component reads moved.
    Changed,
    SetL10n(L10n),
    /// Open or close the buffer size menu.
    ToggleSizes(bool),
    /// Run at this size, or `None` to leave the graph to negotiate its own.
    Pick(Option<u32>),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// What livemix wants of the clock, as stored. It is what the menu marks;
    /// what the indicator reads is the graph's own report.
    pub(crate) config: GraphConfig,
}

/// The buffer size, in the toolbar.
pub(crate) struct ClockStatus {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a
    /// listener is how you stop watching.
    _clock: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Kept apart so a stored setting and an applied quantum are never each
    /// other's cancelled request: picking a size here does both at once.
    sizes_open: bool,
    anchor: NodeRef,
}

impl Component for ClockStatus {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        Self {
            global,
            _global_handle,
            _clock,
            l10n,
            _l10n_handle,
            sizes_open: false,
            anchor: NodeRef::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::ToggleSizes(open) => {
                if self.sizes_open == open {
                    return false;
                }

                self.sizes_open = open;
                true
            }
            Msg::Pick(quantum) => {
                // Picking closes the menu, including the picking of what is
                // already running, which is how a menu is dismissed by agreeing
                // with it.
                self.sizes_open = false;
                let config = ctx.props().config;

                if quantum != config.quantum {
                    // A payload that will not serialize is a bug rather than a
                    // user error, and sending nothing is better than sending
                    // something unreadable back to every client.
                    if let Some(payload) = (GraphConfig { quantum, ..config }).encode() {
                        self.global
                            .set_config(GraphConfig::KEY, payload, GraphConfig::SCOPE);
                    }
                }

                // Storing a wanted size is not changing the graph, and a size
                // picked off the toolbar was picked to be running now. Nothing
                // to write when the graph's settings cannot be written: the
                // setting still stands, and enforcement will impose it if the
                // daemon ever allows it.
                //
                // **And nothing to write where there is no graph.** `ForceQuantum`
                // is answered by the PipeWire bridge and by nothing else, so on a
                // backend that opens its own devices this was a request that went
                // nowhere — harmless, since storing the size is what reopens them,
                // but it left the toolbar and the settings page's Apply button
                // disagreeing about one gesture. Asked the same way in both
                // places now.
                let clock = self.global.clock().borrow();

                let shared = clock
                    .backend
                    .is_none_or(|kind| kind.capabilities().quantum.is_shared());

                if clock.writable && shared {
                    drop(clock);
                    // The rate as stored: the toolbar picks a size and has no
                    // opinion about the rate, and passing what is already wanted
                    // is what leaves it where it is. Passing `None` would release
                    // a forced rate somebody set on the settings page.
                    self.global.force_clock(quantum, config.rate);
                }

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let clock = self.global.clock().borrow();
        let open = self.sizes_open;

        let menu = open.then(|| {
            html! {
                // No periods: this is the desk's size, and the desk's size is
                // nobody's device's. On a graph any number inside the window is
                // taken; on a backend that opens its own devices the cycle is
                // livemix's block size and each endpoint separately fits it. A
                // *device's* menu is narrowed to what that device takes, and it
                // is opened from the device's own row on the settings page.
                <BufferSizes
                    anchor={self.anchor.clone()}
                    quantum={ctx.props().config.quantum}
                    rate={clock.rate}
                    on_pick={link.callback(Msg::Pick)}
                    on_close={link.callback(|()| Msg::ToggleSizes(false))}
                />
            }
        });

        // The size the graph is actually running, not the one wanted: the
        // toolbar reports, and a wanted size that has not reached the graph
        // is not a reading. Absent until the graph has said, because a blank is
        // honest about not knowing and a zero is not.
        let running = clock.quantum;

        let title = match (running, clock.rate) {
            (Some(quantum), rate) => AttrValue::from(self.l10n.msg(
                "toolbar-clock-at",
                &args([(
                    "frames",
                    frames(&self.l10n, Some(quantum), rate).to_string(),
                )]),
            )),
            (None, _) => self.l10n.text("toolbar-clock"),
        };

        html! {
            <>
                <span
                    ref={self.anchor.clone()}
                    class="toolbar-item clickable"
                    {title}
                    aria-haspopup="menu"
                    aria-expanded={open.to_string()}
                    onclick={link.callback(move |_: MouseEvent| Msg::ToggleSizes(!open))}
                >
                    <span class="icon clock" />
                    if let Some(quantum) = running {
                        <span class="toolbar-quantum">{quantum.to_string()}</span>
                    }
                </span>

                {menu}
            </>
        }
    }
}

#[cfg(test)]
mod tests {
    use super::latency_ms;

    #[test]
    fn a_quantum_is_only_a_time_once_the_rate_is_known() {
        assert_eq!(latency_ms(256, Some(48000)).as_deref(), Some("5.33"));
        assert_eq!(latency_ms(1024, Some(44100)).as_deref(), Some("23.22"));
        assert_eq!(latency_ms(256, None), None);
        assert_eq!(latency_ms(256, Some(0)), None);
    }
}
