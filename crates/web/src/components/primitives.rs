//! The shared structures above `<row>`/`<column>`: a section head, a
//! selection bar and a well, each with its modifiers.

use plinth::{Align, Gap, Justify, cluster};
use yew::prelude::*;

/// A group of a band's controls that holds blocks: they stand bare in the
/// band rather than as a segmented row.
pub(crate) fn band_part(ruled: bool) -> Classes {
    classes!(plinth::toolbar_part(ruled), "band-part")
}

/// The line over a section: its title, an optional detail standing at the end
/// of the line, then the section's actions.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SectionHead {
    pub(crate) title: Html,
    pub(crate) detail: Option<Html>,
    pub(crate) actions: Html,
    pub(crate) test: Option<AttrValue>,
    /// Standing on the icon column, as a form row does.
    pub(crate) inset: bool,
}

impl SectionHead {
    /// Without a detail the title takes the line, pushing the actions to its
    /// end.
    pub(crate) fn title_classes(&self) -> Classes {
        classes!(
            "section-head-title",
            self.detail.is_none().then_some("fill")
        )
    }

    pub(crate) fn render(self) -> Html {
        let title = self.title_classes();

        let detail = self.detail.map(|detail| {
            html! {
                <span class="section-head-detail" data-test="section-head-detail">{detail}</span>
            }
        });

        html! {
            <div class={classes!("section-head", self.inset.then_some("inset"))} data-test={self.test}>
                <span class={title}>{self.title}</span>
                {detail}
                {self.actions}
            </div>
        }
    }
}

/// The band under a list that acts on its picked rows: the count, then the
/// presses (`.btn.bar-action`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SelectionBar {
    pub(crate) test: AttrValue,
    pub(crate) count_test: AttrValue,
    pub(crate) count: AttrValue,
    pub(crate) inset: bool,
    pub(crate) actions: Html,
}

impl SelectionBar {
    pub(crate) fn classes(&self) -> Classes {
        classes!("selection-bar", self.inset.then_some("inset"))
    }

    pub(crate) fn render(self, onkeydown: Callback<KeyboardEvent>) -> Html {
        let classes = self.classes();

        html! {
            <div class={classes} data-test={self.test} {onkeydown}>
                <div class={cluster(Gap::Normal, Justify::Start, Align::Center, false, false)}>
                    <span class="fill selection-count" data-test={self.count_test} role="status">{self.count}</span>
                    {self.actions}
                </div>
            </div>
        }
    }
}

/// A sunken ground that holds a list or a reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Well {
    scroll: bool,
}

impl Well {
    pub(crate) const fn new() -> Self {
        Self { scroll: false }
    }

    /// Filling what is left of its column, and scrolling inside it.
    pub(crate) const fn scroll(self) -> Self {
        Self { scroll: true }
    }

    pub(crate) fn classes(self) -> Classes {
        classes!("well", self.scroll.then_some("scroll"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_head_title_fills_without_a_detail() {
        let head = SectionHead::default();
        assert_eq!(head.title_classes().to_string(), "section-head-title fill");

        let head = SectionHead {
            detail: Some(html! { "3" }),
            ..SectionHead::default()
        };
        assert_eq!(head.title_classes().to_string(), "section-head-title");
    }

    #[test]
    fn selection_bar_modifiers() {
        let bar = SelectionBar::default();
        assert_eq!(bar.classes().to_string(), "selection-bar");
        let bar = SelectionBar {
            inset: true,
            ..SelectionBar::default()
        };
        assert_eq!(bar.classes().to_string(), "selection-bar inset");
    }

    #[test]
    fn well_modifiers() {
        assert_eq!(Well::new().classes().to_string(), "well");
        assert_eq!(Well::new().scroll().classes().to_string(), "well scroll");
    }
}
