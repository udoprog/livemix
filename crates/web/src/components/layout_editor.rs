//! Building a strip out of rows and columns, by pressing them, and putting the
//! rows in order by dragging them.

use sockel::{Align, Gap, Justify, cluster, stack};
use yew::prelude::*;

use crate::class;
use crate::components::strip_layout::{MAX_COLUMNS, MAX_ROWS, StripLayout, StripWidget};
use crate::components::{Choice, Face, Select};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::ui::{ContextMenu, MenuItem, press};

pub(crate) enum Msg {
    SetL10n(Phrases),
    AddRow,
    AddColumn(usize),
    SetWidget(usize, usize, Option<StripWidget>),
    RemoveColumn(usize, usize),
    RowMenu(Option<usize>),
    MoveRow(usize, bool),
    RemoveRow(usize),
    CarryRow(usize),
    CarryRowEnd,
    CarryOverRow(usize),
    CarryOffRow(usize),
    CarryDropRow(usize),
}

/// A row being dragged up or down the editor, and where a release would put it.
/// Held here rather than read back out of the DOM, the way the surface holds
/// the strip it is carrying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowDrag {
    source: usize,
    landing: Option<usize>,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) layout: StripLayout,
    pub(crate) onchange: Callback<StripLayout>,
    /// What a browser test reads this editor's own rows under. Two of them can
    /// be on screen at once - a strip's settings beside the page its templates
    /// are made on - so the wrapper is named by whoever put it there.
    pub(crate) test: AttrValue,
}

/// The editor for one strip's rows, wherever the rows are stored — a strip's own
/// settings and a template's page hand it the same layout and take the same
/// answer back, so a template is built exactly the way a strip is.
pub(crate) struct LayoutEditor {
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    row_menu: Option<usize>,
    row_anchor: NodeRef,
    row_drag: Option<RowDrag>,
}

impl Component for LayoutEditor {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        Self {
            l10n,
            _l10n_handle,
            row_menu: None,
            row_anchor: NodeRef::default(),
            row_drag: None,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let layout = &ctx.props().layout;

