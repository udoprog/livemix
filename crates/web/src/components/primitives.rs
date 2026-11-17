//! The shared structures above `<row>`/`<column>`: a section head, a
//! selection bar, a panel and a well, each with its modifiers.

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
                <row class="center">
                    <span class="fill selection-count" data-test={self.count_test} role="status">{self.count}</span>
                    {self.actions}
                </row>
            </div>
        }
    }
}

/// A ground standing over a list or a view, holding what it is narrowed to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Panel {
    line: bool,
    pill: bool,
    bare: bool,
    centered: bool,
    menu: bool,
}

impl Panel {
    pub(crate) const fn new() -> Self {
        Self {
            line: false,
            pill: false,
            bare: false,
            centered: false,
            menu: false,
        }
    }

    /// Laid out as one line rather than a column.
    pub(crate) const fn line(self) -> Self {
        Self { line: true, ..self }
    }

    /// A rounded primary-tinted chip of a line, for a form.
    pub(crate) const fn pill(self) -> Self {
        Self { pill: true, ..self }
    }

    /// Without its own ground or ring: only the spacing.
    pub(crate) const fn bare(self) -> Self {
        Self { bare: true, ..self }
    }

    /// Centred in its column.
    pub(crate) const fn centered(self) -> Self {
        Self {
            centered: true,
            ..self
        }
    }

    /// In menu type rather than form type.
    pub(crate) const fn menu(self) -> Self {
        Self { menu: true, ..self }
    }

    pub(crate) fn classes(self) -> Classes {
        classes!(
            "panel",
            self.line.then_some("line"),
            self.pill.then_some("pill"),
            self.bare.then_some("bare"),
            self.centered.then_some("centered"),
            self.menu.then_some("menu")
        )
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
    fn panel_modifiers() {
        assert_eq!(Panel::new().classes().to_string(), "panel");
        assert_eq!(
            Panel::new().line().pill().classes().to_string(),
            "panel line pill"
        );
        assert_eq!(
            Panel::new().bare().centered().menu().classes().to_string(),
            "panel bare centered menu"
        );
    }

    #[test]
    fn well_modifiers() {
        assert_eq!(Well::new().classes().to_string(), "well");
        assert_eq!(Well::new().scroll().classes().to_string(), "well scroll");
    }
}
