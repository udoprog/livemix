//! The control surface: a grid of live references to controls living elsewhere.
//!
//! The grid names itself with `data-surface` because the control menu opens off
//! a document listener and has nothing but the pressed element to go on. How a
//! control is drawn is one surface's own, so the menu has to know which surface
//! the press landed on before it can offer to change it.

use plinth::{Gap, stack};
use web_sys::HtmlElement;
use yew::prelude::*;

use crate::class;
use crate::components::{
    BarHost, Cell, Control, MAX_SPAN, NumberSelect, RelatedItem, RelatedToolbar, SurfaceConfig,
    SurfaceId, SurfaceView,
};
use crate::ctx::link_ctx;
use crate::l10n::Phrases;
use crate::ui::{ContextMenu, press};

/// How far the pointer moves before a press becomes a drag. The same threshold
/// the window manager uses, so a gesture means the same thing in both places.
const DRAG_THRESHOLD: f64 = 3.0;

/// Which way a gesture is changing a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Move,
    Resize,
}

/// A gesture in progress.
#[derive(Debug, Clone, Copy)]
struct Drag {
    index: usize,
    mode: Mode,
    pointer: i32,
    origin_x: f64,
    origin_y: f64,
    from: Cell,
    square: (f64, f64),
    landing: Option<Cell>,
    moved: bool,
}

pub(crate) enum Msg {
    SetView(SurfaceView),
    SetL10n(Phrases),
    Down(usize, Mode, PointerEvent),
    Move(PointerEvent),
    Up(PointerEvent),
    Remove(usize),
    SetColumns(usize),
    SetRows(usize),
    ViewMenu(bool),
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

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) id: SurfaceId,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
    #[prop_or_default]
    pub(crate) disabled: bool,
    /// Opens this surface's settings window. Owned by the window manager,
    /// which alone knows where that window lives.
    #[prop_or_default]
    pub(crate) onsettings: Callback<()>,
}

pub(crate) struct Surface {
    view: SurfaceView,
    _view_handle: Option<ContextHandle<SurfaceView>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    grid: NodeRef,
    drag: Option<Drag>,
    stop: Callback<PointerEvent>,
    view_menu: bool,
    view_ref: NodeRef,
}

impl Component for Surface {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (view, _view_handle) = link_ctx::<Self, SurfaceView>(link, link.callback(Msg::SetView));

        let (l10n, _l10n_handle) = link_ctx::<Self, Phrases>(link, link.callback(Msg::SetL10n));

