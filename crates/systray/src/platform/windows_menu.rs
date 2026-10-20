//! What the Windows tray menu says, line by line, kept apart from the calls
//! that draw it so it can be checked on any platform.

use crate::{Device, Widget, WidgetKind};

/// What the user pressed, on its way back to the async side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    Open,
    Logs,
    Restart,
    Quit,
    /// Carries the state the device is to be switched to, decided from what
    /// the menu showed when it was opened.
    Device {
        id: String,
        active: bool,
    },
    /// A pinned control, with the position it is to be moved to.
    Widget {
        id: String,
        position: i32,
    },
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Line {
    Item {
        text: String,
        action: Action,
        checked: Option<bool>,
    },
    /// Greyed text naming the group below it.
    Heading(String),
    Separator,
}

impl Line {
    fn item(text: &str, action: Action) -> Self {
        Line::Item {
            text: text.to_owned(),
            action,
            checked: None,
        }
    }
}

/// The menu's lines, in order. A press is reported by position, so
/// [`action_at`] must be read against the same lines the menu was built from.
pub(crate) fn lines(logs: bool, devices: &[Device], widgets: &[Widget]) -> Vec<Line> {
    let mut lines = vec![Line::item("Open livemix", Action::Open), Line::Separator];

    if !widgets.is_empty() {
        for widget in widgets {
            widget_lines(&mut lines, widget);
        }

        lines.push(Line::Separator);
    }

    if !devices.is_empty() {
        lines.push(Line::Heading(String::from("Used devices")));

        for device in devices {
            lines.push(Line::Item {
                text: label(&device.name),
                action: Action::Device {
                    id: device.id.clone(),
                    active: !device.active,
                },
                checked: Some(device.active),
            });
        }

        lines.push(Line::Separator);
    }

    if logs {
        lines.push(Line::item("Open log folder", Action::Logs));
        lines.push(Line::Separator);
    }

    lines.push(Line::item("Restart", Action::Restart));
    lines.push(Line::item("Quit", Action::Quit));
    lines
}

/// A Windows tray menu here is one flat list, so a pinned control is a
/// checkmark, or a heading saying where it stands followed by its presses.
fn widget_lines(lines: &mut Vec<Line>, widget: &Widget) {
    let press = |position| Action::Widget {
        id: widget.id.clone(),
        position,
    };

    match &widget.kind {
        WidgetKind::Toggle { on } => lines.push(Line::Item {
            text: label(&widget.name),
            action: press(i32::from(!on)),
            checked: Some(*on),
        }),
        WidgetKind::Range { .. } => {
            lines.push(Line::Heading(label(&widget.label())));

            for (text, toward) in [("Raise", 1), ("Lower", -1)] {
                if let Some(position) = widget.nudged(toward) {
                    lines.push(Line::item(text, press(position)));
                }
            }
        }
        WidgetKind::Choice { position, choices } => {
            lines.push(Line::Heading(label(&widget.name)));

            for (at, choice) in choices.iter().enumerate() {
                let at = at as i32;

                lines.push(Line::Item {
                    text: label(choice),
                    action: press(at),
                    checked: Some(at == *position),
                });
            }
        }
    }
}

/// What pressing the line at `at` does, or `None` for a heading, a separator
/// or a position the menu does not have.
pub(crate) fn action_at(lines: &[Line], at: usize) -> Option<&Action> {
    match lines.get(at)? {
        Line::Item { action, .. } => Some(action),
        Line::Heading(..) | Line::Separator => None,
    }
}

/// A menu reads `&` as the start of a keyboard shortcut, so a device name has
/// it doubled to be shown as written.
fn label(name: &str) -> String {
    name.replace('&', "&&")
}

#[cfg(test)]
mod tests {
    use super::{Action, Line, action_at, lines};
    use crate::{Device, Widget, WidgetKind};

    fn device(id: &str, name: &str, active: bool) -> Device {
        Device {
            id: id.to_owned(),
            name: name.to_owned(),
            active,
        }
    }

    fn actions(lines: &[Line]) -> Vec<Option<&Action>> {
        (0..lines.len()).map(|at| action_at(lines, at)).collect()
    }

