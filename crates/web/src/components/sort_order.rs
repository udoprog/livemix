//! **The order a browsing list stands in**: by one of its columns, either
//! way. Each list chooses its own, and this browser remembers it, the way it
//! remembers where the tracks view was looking: it is one viewer's business,
//! not the desk's.

use std::cmp::Reverse;

use sockel::{Align, ClusterProps, Gap, Justify};
use web_sys::{MouseEvent, Storage};
use yew::prelude::*;

use crate::class;
use crate::ctx::use_ctx;
use crate::l10n::{Phrases, args};

/// A column a browsing list can be ordered by. `Size` is whatever the list
/// measures its things in: a recording's length, a project's lanes, a removed
/// file's bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SortColumn {
    Name,
    Modified,
    Size,
}

impl SortColumn {
    const ALL: [Self; 3] = [Self::Name, Self::Modified, Self::Size];

    fn stored(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Modified => "modified",
            Self::Size => "size",
        }
    }

    fn heading_class(self) -> &'static str {
        match self {
            Self::Name => class::SORT_HEADING_NAME,
            Self::Modified => class::SORT_HEADING_MODIFIED,
            Self::Size => class::SORT_HEADING_SIZE,
        }
    }

    /// Which way a column runs when it is first chosen: names from A, the
    /// rest from the newest or largest.
    fn descending_first(self) -> bool {
        self != Self::Name
    }
}

/// One way to order a list: a column, and which way it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sort {
    pub(crate) column: SortColumn,
    pub(crate) descending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            column: SortColumn::Modified,
            descending: true,
        }
    }
}

impl Sort {
    fn stored(self) -> String {
        let direction = if self.descending {
            "descending"
        } else {
            "ascending"
        };

        format!("{}-{direction}", self.column.stored())
    }

    fn parse(raw: &str) -> Option<Self> {
        let (column, direction) = raw.rsplit_once('-')?;
        let column = SortColumn::ALL
            .into_iter()
            .find(|candidate| candidate.stored() == column)?;
        let descending = match direction {
            "descending" => true,
            "ascending" => false,
            _ => return None,
        };

        Some(Self { column, descending })
    }

    /// The order a press on `column`'s heading asks for: the other way
    /// round when it is the column in force, and that column's own first
    /// way when it is not.
    pub(crate) fn pressed(self, column: SortColumn) -> Self {
        if column == self.column {
            Self {
                column,
                descending: !self.descending,
            }
        } else {
            Self {
                column,
                descending: column.descending_first(),
            }
        }
    }

    /// The order `list` was last left in by this browser, newest modified
    /// first when it has none or cannot be read.
    pub(crate) fn load(list: &str) -> Self {
        storage()
            .and_then(|storage| storage.get_item(&storage_key(list)).ok().flatten())
            .and_then(|raw| Self::parse(&raw))
            .unwrap_or_default()
    }

    /// Remember this order for `list`. Best effort: a browser that refuses
    /// the write keeps the order until the list is closed.
    pub(crate) fn store(self, list: &str) {
        if let Some(storage) = storage() {
            let _ = storage.set_item(&storage_key(list), &self.stored());
        }
    }

    /// Put `items` in this order. Names compare without regard to case, and
    /// a tie falls to the name and then to the newest, so the order never
    /// depends on how the desk happened to list things.
    pub(crate) fn sort<T>(
        self,
        items: &mut [T],
        name: impl Fn(&T) -> String,
        modified: impl Fn(&T) -> u64,
        size: impl Fn(&T) -> u64,
    ) {
        let name = |item: &T| name(item).to_lowercase();

        match (self.column, self.descending) {
            (SortColumn::Name, false) => {
                items.sort_by_cached_key(|item| (name(item), Reverse(modified(item))))
            }
            (SortColumn::Name, true) => {
                items.sort_by_cached_key(|item| (Reverse(name(item)), Reverse(modified(item))))
            }
            (SortColumn::Modified, false) => {
                items.sort_by_cached_key(|item| (modified(item), name(item)))
            }
            (SortColumn::Modified, true) => {
                items.sort_by_cached_key(|item| (Reverse(modified(item)), name(item)))
            }
            (SortColumn::Size, false) => {
                items.sort_by_cached_key(|item| (size(item), name(item), Reverse(modified(item))))
            }
            (SortColumn::Size, true) => items.sort_by_cached_key(|item| {
                (Reverse(size(item)), name(item), Reverse(modified(item)))
            }),
        }
    }

    /// The words for which way this order runs.
    fn direction(self) -> &'static str {
        match (self.column, self.descending) {
            (SortColumn::Name, false) => "sort-name",
            (SortColumn::Name, true) => "sort-name-descending",
            (SortColumn::Modified, true) => "sort-newest",
            (SortColumn::Modified, false) => "sort-oldest",
            (SortColumn::Size, true) => "sort-largest",
            (SortColumn::Size, false) => "sort-smallest",
        }
    }
}

fn storage_key(list: &str) -> String {
    format!("{list}-sort")
}

fn storage() -> Option<Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

#[derive(Properties, PartialEq)]
pub(crate) struct SortHeaderProps {
    /// The list's own name in `data-test`, as in `library-sort-name`.
    pub(crate) test: &'static str,
    pub(crate) sort: Sort,
    /// What the modified column is called in this list.
    pub(crate) modified: AttrValue,
    /// What the size column is called in this list.
    pub(crate) size: AttrValue,
    pub(crate) onsort: Callback<Sort>,
    #[prop_or_default]
    pub(crate) lead: SortLead,
    #[prop_or_default]
    pub(crate) trail: SortTrail,
}

