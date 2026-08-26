//! The control surface: a grid of live references to controls living elsewhere.
//!
//! What is drawn here is not a copy of anything. Each cell is a
//! [`crate::components::Control`] reading the model through its own address, so
//! a fader on a surface and the fader on the strip it was taken from are one
//! fader — move either and the other follows, because there is only one of them.
//!
//! Controls arrive by being right-clicked wherever they live; there is no picker
//! listing every control there is, deliberately. A list like that is a second
//! statement of what the mixer contains, and it would go stale the first time
//! anything was added to the model without somebody remembering it.
//!
//! # The lock
//!
//! Every cell is a working control, so a pointer landing on one is either
//! working it or moving it and cannot be both. The pencil in the titlebar is
//! what tells them apart: unlocked, every cell is rendered inert and the grid
//! answers the pointer instead. That inertness is not decoration — it is the
//! whole mechanism by which the gesture is unambiguous.
//!
//! # The grid
//!
//! So many columns by so many rows, both stated in the bar above and both a
//! bound on what can be dropped where. The rows are the half that used to be
//! derived from the cells, and they are a choice for the reason the columns
//! are: a row is how tall one square is, and a square is what one control has
//! to live in. A fader wants two or three of them where a knob wants one, so
//! the row count and a cell dragged taller are the same question asked from
//! two ends — how much room this control gets.
//!
//! # The drag
//!
//! Pointer events rather than HTML5 drag-and-drop, following
//! [`crate::components::eq`]'s handles: a shield over the grid captures the
//! move, and nothing on the surface changes until the pointer comes up. Beyond
//! the reason the window manager gives for that (a surface that reflows under a
//! gesture aimed at it cannot be aimed at), here it also means **one config
//! write per gesture** rather than one per pointer event — and a config write is
//! a row sent to the server.

use web_sys::HtmlElement;
use yew::prelude::*;

use crate::components::{
    Cell, ColorInput, Control, MAX_SPAN, NumberSelect, SurfaceConfig, SurfaceId, SurfaceView,
    TextInput,
};
use crate::l10n::L10n;

/// How far the pointer moves before a press becomes a drag. The same threshold
/// the window manager uses, so a gesture means the same thing in both places.
const DRAG_THRESHOLD: f64 = 3.0;

/// Which way a gesture is changing a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Move,
    /// Resize from the right, the bottom, or the corner of the two.
    ///
    /// Only those three: they keep the cell's origin fixed, which halves the
    /// arithmetic and removes the question of what happens when an edge is
    /// dragged past its opposite. A cell is *moved* to change where it starts.
    ///
    /// Both axes, a square at a time, which is what makes a fader on a surface
    /// possible at all: it wants two or three squares of height where the knobs
    /// beside it want one, and how tall a square is in the first place is the
    /// row count in the bar above (`Msg::SetRows`).
    Resize,
}

/// A gesture in progress.
///
/// Local to this component rather than shared, unlike a strip drag: the parent
/// draws both the cell being carried and the place it would land, and knows the
/// geometry of the grid between them, so there is no sibling that needs telling.
#[derive(Debug, Clone, Copy)]
struct Drag {
    index: usize,
    mode: Mode,
    /// Which pointer, so a second one landing on the grid is ignored rather than
    /// fighting the first for it.
    pointer: i32,
    origin_x: f64,
    origin_y: f64,
    /// The cell as it was when the gesture began. Everything is computed against
    /// this rather than against the last frame, so a drag cannot accumulate
    /// rounding as it goes.
    from: Cell,
    /// How wide and tall one square is, measured once when the gesture began:
    /// the grid is laid out from the cells, so measuring it again mid-drag would
    /// be measuring a layout the drag itself had moved.
    square: (f64, f64),
    /// Where the cell would land, or `None` while the pointer has not moved far
    /// enough to count or is over somewhere it cannot go.
    landing: Option<Cell>,
    moved: bool,
}

pub(crate) enum Msg {
    SetView(SurfaceView),
    SetL10n(L10n),
    Down(usize, Mode, PointerEvent),
    Move(PointerEvent),
    Up(PointerEvent),
    Remove(usize),
    SetName(String),
    SetColor(api::Color),
    SetColumns(usize),
    SetRows(usize),
}

/// The widths a surface is offered. A short list rather than a free number: the
/// columns decide how a surface *reads*, and stepping through a handful is how
/// somebody finds the one that suits what is on it.
const COLUMN_CHOICES: [usize; 5] = [4, 6, 8, 12, 16];

/// And the heights, for the same reason — though what the rows decide is a
/// different thing, and the shorter list says so. A row is how tall a square is,
/// and a square is what one control has to live in: a fader wants two or three
/// of them where a knob wants one, so this is the number somebody reaches for
/// when a fader on the surface is a stub.
const ROW_CHOICES: [usize; 5] = [2, 3, 4, 6, 8];

