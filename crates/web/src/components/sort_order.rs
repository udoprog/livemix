//! **The order a browsing list stands in**: newest or oldest first, or by
//! name either way. Each list chooses its own, and this browser remembers it,
//! the way it remembers where the tracks view was looking: it is one viewer's
//! business, not the desk's.

use std::cmp::Reverse;

use web_sys::Storage;
use yew::prelude::*;

use crate::ctx::use_ctx;
use crate::l10n::Phrases;
use crate::ui::{ContextMenu, MenuRow};

/// One way to order a list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SortOrder {
    #[default]
    Newest,
    Oldest,
    Name,
    NameDescending,
}

impl SortOrder {
    const ALL: [Self; 4] = [Self::Newest, Self::Oldest, Self::Name, Self::NameDescending];

    fn stored(self) -> &'static str {
        match self {
            Self::Newest => "newest",
            Self::Oldest => "oldest",
            Self::Name => "name",
            Self::NameDescending => "name-descending",
        }
    }

    /// The order's row in the menu, and the words on it.
    fn row(self) -> &'static str {
        match self {
            Self::Newest => "sort-newest",
            Self::Oldest => "sort-oldest",
            Self::Name => "sort-name",
            Self::NameDescending => "sort-name-descending",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|order| order.stored() == raw)
    }

    /// The order `list` was last left in by this browser, newest first when
    /// it has none or cannot be read.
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
            let _ = storage.set_item(&storage_key(list), self.stored());
        }
    }

    /// Put `items` in this order. Names compare without regard to case, and
    /// a tie in one key falls to the other, newest first, so the order never
    /// depends on how the desk happened to list things.
    pub(crate) fn sort<T>(
        self,
        items: &mut [T],
        name: impl Fn(&T) -> String,
        when: impl Fn(&T) -> u64,
    ) {
        let name = |item: &T| name(item).to_lowercase();

        match self {
            Self::Newest => items.sort_by_cached_key(|item| (Reverse(when(item)), name(item))),
            Self::Oldest => items.sort_by_cached_key(|item| (when(item), name(item))),
            Self::Name => items.sort_by_cached_key(|item| (name(item), Reverse(when(item)))),
            Self::NameDescending => {
                items.sort_by_cached_key(|item| (Reverse(name(item)), Reverse(when(item))))
            }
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
pub(crate) struct SortMenuProps {
    /// Where the menu hangs from: the press that opened it.
    pub(crate) anchor: NodeRef,
    pub(crate) order: SortOrder,
    /// What the newest and oldest orders go by, in the reader's words.
    pub(crate) when_hint: AttrValue,
    pub(crate) onchoose: Callback<SortOrder>,
    pub(crate) on_close: Callback<()>,
}

/// **The choice of order**, one row per order with a radio mark on the one
/// in force.
#[function_component]
pub(crate) fn SortMenu(props: &SortMenuProps) -> Html {
    let l10n = use_ctx::<Phrases>();

    html! {
        <ContextMenu
            icon="bars-arrow-down"
            prompt={l10n.text("sort-menu")}
            anchor={props.anchor.clone()}
            on_close={props.on_close.clone()}
        >
            <menu-group data-test="sort-menu">
                {for SortOrder::ALL.into_iter().map(|order| {
                    let title = match order {
                        SortOrder::Newest | SortOrder::Oldest => props.when_hint.clone(),
                        SortOrder::Name | SortOrder::NameDescending => {
                            l10n.text(order.row()).into()
                        }
                    };
                    let onchoose = props.onchoose.clone();

                    MenuRow::new(
                        order.row(),
                        icon(order),
                        title,
                        l10n.text(order.row()),
                        Callback::from(move |_: MouseEvent| onchoose.emit(order)),
                    )
                    .choice(order == props.order)
                    .render()
                })}
            </menu-group>
        </ContextMenu>
    }
}

fn icon(order: SortOrder) -> &'static str {
    match order {
        SortOrder::Newest | SortOrder::NameDescending => "bars-arrow-down",
        SortOrder::Oldest | SortOrder::Name => "bars-arrow-up",
    }
}

#[cfg(test)]
mod tests {
    use super::SortOrder;

    fn sorted(order: SortOrder) -> Vec<&'static str> {
        let mut items = vec![("beta", 20), ("Alpha", 10), ("gamma", 30), ("alpha", 40)];
        order.sort(&mut items, |item| item.0.to_owned(), |item| item.1);
        items.into_iter().map(|item| item.0).collect()
    }

    /// **Each order puts a list where it says**, names compared without
    /// regard to case and a tie in one key broken by the other, newest first.
    #[test]
    fn each_order_puts_the_list_where_it_says() {
        assert_eq!(
            sorted(SortOrder::Newest),
            ["alpha", "gamma", "beta", "Alpha"]
        );
        assert_eq!(
            sorted(SortOrder::Oldest),
            ["Alpha", "beta", "gamma", "alpha"]
        );
        assert_eq!(sorted(SortOrder::Name), ["alpha", "Alpha", "beta", "gamma"]);
        assert_eq!(
            sorted(SortOrder::NameDescending),
            ["gamma", "beta", "alpha", "Alpha"]
        );
    }

    /// **A stored order reads back as itself**, and anything else in its
    /// place reads as nothing.
    #[test]
    fn a_stored_order_reads_back_as_itself() {
        for order in SortOrder::ALL {
            assert_eq!(SortOrder::parse(order.stored()), Some(order));
        }

        assert_eq!(SortOrder::parse("sideways"), None);
        assert_eq!(SortOrder::parse(""), None);
    }
}