/// What a list's rows hold ahead of their names, which the heading must
/// clear to stand over them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SortLead {
    #[default]
    None,
    PressNested,
    Glyph,
    Text,
}

impl SortLead {
    fn class(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::PressNested => Some(class::LEAD_PRESS_NESTED),
            Self::Glyph => Some(class::LEAD_GLYPH),
            Self::Text => Some(class::LEAD_TEXT),
        }
    }
}

/// What a list's rows hold after their last column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SortTrail {
    #[default]
    None,
    Press,
    Text,
}

impl SortTrail {
    fn class(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Press => Some(class::TRAIL_PRESS),
            Self::Text => Some(class::TRAIL_TEXT),
        }
    }
}

/// **The headings over a browsing list's columns**. A press on one orders
/// the list by it, a second press turns it round, and an arrow marks the
/// heading in force.
#[function_component]
pub(crate) fn SortHeader(props: &SortHeaderProps) -> Html {
    let l10n = use_ctx::<Phrases>();

    let heading = |column: SortColumn, label: AttrValue| {
        let active = props.sort.column == column;
        let sort = props.sort;
        let onsort = props.onsort.clone();
        let title = if active {
            l10n.msg(
                "sort-column-active",
                &args([("direction", l10n.text(sort.direction()).to_string())]),
            )
        } else {
            l10n.text("sort-column-hint").to_string()
        };
        let direction = (active).then_some(if sort.descending {
            "descending"
        } else {
            "ascending"
        });

        html! {
            <button
                type="button"
                class={classes!(class::SORT_HEADING, column.heading_class(), active.then_some(class::ACTIVE))}
                data-test={format!("{}-sort-{}", props.test, column.stored())}
                data-direction={direction}
                {title}
                onclick={Callback::from(move |_: MouseEvent| onsort.emit(sort.pressed(column)))}
            >
                <span class={class::SORT_HEADING_LABEL}>{label}</span>
                if active {
                    <icon class={class::SORT_ARROW} name={if sort.descending { "arrow-small-down" } else { "arrow-small-up" }} />
                }
            </button>
        }
    };

    html! {
        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::SORT_HEADER, props.lead.class(), props.trail.class())} data-test={format!("{}-sort-header", props.test)}>
            {heading(SortColumn::Name, l10n.text("sort-column-name").into())}
            {heading(SortColumn::Modified, props.modified.clone())}
            {heading(SortColumn::Size, props.size.clone())}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{Sort, SortColumn, SortLead, SortTrail};
    use crate::class;

    #[test]
    fn lead_and_trail_classes() {
        assert_eq!(SortLead::None.class(), None);
        assert_eq!(
            SortLead::PressNested.class(),
            Some(class::LEAD_PRESS_NESTED)
        );
        assert_eq!(SortLead::Glyph.class(), Some(class::LEAD_GLYPH));
        assert_eq!(SortTrail::None.class(), None);
        assert_eq!(SortTrail::Press.class(), Some(class::TRAIL_PRESS));
        assert_eq!(SortTrail::Text.class(), Some(class::TRAIL_TEXT));
    }

    fn sorted(column: SortColumn, descending: bool) -> Vec<&'static str> {
        let mut items = vec![
            ("beta", 20, 3),
            ("Alpha", 10, 1),
            ("gamma", 30, 1),
            ("alpha", 40, 2),
        ];
        Sort { column, descending }.sort(
            &mut items,
            |item| item.0.to_owned(),
            |item| item.1,
            |item| item.2,
        );
        items.into_iter().map(|item| item.0).collect()
    }

    #[test]
    fn each_order_puts_the_list_where_it_says() {
        use SortColumn::*;

        assert_eq!(sorted(Modified, true), ["alpha", "gamma", "beta", "Alpha"]);
        assert_eq!(sorted(Modified, false), ["Alpha", "beta", "gamma", "alpha"]);
        assert_eq!(sorted(Name, false), ["alpha", "Alpha", "beta", "gamma"]);
        assert_eq!(sorted(Name, true), ["gamma", "beta", "alpha", "Alpha"]);
        assert_eq!(sorted(Size, true), ["beta", "alpha", "Alpha", "gamma"]);
        assert_eq!(sorted(Size, false), ["Alpha", "gamma", "alpha", "beta"]);
    }

    /// **A press on a heading turns its column round, or starts another
    /// column its own way**: names from A, the rest newest or largest first.
    #[test]
    fn a_heading_press_turns_round_or_starts_its_own_way() {
        let newest = Sort::default();
        assert_eq!(newest.column, SortColumn::Modified);
        assert!(newest.descending);

        let oldest = newest.pressed(SortColumn::Modified);
        assert_eq!(oldest.column, SortColumn::Modified);
        assert!(!oldest.descending);

        let by_name = oldest.pressed(SortColumn::Name);
        assert_eq!(by_name.column, SortColumn::Name);
        assert!(!by_name.descending);
        assert!(by_name.pressed(SortColumn::Name).descending);

        let largest = by_name.pressed(SortColumn::Size);
        assert_eq!(largest.column, SortColumn::Size);
        assert!(largest.descending);
        assert_eq!(largest.pressed(SortColumn::Modified), newest);
    }

    /// **A stored order reads back as itself**, and anything else in its
    /// place reads as nothing.
    #[test]
    fn a_stored_order_reads_back_as_itself() {
        for column in SortColumn::ALL {
            for descending in [false, true] {
                let sort = Sort { column, descending };
                assert_eq!(Sort::parse(&sort.stored()), Some(sort));
            }
        }

        assert_eq!(Sort::parse("newest"), None);
        assert_eq!(Sort::parse("name-sideways"), None);
        assert_eq!(Sort::parse(""), None);
    }
}