/// What a number typed rather than picked is held to.
///
/// The model's own bound, not a second one: [`SurfaceConfig::with_rows`] clamps
/// to [`MAX_SPAN`], so a field that accepted more would take a number, store
/// another, and show the second — which reads as a control that ignores what is
/// typed into it. The floor is one for the same reason it is one there: a grid
/// of no squares is not a smaller grid.

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// Which surface this is. Everything else is read from [`SurfaceView`].
    pub(crate) id: SurfaceId,
    #[prop_or_default]
    pub(crate) disabled: bool,
}

pub(crate) struct Surface {
    view: SurfaceView,
    _view_handle: ContextHandle<SurfaceView>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    grid: NodeRef,
    drag: Option<Drag>,
    /// Keeps a press on a handle from also being a press on the cell under it.
    ///
    /// Built once, in `create`, like every other press here: it closes over
    /// nothing, since what it answers is the same wherever it is put.
    stop: Callback<PointerEvent>,
}

impl Component for Surface {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (view, _view_handle) = link
            .context::<SurfaceView>(link.callback(Msg::SetView))
            .expect("missing surface view");

        let (l10n, _l10n_handle) = link
            .context::<L10n>(link.callback(Msg::SetL10n))
            .expect("missing l10n");

        Self {
            view,
            _view_handle,
            l10n,
            _l10n_handle,
            grid: NodeRef::default(),
            drag: None,
            stop: Callback::from(|e: PointerEvent| e.stop_propagation()),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        let id = ctx.props().id;

        match msg {
            Msg::SetView(view) => {
                self.view = view;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Down(index, mode, event) => {
                if self.drag.is_some() || !self.view.editing(id) {
                    return false;
                }

                // Only the primary button carries a cell. A right-click is how a
                // control is *addressed* — it is what puts one on a surface and
                // the only way to change what one is drawn as — and answering it
                // here took that away on the one surface it is aimed at most: the
                // gesture began a drag, the shield went up over the grid before
                // the context menu press was dispatched, and `closest` then
                // walked up from the shield and found no control under the
                // pointer. The browser's own menu appeared instead of ours, so a
                // cell on an unlocked surface could not be turned into anything
                // else.
                if event.button() != 0 {
                    return false;
                }

                let config = self.view.config(id);

                let Some(&from) = config.cells.get(index) else {
                    return false;
                };

                let Some(square) = self.square(&config) else {
                    return false;
                };

                event.prevent_default();

                self.drag = Some(Drag {
                    index,
                    mode,
                    pointer: event.pointer_id(),
                    origin_x: event.client_x() as f64,
                    origin_y: event.client_y() as f64,
                    from,
                    square,
                    landing: None,
                    moved: false,
                });

                true
            }
            Msg::Move(event) => {
                let Some(drag) = &mut self.drag else {
                    return false;
                };

                if event.pointer_id() != drag.pointer {
                    return false;
                }

                let dx = event.client_x() as f64 - drag.origin_x;
                let dy = event.client_y() as f64 - drag.origin_y;

                // Below the threshold it is still a press, so nothing is offered
                // and nothing is drawn.
                if !drag.moved && dx.hypot(dy) < DRAG_THRESHOLD {
                    return false;
                }

                drag.moved = true;

                // Whole squares, rounded, which is the whole of the snapping:
                // what is offered is only ever a place on the grid, so the
                // gesture is free-hand and the result never is.
                let (sw, sh) = drag.square;
                let across = (dx / sw).round() as i64;
                let down = (dy / sh).round() as i64;

                let landing = match drag.mode {
                    Mode::Move => Cell {
                        col: offset(drag.from.col, across),
                        row: offset(drag.from.row, down),
                        ..drag.from
                    },
                    Mode::Resize => Cell {
                        w: offset(drag.from.w, across).max(1),
                        h: offset(drag.from.h, down).max(1),
                        ..drag.from
                    },
                };

                // A landing that would sit on top of another cell, or off the
                // grid, is simply not offered: the ghost stops following, which
                // is what says so. Off the *bottom* is refused like any other
                // edge now that the rows are a number somebody chose — a drag
                // that grew the grid under itself would reshape every square on
                // the surface while being aimed at one of them.
                let config = self.view.config(id);
                let landing = config.free(&landing, Some(drag.index)).then_some(landing);

                if drag.landing == landing {
                    return false;
                }

                drag.landing = landing;
                true
            }
            Msg::Up(event) => {
                let Some(drag) = self.drag else {
                    return false;
                };

                if event.pointer_id() != drag.pointer {
                    return false;
                }

                self.drag = None;

                // The one write of the whole gesture.
                if let Some(landing) = drag.landing {
                    let config = self.view.config(id);

                    let next = match drag.mode {
                        Mode::Move => config.moved(drag.index, landing.col, landing.row),
                        Mode::Resize => config.resized(drag.index, landing.w, landing.h),
                    };

                    self.view.set_config(id, next);
                }

                true
            }
            Msg::Remove(index) => {
                self.view
                    .set_config(id, self.view.config(id).without_cell(index));
                false
            }
            // Named so that two surfaces are two things rather than two tabs
            // both saying "Surface". The name is the surface's, not the
            // window's: renaming one is a change to the arrangement it holds,
            // which is the same reason a mixer's name lives on its view.
            Msg::SetName(name) => {
                self.view
                    .set_config(id, self.view.config(id).with_name(name));
                false
            }
            Msg::SetColor(color) => {
                self.view.set_color(id, color);
                false
            }
            Msg::SetColumns(columns) => {
                self.view
                    .set_config(id, self.view.config(id).with_columns(columns));
                false
            }
            Msg::SetRows(rows) => {
                self.view
                    .set_config(id, self.view.config(id).with_rows(rows));
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let link = ctx.link();
        let id = props.id;
        let config = self.view.config(id);
        let editing = self.view.editing(id);
        let rows = config.rows();

        let cells = config
            .cells
            .iter()
            .enumerate()
            .map(|(index, cell)| {
                // Collected rather than left lazy: what follows reads `config`
                // again, and an iterator still holding a borrow of it is a tangle
                // for no gain — there are a few dozen cells, not a few thousand.
                let dragging = self.drag.is_some_and(|d| d.index == index && d.moved);

                let handles = editing.then(|| {
                    // Each handle answers the press itself, so the cell beneath
                    // it never also hears it: a resize that was also a move would
                    // be two gestures at once, and the bin's press has to survive
                    // as far as the click. It did not — the cell took the
                    // `pointerdown`, the shield went up to catch the drag, the
                    // `pointerup` landed on *that*, and the click was then
                    // delivered to the nearest ancestor of the two, which is the
                    // surface. The bin was drawn, it was aimed at, and it did
                    // nothing whatever.
                    let ondown = link.callback(move |e: PointerEvent| {
                        e.stop_propagation();
                        Msg::Down(index, Mode::Resize, e)
                    });

                    let onremove = link.callback(move |_: MouseEvent| Msg::Remove(index));

                    html! {
                        <>
                        <span
                            class="surface-resize"
                            data-test="surface-resize"
                            title={self.l10n.text("surface-resize")}
                            onpointerdown={ondown} />
                        <span
                            class="surface-remove"
                            data-test="surface-remove"
                            title={self.l10n.text("surface-remove")}
                            onpointerdown={self.stop.clone()}
                            onclick={onremove}
                        >
                            <span class="icon trash" />
                        </span>
                        </>
                    }
                });

                let onpointerdown = editing
                    .then(|| link.callback(move |e: PointerEvent| Msg::Down(index, Mode::Move, e)));

                html! {
                    <div
                        key={cell.address.to_string()}
                        class={classes!(
                            "surface-cell",
                            editing.then_some("arranging"),
                            dragging.then_some("dragging"),
                        )}
                        data-test="surface-cell"
                        style={placement(cell)}
                        {onpointerdown}
                    >
                        <Control
                            address={cell.address}
                            widget={cell.widget()}
                            disabled={props.disabled || editing} />
                        {handles}
                    </div>
                }
            })
            .collect::<Vec<_>>();

        // The empty squares are shown only while the surface is being arranged.
        // What reveals them is a mode, never a hover: squares appearing under
        // the pointer on a surface whose whole purpose is to be read across is
        // worse than not showing them at all.
        let empties = if editing {
            (0..rows)
                .flat_map(|row| (0..config.columns).map(move |col| (col, row)))
                .filter(|&(col, row)| !config.cells.iter().any(|cell| cell.covers(col, row)))
                .map(|(col, row)| {
                    html! {
                        <div
                            key={format!("empty:{col}:{row}")}
                            class="surface-empty"
                            data-test="surface-empty"
                            style={format!("grid-column: {}; grid-row: {};", col + 1, row + 1)} />
                    }
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };

        // The ghost lies over the grid rather than in it, so nothing it says
        // takes any room and the seam being aimed at stays where it was.
        let ghost = self.drag.and_then(|drag| drag.landing).map(|landing| {
            html! {
                <div class="surface-ghost" data-test="surface-ghost" style={placement(&landing)} />
            }
        });

        // While a gesture is live one element over the whole grid takes the
        // pointer, so a move that leaves the cell it began on is still heard.
        let shield = self.drag.is_some().then(|| {
            html! {
                <div
                    class="surface-shield"
                    onpointermove={link.callback(Msg::Move)}
                    onpointerup={link.callback(Msg::Up)}
                    onpointercancel={link.callback(Msg::Up)} />
            }
        });

        // Written inline because auto-placement never *creates* columns; see
        // `style/_matrix.scss`, where the same rule is spelled out for every
        // other grid in the application.
        let tracks = format!(
            "grid-template-columns: repeat({}, minmax(0, 1fr)); \
             grid-template-rows: repeat({rows}, minmax(0, 1fr));",
            config.columns,
        );

        // Everything that says what the surface *is* rather than what is on it,
        // and only while it is unlocked — the same rule the mixer's edit bar
        // keeps, for the same reason: none of it changes a signal, and all of it
        // is a mistake waiting to happen on a surface that is otherwise worked.
        let bar = editing.then(|| {
            let oninput = link.callback(Msg::SetName);
            let onreset = link.callback(|()| Msg::SetName(String::new()));

            html! {
                <div class="surface-bar">
                    // **Beside the name, because it is the other half of the
                    // same question.** What a surface is called and what colour
                    // it is are both how it is picked out of a list of them —
                    // and the colour is the half that works before anybody has
                    // typed anything, which is the case that wanted fixing.
                    //
                    // Opened on the colour the surface already has
                    // (`auto`), so the picker starts from what is on screen
                    // rather than from black; clearing puts it back to the one
                    // its identifier gives it.
                    <ColorInput
                        value={self.view.chosen_color(id)}
                        auto={self.view.color_of(id)}
                        title={self.l10n.text("surface-color")}
                        onchange={link.callback(Msg::SetColor)} />

                    // The way back to no name of its own is joined to the field,
                    // as it is on every other field that has a default to fall
                    // back to: the surface is then told apart by its colour
                    // again, which is what the placeholder is already showing.
                    <TextInput
                        test="surface-name"
                        placeholder={self.l10n.text("surface-untitled")}
                        value={config.name.clone()}
                        reset_title={self.l10n.text("surface-name-reset")}
                        {onreset}
                        {oninput} />

                    // Columns × rows, in that order and with that sign between
                    // them, because it is how a grid has been written down for
                    // as long as there have been grids. Two bare numbers with
                    // nothing between them would be two settings a reader has to
                    // guess at; what each one is is on its own button.
                    //
                    // **Read against the number that was *asked for***, not
                    // against the rows being drawn: a surface held taller by
                    // something hanging below the last row would otherwise show
                    // no answer at all, or worse, an answer nobody chose.
                    <NumberSelect
                        current={config.columns}
                        options={COLUMN_CHOICES.to_vec()}
                        min={1}
                        max={MAX_SPAN}
                        prompt={self.l10n.text("surface-columns")}
                        onchange={link.callback(Msg::SetColumns)}
                        test="surface-columns"
                    />

                    <span class="surface-by">{"×"}</span>

                    <NumberSelect
                        current={config.rows}
                        options={ROW_CHOICES.to_vec()}
                        min={1}
                        max={MAX_SPAN}
                        prompt={self.l10n.text("surface-rows")}
                        onchange={link.callback(Msg::SetRows)}
                        test="surface-rows"
                    />
                </div>
            }
        });

        html! {
            <div class={classes!("surface", editing.then_some("arranging"))} data-test="surface">
                {bar}

                <div ref={&self.grid} class="surface-grid" style={tracks}>
                    {for empties}
                    {for cells}
                    {ghost}
                </div>

                if config.cells.is_empty() {
                    <p class="surface-hint">{self.l10n.text("surface-empty")}</p>
                }

                {shield}
            </div>
        }
    }
}

impl Surface {
    /// How wide and tall one square of the grid is right now.
    ///
    /// Measured off the grid element rather than computed from a stylesheet, and
    /// measured *once* per gesture: the tracks are fractions of whatever room
    /// the window has, which nothing here knows in advance.
    fn square(&self, config: &SurfaceConfig) -> Option<(f64, f64)> {
        let rect = self.grid.cast::<HtmlElement>()?.get_bounding_client_rect();
        let cols = config.columns.max(1) as f64;
        let rows = config.rows().max(1) as f64;

        Some((rect.width() / cols, rect.height() / rows))
    }
}

/// Where one cell sits, as CSS grid says it.
///
/// The model counts from zero and CSS grid counts from one. That conversion
/// lives here and nowhere else, so the off-by-one exists once and is wrong or
/// right in one place.
fn placement(cell: &Cell) -> String {
    format!(
        "grid-column: {} / span {}; grid-row: {} / span {};",
        cell.col + 1,
        cell.w,
        cell.row + 1,
        cell.h,
    )
}

/// A zero-based coordinate moved by a signed number of squares, never off the
/// top or left of the grid.
fn offset(from: usize, by: i64) -> usize {
    (from as i64 + by).max(0) as usize
}
