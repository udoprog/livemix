//! Controls pinned to the tray, each drawn by what kind of control it is.

/// How many presses a range's whole travel takes in the menu.
const RANGE_PRESSES: i32 = 20;

/// One pinned control. Its position is an integer along its travel, the same
/// one a press hands back in [`Command::SetWidget`][crate::Command::SetWidget].
#[derive(Debug, Clone, PartialEq)]
pub struct Widget {
    /// What the control is remembered by, handed back untouched.
    pub id: String,
    /// What the menu calls it.
    pub name: String,
    pub kind: WidgetKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WidgetKind {
    /// Something on or off, drawn as a checkmark.
    Toggle { on: bool },
    /// A travel with more than two stops, drawn with its reading and presses
    /// that nudge it, since a menu has no slider.
    Range {
        position: i32,
        min: i32,
        max: i32,
        /// What the position reads as, such as `-6.0 dB`.
        reading: String,
    },
    /// One of a few named choices, drawn as a submenu of them. The position
    /// is the index of the chosen one.
    Choice { position: i32, choices: Vec<String> },
}

impl Widget {
    /// What the menu line says: the name, and for a range or a choice where it
    /// stands.
    pub fn label(&self) -> String {
        match &self.kind {
            WidgetKind::Toggle { .. } => self.name.clone(),
            WidgetKind::Range { reading, .. } => format!("{}  {reading}", self.name),
            WidgetKind::Choice { position, choices } => {
                match usize::try_from(*position)
                    .ok()
                    .and_then(|at| choices.get(at))
                {
                    Some(choice) => format!("{}  {choice}", self.name),
                    None => self.name.clone(),
                }
            }
        }
    }

    /// Whether two widgets need the same lines, so one can stand in for the
    /// other without the menu being laid out again.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) fn same_shape(&self, other: &Self) -> bool {
        self.id == other.id
            && match (&self.kind, &other.kind) {
                (WidgetKind::Toggle { .. }, WidgetKind::Toggle { .. }) => true,
                (WidgetKind::Range { .. }, WidgetKind::Range { .. }) => true,
                (WidgetKind::Choice { choices: a, .. }, WidgetKind::Choice { choices: b, .. }) => {
                    a == b
                }
                _ => false,
            }
    }

    /// Where a press `toward` the top (positive) or the bottom (negative) of a
    /// range puts it, or `None` where it would not move. A toggle flips
    /// whichever way it is pressed.
    pub fn nudged(&self, toward: i32) -> Option<i32> {
        match &self.kind {
            WidgetKind::Toggle { on } => Some(i32::from(!on)),
            WidgetKind::Range {
                position, min, max, ..
            } => {
                let step = ((max - min) / RANGE_PRESSES).max(1);
                let next = position
                    .saturating_add(toward.signum().saturating_mul(step))
                    .clamp(*min, *max);
                (next != *position).then_some(next)
            }
            WidgetKind::Choice { position, choices } => {
                let last = i32::try_from(choices.len()).ok()?.checked_sub(1)?;
                let next = position.saturating_add(toward.signum()).clamp(0, last);
                (next != *position).then_some(next)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Widget, WidgetKind};

    fn range(position: i32) -> Widget {
        Widget {
            id: String::from("bus:1/gain"),
            name: String::from("Main fader"),
            kind: WidgetKind::Range {
                position,
                min: 0,
                max: 1000,
                reading: String::from("0.0 dB"),
            },
        }
    }

    #[test]
    fn a_range_nudges_by_a_twentieth_and_stops_at_its_ends() {
        assert_eq!(range(500).nudged(1), Some(550));
        assert_eq!(range(500).nudged(-3), Some(450));
        assert_eq!(range(980).nudged(1), Some(1000));
        assert_eq!(range(1000).nudged(1), None);
        assert_eq!(range(0).nudged(-1), None);
    }

    #[test]
    fn a_short_range_still_moves_one_stop() {
        let widget = Widget {
            kind: WidgetKind::Range {
                position: 2,
                min: 0,
                max: 4,
                reading: String::from("2"),
            },
            ..range(0)
        };

        assert_eq!(widget.nudged(1), Some(3));
    }

    #[test]
    fn a_toggle_flips_and_a_choice_steps() {
        let toggle = Widget {
            kind: WidgetKind::Toggle { on: true },
            ..range(0)
        };

        assert_eq!(toggle.nudged(1), Some(0));

        let choice = Widget {
            kind: WidgetKind::Choice {
                position: 1,
                choices: vec![String::from("Low"), String::from("High")],
            },
            ..range(0)
        };

        assert_eq!(choice.nudged(1), None);
        assert_eq!(choice.nudged(-1), Some(0));
        assert_eq!(choice.label(), "Main fader  High");
    }

    #[test]
    fn a_moved_value_keeps_the_shape_and_new_choices_do_not() {
        assert!(range(1).same_shape(&range(900)));

        let choice = |choices: &[&str]| Widget {
            kind: WidgetKind::Choice {
                position: 0,
                choices: choices.iter().map(|c| c.to_string()).collect(),
            },
            ..range(0)
        };

        assert!(choice(&["a", "b"]).same_shape(&choice(&["a", "b"])));
        assert!(!choice(&["a", "b"]).same_shape(&choice(&["a"])));
        assert!(!choice(&["a"]).same_shape(&range(0)));
    }
}