        Self {
            view,
            _view_handle,
            l10n,
            _l10n_handle,
            grid: NodeRef::default(),
            drag: None,
            stop: Callback::from(|e: PointerEvent| e.stop_propagation()),
            view_menu: false,
            view_ref: NodeRef::default(),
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

                if !drag.moved && dx.hypot(dy) < DRAG_THRESHOLD {
                    return false;
                }

                drag.moved = true;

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
            Msg::ViewMenu(open) => {
                self.view_menu = open;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let link = ctx.link();
        let id = props.id;
        let config = self.view.config(id);
        let editing = self.view.editing(id);

        let mut tools = Vec::new();

        if editing {
            tools.push(RelatedItem {
                test: "surface-view",
                icon: "eye",
                tooltip: self.l10n.text("surface-view-hint").into(),
                label: Some(self.l10n.text("surface-view").into()),
                opens: true,
                node_ref: self.view_ref.clone(),
                onpress: link.callback(|_: MouseEvent| Msg::ViewMenu(true)),
                ..Default::default()
            });
        }

        tools.extend([
            RelatedItem {
                test: "surface-edit",
                icon: "pencil-square",
                tooltip: self
                    .l10n
                    .text(if editing {
                        "surface-editing-hint"
                    } else {
                        "surface-edit-hint"
                    })
                    .into(),
                onpress: {
                    let view = self.view.clone();
                    Callback::from(move |_: MouseEvent| view.set_editing(id, !editing))
                },
                pressed: Some(editing),
                ..Default::default()
            },
            RelatedItem {
                test: "surface-settings",
                icon: "cog-6-tooth",
                tooltip: self.l10n.text("surface-settings-hint").into(),
                onpress: {
                    let onsettings = props.onsettings.clone();
                    Callback::from(move |_: MouseEvent| onsettings.emit(()))
                },
                ..Default::default()
            },
        ]);

        let why = if editing {
            Some(AttrValue::from(self.l10n.text("surface-arranging")))
        } else if props.disabled {
            Some(AttrValue::from(self.l10n.text("surface-waiting")))
        } else {
            None
        };

        let rows = config.rows();

        let cells = config
            .cells
            .iter()
            .enumerate()
            .map(|(index, cell)| {
                let dragging = self.drag.is_some_and(|d| d.index == index && d.moved);

                let handles = editing.then(|| {
                    let ondown = link.callback(move |e: PointerEvent| {
                        e.stop_propagation();
                        Msg::Down(index, Mode::Resize, e)
                    });

                    let onremove = link.callback(move |_: MouseEvent| Msg::Remove(index));

                    html! {
                        <>
                        <span
                            class={class::SURFACE_RESIZE}
                            data-test="surface-resize"
                            title={self.l10n.text("surface-resize")}
                            onpointerdown={ondown} />
                        <span
                            class={class::SURFACE_REMOVE}
                            data-test="surface-remove"
                            title={self.l10n.text("surface-remove")}
                            role="button"
                            tabindex="0"
                            onpointerdown={self.stop.clone()}
                            onclick={onremove}
                            onkeydown={press()}
                        >
                            <icon name="trash" class={class::SURFACE_REMOVE_GLYPH} />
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
                            class::SURFACE_CELL,
                            editing.then_some(class::ARRANGING),
                            dragging.then_some(class::DRAGGING),
                        )}
                        data-test="surface-cell"
                        style={placement(cell)}
                        {onpointerdown}
                    >
                        <Control
                            address={cell.address}
                            widget={cell.widget()}
                            disabled={props.disabled || editing}
                            title={why.clone()} />
                        {handles}
                    </div>
                }
            })
            .collect::<Vec<_>>();

        let empties = if editing {
            (0..rows)
                .flat_map(|row| (0..config.columns).map(move |col| (col, row)))
                .filter(|&(col, row)| !config.cells.iter().any(|cell| cell.covers(col, row)))
                .map(|(col, row)| {
                    html! {
                        <div
                            key={format!("empty:{col}:{row}")}
                            class={class::SURFACE_EMPTY}
                            data-test="surface-empty"
                            style={format!("grid-column: {}; grid-row: {};", col + 1, row + 1)} />
                    }
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };

        let ghost = self.drag.and_then(|drag| drag.landing).map(|landing| {
            html! {
                <div class={class::SURFACE_GHOST} data-test="surface-ghost" style={placement(&landing)} />
            }
        });

        let shield = self.drag.is_some().then(|| {
            html! {
                <div
                    class={class::SURFACE_SHIELD}
                    onpointermove={link.callback(Msg::Move)}
                    onpointerup={link.callback(Msg::Up)}
                    onpointercancel={link.callback(Msg::Up)} />
            }
        });

        let tracks = format!(
            "grid-template-columns: repeat({}, minmax(0, 1fr)); \
             grid-template-rows: repeat({rows}, minmax(0, 1fr));",
            config.columns,
        );

        html! {
            <div
                class={classes!(stack(Gap::Tight), class::SURFACE, editing.then_some(class::ARRANGING))}
                data-test="surface"
                data-surface={id.to_string()}
            >
                <RelatedToolbar
                    label={self.l10n.text("window-tools-label")}
                    host={ctx.props().menus.clone()}
                    items={tools}
                />
                {self.view_menu(ctx)}

                <div ref={&self.grid} class={class::SURFACE_GRID} style={tracks}>
                    {for empties}
                    {for cells}
                    {ghost}
                </div>

                if config.cells.is_empty() {
                    <p class={class::SURFACE_HINT}>{self.l10n.text("surface-empty")}</p>
                }

                {shield}
            </div>
        }
    }
}

impl Surface {
    /// **How wide and tall the whole surface is**, behind the View button on
    /// the surface's own toolbar.
    ///
    /// The grid's shape is the surface's own rather than any one control's, so
    /// it belongs with the window's menus and not on a band laid across the top
    /// of the grid it is about -- where it stood in the content and took a row
    /// of squares' worth of height off it.
    ///
    /// It is still offered only while the surface is unlocked, which is the
    /// term it was always on: rows and columns are the arrangement, and the
    /// arrangement is what unlocking is for.
    fn view_menu(&self, ctx: &Context<Self>) -> Html {
        let id = ctx.props().id;

        if !self.view_menu || !self.view.editing(id) {
            return Html::default();
        }

        let link = ctx.link();
        let config = self.view.config(id);

        html! {
            <ContextMenu
                icon="eye"
                prompt={self.l10n.text("surface-view")}
                anchor={self.view_ref.clone()}
                on_close={link.callback(|()| Msg::ViewMenu(false))}
            >
                <menu-label>{self.l10n.text("surface-grid")}</menu-label>
                <menu-item class={class::MENU_FORM}>
                    <span class={class::MENU_FIELD}>
                        <span class={class::FORM_HINT}>{self.l10n.text("surface-columns")}</span>
                        <NumberSelect
                            soft=false
                            current={config.columns}
                            options={COLUMN_CHOICES.to_vec()}
                            min={1}
                            max={MAX_SPAN}
                            prompt={self.l10n.text("surface-columns")}
                            onchange={link.callback(Msg::SetColumns)}
                            test="surface-columns"
                        />
                    </span>

                    <span class={class::MENU_FIELD}>
                        <span class={class::FORM_HINT}>{self.l10n.text("surface-rows")}</span>
                        <NumberSelect
                            soft=false
                            current={config.rows}
                            options={ROW_CHOICES.to_vec()}
                            min={1}
                            max={MAX_SPAN}
                            prompt={self.l10n.text("surface-rows")}
                            onchange={link.callback(Msg::SetRows)}
                            test="surface-rows"
                        />
                    </span>
                </menu-item>
            </ContextMenu>
        }
    }

    /// How wide and tall one square of the grid is right now.
    fn square(&self, config: &SurfaceConfig) -> Option<(f64, f64)> {
        let rect = self.grid.cast::<HtmlElement>()?.get_bounding_client_rect();
        let cols = config.columns.max(1) as f64;
        let rows = config.rows().max(1) as f64;

        Some((rect.width() / cols, rect.height() / rows))
    }
}

/// Where one cell sits, as CSS grid says it.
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
