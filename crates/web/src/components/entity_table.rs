//! A list where rows are edited, acted on, and added to.

use yew::prelude::*;

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// What e2e reads the whole table under.
    pub(crate) test: AttrValue,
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
    pub(crate) children: Html,
}

/// **A list whose rows are edited, acted on and added to**, which is what
/// `.data-table` is not: that one is a reading.
///
/// The wrapper is the whole grid. A row is `display: contents`, so its cells are
/// this table's own columns and `columns` is the only thing that shapes them —
/// which is why a row that borrowed the reading table's grid came out wrapped.
/// The add is a ghost where the thing goes and it is a bare `+`, said here once
/// rather than at every foot.
#[function_component]
pub(crate) fn EntityTable(props: &Props) -> Html {
    let style = props
        .columns
        .as_ref()
        .map(|columns| format!("--entity-columns: {columns};"));

    html! {
        <div class="entity-table form-wide" data-test={props.test.clone()} {style}>
            if let Some(empty) = &props.empty {
                <span class="entity-empty" data-test={props.empty_test.clone()}>
                    {empty.clone()}
                </span>
            }

            {props.children.clone()}

            if let Some(onadd) = &props.onadd {
                <button
                    type="button"
                    class="entity-ghost"
                    data-test={props.add_test.clone()}
                    title={props.add_title.clone()}
                    onclick={onadd.clone()}
                >
                    <icon name="plus" />
                </button>
            }
        </div>
    }
}