        let next = match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                return true;
            }
            Msg::RowMenu(row) => {
                self.row_menu = row;
                return true;
            }
            Msg::AddRow => layout.with_row(),
            Msg::AddColumn(row) => layout.with_column(row),
            Msg::SetWidget(row, col, widget) => layout.with_widget(row, col, widget),
            Msg::RemoveColumn(row, col) => layout.without_column(row, col),
            Msg::MoveRow(row, down) => {
                self.row_menu = None;
                layout.moved(row, down)
            }
            Msg::CarryRow(source) => {
                self.row_menu = None;

                self.row_drag = Some(RowDrag {
                    source,
                    landing: None,
                });

                return true;
            }
            Msg::CarryRowEnd => {
                return self.row_drag.take().is_some();
            }
            Msg::CarryOverRow(landing) => {
                let Some(drag) = self.row_drag else {
                    return false;
                };

                let landing = (landing != drag.source).then_some(landing);

                if drag.landing == landing {
                    return false;
                }

                self.row_drag = Some(RowDrag { landing, ..drag });
                return true;
            }
            Msg::CarryOffRow(left) => {
                let Some(drag) = self.row_drag else {
                    return false;
                };

                if drag.landing != Some(left) {
                    return false;
                }

                self.row_drag = Some(RowDrag {
                    landing: None,
                    ..drag
                });

                return true;
            }
            Msg::CarryDropRow(landing) => {
                let Some(drag) = self.row_drag.take() else {
                    return false;
                };

                if landing == drag.source {
                    return true;
                }

                layout.reordered(drag.source, landing)
            }
            Msg::RemoveRow(row) => {
                self.row_menu = None;
                let mut next = layout.clone();

                while next.rows().len() > row && !next.rows()[row].cells().is_empty() {
                    next = next.without_column(row, 0);
                }

                next
            }
        };

        ctx.props().onchange.emit(next);
        true
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let layout = &ctx.props().layout;

        let options =
            Some(Choice::new(None, self.l10n.text("strip-layout-nothing")).key("nothing"))
                .into_iter()
                .chain(StripWidget::ALL.map(|widget| {
                    Choice::new(Some(widget), self.l10n.text(widget.label()))
                        .key(widget.name())
                        .glyph(html! { <icon name={widget.icon()} class={class::MENU_GLYPH} /> })
                }))
                .collect::<Vec<_>>();

        let rows = layout.rows().iter().enumerate().map(|(index, row)| {
            let cells = row.cells().iter().enumerate().map(|(col, cell)| {
                let widget = *cell;

                let label = match widget {
                    Some(widget) => self.l10n.text(widget.label()),
                    None => self.l10n.text("strip-layout-nothing"),
                };

                let button = {
                    let label = label.clone();

                    let glyph = widget.map(|widget| {
                        html! { <icon name={widget.icon()} class={class::LAYOUT_CELL_GLYPH} /> }
                    });

                    Callback::from(move |face: Face| {
                        html! {
                            <layout-cell
                                ref={face.anchor}
                                data-test="layout-cell"
                                data-widget={widget.map(StripWidget::name)}
                                role="button"
                                tabindex="0"
                                aria-expanded={face.open.to_string()}
                                onclick={face.onclick}
                                onkeydown={press()}
                            >
                                {glyph.clone()}
                                <span class={class::LAYOUT_CELL_NAME}>{label.clone()}</span>
                            </layout-cell>
                        }
                    })
                };

                let onremove = link.callback(move |_: MouseEvent| Msg::RemoveColumn(index, col));
                let remove_label = self.l10n.text("strip-layout-remove-column");

                let extra = Callback::from(move |close: Callback<()>| {
                    let onremove = onremove.clone().reform(move |event: MouseEvent| {
                        close.emit(());
                        event
                    });

                    html! {
                        <menu-group>
                            <MenuItem danger=true test="layout-remove-column" onclick={onremove}>
                                <icon name="trash" class={classes!(class::MENU_GLYPH, class::DANGER)} />
                                <span>{remove_label.clone()}</span>
                            </MenuItem>
                        </menu-group>
                    }
                });

                html! {
                    <Select<Option<StripWidget>>
                        key={col}
                        current={widget}
                        options={options.clone()}
                        prompt={self.l10n.text("strip-layout-cell")}
                        menu_headed=false
                        button={button}
                        extra={extra}
                        onchange={link.callback(move |widget| Msg::SetWidget(index, col, widget))}
                    />
                }
            });

            let full = row.cells().len() >= MAX_COLUMNS;

            let mut title = self.l10n.msg("strip-layout-row", &args([("row", index + 1)]));
            title.push_str(&self.l10n.text("strip-layout-row-drag"));

            let class = classes!(
                class::LAYOUT_ROW,
                cluster(Gap::Snug, Justify::Start, Align::Stretch, false, false),
                self.row_drag
                    .is_some_and(|drag| drag.source == index)
                    .then_some(class::DRAGGING),
                self.row_drag
                    .is_some_and(|drag| drag.landing == Some(index))
                    .then_some(class::DROP_TARGET),
            );

            let carry_start = link.callback(move |event: DragEvent| {
                if let Some(transfer) = event.data_transfer() {
                    transfer.set_effect_allowed("move");
                    _ = transfer.set_data("text/plain", "layout-row");
                }

                Msg::CarryRow(index)
            });

            let carry_over = link.callback(move |event: DragEvent| {
                event.prevent_default();

                if let Some(transfer) = event.data_transfer() {
                    transfer.set_drop_effect("move");
                }

                Msg::CarryOverRow(index)
            });

            let carry_drop = link.callback(move |event: DragEvent| {
                event.prevent_default();
                Msg::CarryDropRow(index)
            });

            html! {
                <div
                    {class}
                    data-test="layout-row"
                    key={index}
                    ondragover={carry_over}
                    ondragleave={link.callback(move |_: DragEvent| Msg::CarryOffRow(index))}
                    ondrop={carry_drop}
                >
                    <button
                        type="button"
                        class={class::JOINED_GRIP}
                        ref={if self.row_menu == Some(index) { self.row_anchor.clone() } else { Default::default() }}
                        data-test="layout-row-menu"
                        draggable="true"
                        {title}
                        ondragstart={carry_start}
                        ondragend={link.callback(|_: DragEvent| Msg::CarryRowEnd)}
                        onclick={link.callback(move |_: MouseEvent| Msg::RowMenu(Some(index)))}
                    >
                        <icon name="bars-3" />
                    </button>

                    { for cells }

                    if !full {
                        <button
                            type="button"
                            class={class::LAYOUT_ADD}
                            data-test="layout-add-column"
                            title={self.l10n.text("strip-layout-add-column")}
                            onclick={link.callback(move |_: MouseEvent| Msg::AddColumn(index))}
                        >
                            <icon name="plus" />
                        </button>
                    }
                </div>
            }
        });

        let row_menu = self.row_menu.map(|index| {
            let last = index + 1 >= layout.rows().len();

            html! {
                <ContextMenu
                    icon="bars-3"
                    prompt={self.l10n.msg("strip-layout-row", &args([("row", index + 1)]))}
                    anchor={self.row_anchor.clone()}
                    on_close={link.callback(|()| Msg::RowMenu(None))}
                >
                    <menu-group>
                        <MenuItem
                            disabled={index == 0}
                            test="layout-row-up"
                            onclick={link.callback(move |_: MouseEvent| Msg::MoveRow(index, false))}
                        >
                            <icon name="arrow-up" class={class::MENU_GLYPH} />
                            <span>{self.l10n.text("strip-layout-row-up")}</span>
                        </MenuItem>

                        <MenuItem
                            disabled={last}
                            test="layout-row-down"
                            onclick={link.callback(move |_: MouseEvent| Msg::MoveRow(index, true))}
                        >
                            <icon name="arrow-down" class={class::MENU_GLYPH} />
                            <span>{self.l10n.text("strip-layout-row-down")}</span>
                        </MenuItem>
                    </menu-group>

                    <separator />

                    <menu-group>
                        <MenuItem
                            danger=true
                            test="layout-row-remove"
                            onclick={link.callback(move |_: MouseEvent| Msg::RemoveRow(index))}
                        >
                            <icon name="trash" class={classes!(class::MENU_GLYPH, class::DANGER)} />
                            <span>{self.l10n.text("strip-layout-row-remove")}</span>
                        </MenuItem>
                    </menu-group>
                </ContextMenu>
            }
        });

        html! {
            <>
            <div class={classes!(stack(Gap::Snug), class::LAYOUT_EDITOR)} data-test={ctx.props().test.clone()}>
                if layout.rows().is_empty() {
                    <span class={class::EMPTY_NOTE}>{self.l10n.text("strip-layout-empty")}</span>
                }

                { for rows }

                if layout.rows().len() < MAX_ROWS {
                    <button
                        type="button"
                        class={class::LAYOUT_ADD_ROW}
                        data-test="layout-add-row"
                        title={self.l10n.text("strip-layout-add-row")}
                        onclick={link.callback(|_: MouseEvent| Msg::AddRow)}
                    >
                        <icon name="plus" />
                        <span>{self.l10n.text("strip-layout-add-row")}</span>
                    </button>
                }
            </div>

            {row_menu}
            </>
        }
    }
}
