//! A list where rows are edited, acted on, and added to.

use crate::class;
use yew::prelude::*;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) class: Classes,
    /// What e2e reads the whole table under.
    pub(crate) test: AttrValue,
    /// One label per column, in `columns`' own order, laid over the table's
    /// grid the same way a row is so each lands above its own column. Absent
    /// where a table is short enough, or plain enough, that a reader does not
    /// need telling what a column holds.
    #[prop_or_default]
    pub(crate) headings: Option<Html>,
    /// The track list the rows are laid on, where the three the stylesheet
    /// falls back to are not the shape of them.
    #[prop_or_default]
    pub(crate) columns: Option<AttrValue>,
    /// What to say where the list holds nothing. Whether it holds nothing is
    /// the caller's to say and not this table's to guess: one still waiting on
    /// its first answer has no rows without being empty.
    #[prop_or_default]
    pub(crate) empty: Option<AttrValue>,
    /// What e2e reads that line under, where it reads it at all.
    #[prop_or_default]
    pub(crate) empty_test: Option<AttrValue>,
    /// The press that makes the next one. Absent where a list is only read, or
    /// where the add has opened into a draft row the caller puts in itself.
    #[prop_or_default]
    pub(crate) onadd: Option<Callback<MouseEvent>>,
    #[prop_or_default]
    pub(crate) add_test: Option<AttrValue>,
    #[prop_or_default]
    pub(crate) add_title: Option<AttrValue>,
    /// What the add press says beside its plus, like "Add a row".
    #[prop_or_default]
    pub(crate) add_label: Option<AttrValue>,
    pub(crate) children: Html,
}

/// **A list whose rows are edited, acted on and added to**, which is what
/// `.data-table` is not: that one is a reading.
///
/// The wrapper is the whole grid and `columns` is the only thing that shapes it
/// — which is why a row that borrowed the reading table's grid came out wrapped.
/// A row spans the whole of it and takes those columns back through
/// `grid-template-columns: subgrid`, so a cell still lands in the table's own
/// column while the row stays an element of its own: something to hang a rule
/// between rows on, and a hover. It was `display: contents`, which is the same
/// alignment and nothing to paint, and a five-column list of set-aside takes
/// read as one smear because of it.
///
/// The add is a ghost where the thing goes and it is a bare `+`, said here once
/// rather than at every foot.
#[function_component]
pub(crate) fn EntityTable(props: &Props) -> Html {
    let style = props
        .columns
        .as_ref()
        .map(|columns| format!("--entity-columns: {columns};"));

    html! {
        <div class={classes!(class::ENTITY_TABLE, class::FORM_WIDE, props.class.clone())} data-test={props.test.clone()} {style}>
            if let Some(headings) = &props.headings {
                <div class={class::ENTITY_HEADS}>{headings.clone()}</div>
            }

            if let Some(empty) = &props.empty {
                <span class={class::ENTITY_EMPTY} data-test={props.empty_test.clone()}>
                    {empty.clone()}
                </span>
            }

            {props.children.clone()}

            if let Some(onadd) = &props.onadd {
                <button
                    type="button"
                    class={class::ENTITY_GHOST}
                    data-test={props.add_test.clone()}
                    title={props.add_title.clone()}
                    onclick={onadd.clone()}
                >
                    <icon name="plus" />
                    if let Some(label) = &props.add_label {
                        <span>{label.clone()}</span>
                    }
                </button>
            }
        </div>
    }
}