    /// **A press is named by where it sits, so the table has to move with the
    /// menu.**
    #[test]
    fn a_menu_says_what_each_of_its_positions_does() {
        let plain = lines(false, &[], &[]);

        assert_eq!(
            actions(&plain),
            [
                Some(&Action::Open),
                None,
                Some(&Action::Restart),
                Some(&Action::Quit),
            ]
        );

        let with_logs = lines(true, &[], &[]);

        assert_eq!(
            actions(&with_logs),
            [
                Some(&Action::Open),
                None,
                Some(&Action::Logs),
                None,
                Some(&Action::Restart),
                Some(&Action::Quit),
            ]
        );

        assert_eq!(action_at(&plain, 1), None);
        assert_eq!(action_at(&plain, 9), None);
    }

    #[test]
    fn each_device_is_a_checkmark_under_its_heading() {
        let devices = [
            device("hdmi", "HDMI speakers", true),
            device("headset", "Headset", false),
        ];

        assert_eq!(
            lines(true, &devices, &[]),
            [
                Line::item("Open livemix", Action::Open),
                Line::Separator,
                Line::Heading(String::from("Used devices")),
                Line::Item {
                    text: String::from("HDMI speakers"),
                    action: Action::Device {
                        id: String::from("hdmi"),
                        active: false,
                    },
                    checked: Some(true),
                },
                Line::Item {
                    text: String::from("Headset"),
                    action: Action::Device {
                        id: String::from("headset"),
                        active: true,
                    },
                    checked: Some(false),
                },
                Line::Separator,
                Line::item("Open log folder", Action::Logs),
                Line::Separator,
                Line::item("Restart", Action::Restart),
                Line::item("Quit", Action::Quit),
            ]
        );
    }

    /// Pressing a device asks for the opposite of what the menu showed, and the
    /// heading above the devices does nothing.
    #[test]
    fn pressing_a_device_asks_for_the_opposite_of_its_state() {
        let menu = lines(
            false,
            &[
                device("hdmi", "HDMI speakers", true),
                device("headset", "Headset", false),
            ],
            &[],
        );

        assert_eq!(action_at(&menu, 2), None);

        assert_eq!(
            action_at(&menu, 3),
            Some(&Action::Device {
                id: String::from("hdmi"),
                active: false,
            })
        );

        assert_eq!(
            action_at(&menu, 4),
            Some(&Action::Device {
                id: String::from("headset"),
                active: true,
            })
        );

        assert_eq!(action_at(&menu, 5), None);
        assert_eq!(action_at(&menu, 7), Some(&Action::Quit));
    }

    /// A device named with an ampersand shows it rather than underlining the
    /// next letter, and the id handed back is untouched.
    #[test]
    fn an_ampersand_in_a_device_name_is_shown() {
        let menu = lines(false, &[device("a&b", "Tom & Jerry", false)], &[]);

        assert_eq!(
            menu[3],
            Line::Item {
                text: String::from("Tom && Jerry"),
                action: Action::Device {
                    id: String::from("a&b"),
                    active: true,
                },
                checked: Some(false),
            }
        );
    }

    /// Pinned controls stand under Open, before the devices: a toggle is a
    /// checkmark, a range its reading and the presses that would move it, and
    /// a choice its name over one checked line per choice.
    #[test]
    fn pinned_controls_are_flat_lines_that_say_where_they_move_to() {
        let widget = |id: &str, kind| Widget {
            id: id.to_owned(),
            name: id.to_owned(),
            kind,
        };

        let menu = lines(
            false,
            &[],
            &[
                widget("play", WidgetKind::Toggle { on: false }),
                widget(
                    "fader",
                    WidgetKind::Range {
                        position: 100,
                        min: 0,
                        max: 100,
                        reading: String::from("100%"),
                    },
                ),
                widget(
                    "mode",
                    WidgetKind::Choice {
                        position: 1,
                        choices: vec![String::from("Low"), String::from("High")],
                    },
                ),
            ],
        );

        let press = |id: &str, position| Action::Widget {
            id: id.to_owned(),
            position,
        };

        assert_eq!(
            menu[2..9],
            [
                Line::Item {
                    text: String::from("play"),
                    action: press("play", 1),
                    checked: Some(false),
                },
                Line::Heading(String::from("fader  100%")),
                Line::item("Lower", press("fader", 95)),
                Line::Heading(String::from("mode")),
                Line::Item {
                    text: String::from("Low"),
                    action: press("mode", 0),
                    checked: Some(false),
                },
                Line::Item {
                    text: String::from("High"),
                    action: press("mode", 1),
                    checked: Some(true),
                },
                Line::Separator,
            ]
        );
    }
}
