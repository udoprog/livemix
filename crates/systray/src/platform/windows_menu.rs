//! What the Windows tray menu says, line by line, kept apart from the calls
//! that draw it so it can be checked on any platform.

use crate::Device;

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
pub(crate) fn lines(logs: bool, devices: &[Device]) -> Vec<Line> {
    let mut lines = vec![Line::item("Open livemix", Action::Open), Line::Separator];

    if !devices.is_empty() {
        lines.push(Line::Heading(String::from("Devices used for compensation")));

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
    use crate::Device;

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
        let plain = lines(false, &[]);

        assert_eq!(
            actions(&plain),
            [
                Some(&Action::Open),
                None,
                Some(&Action::Restart),
                Some(&Action::Quit),
            ]
        );

        let with_logs = lines(true, &[]);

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
            lines(true, &devices),
            [
                Line::item("Open livemix", Action::Open),
                Line::Separator,
                Line::Heading(String::from("Devices used for compensation")),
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
        let menu = lines(false, &[device("a&b", "Tom & Jerry", false)]);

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
}
