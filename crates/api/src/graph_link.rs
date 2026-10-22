//! One standing link between a strip and what a rule finds out in the graph,
//! as its keyed row holds it.

use musli::{Decode, Encode};

use crate::{Direction, Rule, Value, ValueExt};

/// What this build writes. A row of another version is refused whole; see
/// [`GraphLinkConfig::decode`].
const VERSION: u32 = 2;

/// What a link is wired to on the strip's side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Encode, Decode)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum LinkTarget {
    /// A device rule: the rule names whole devices by their node properties,
    /// and their audio channels are spread over the whole strip by `layout`.
    Node { layout: Layout },
    /// A port rule: every port the rule names goes to one strip channel, a
    /// transport index.
    Port { channel: u32 },
}

impl LinkTarget {
    /// The strip channel a port rule is wired to.
    #[inline]
    pub fn channel(self) -> Option<u32> {
        match self {
            LinkTarget::Port { channel } => Some(channel),
            LinkTarget::Node { .. } => None,
        }
    }

    /// The layout a device rule spreads its device by.
    #[inline]
    pub fn layout(self) -> Option<Layout> {
        match self {
            LinkTarget::Node { layout } => Some(layout),
            LinkTarget::Port { .. } => None,
        }
    }

    /// Whether this is a device rule.
    #[inline]
    pub fn is_node(self) -> bool {
        matches!(self, LinkTarget::Node { .. })
    }
}

/// How a device rule lays a device's audio channels over a strip.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Encode, Decode)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum Layout {
    /// Equal widths pair in order, a mono device feeds both sides of a stereo
    /// strip, a mono strip sums everything, and a wider device gives its
    /// first pair.
    #[default]
    Auto,
    /// Start at one device channel, counted from zero: a mono strip takes it,
    /// a stereo strip takes it and the next (or it twice where it is last).
    From { channel: u32 },
}

impl Layout {
    /// Which of `n` device channels feed which of `m` strip channels, as
    /// `(device, strip)` pairs.
    pub fn pairs(self, n: usize, m: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();

        if n == 0 || m == 0 {
            return out;
        }

        match self {
            Layout::Auto => {
                if n == 1 {
                    out.extend((0..m).map(|to| (0, to)));
                } else if m == 1 {
                    out.extend((0..n).map(|from| (from, 0)));
                } else {
                    out.extend((0..n.min(m)).map(|i| (i, i)));
                }
            }
            Layout::From { channel } => {
                let first = channel as usize;

                if first >= n {
                    return out;
                }

                for to in 0..m {
                    let from = first + to;
                    out.push((if from < n { from } else { first }, to));
                }
            }
        }

        out
    }
}

/// The stored envelope of [`GraphLinkConfig`].
#[derive(Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    direction: Direction,
    enabled: bool,
    exclusive: bool,
    rule: Rule,
    target: LinkTarget,
}

/// One graph link, as the keyed row on its port holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphLinkConfig {
    pub target: LinkTarget,
    pub direction: Direction,
    pub rule: Rule,
    pub enabled: bool,
    /// Whether livemix takes every other link off the ports the rule matches,
    /// whoever made them.
    pub exclusive: bool,
}

impl GraphLinkConfig {
    /// Read a row back, or `None` where it is not a version this build
    /// writes.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            target: stored.target,
            direction: stored.direction,
            rule: stored.rule,
            enabled: stored.enabled,
            exclusive: stored.exclusive,
        })
    }

    /// Write the row.
    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            direction: self.direction,
            enabled: self.enabled,
            exclusive: self.exclusive,
            rule: self.rule.clone(),
            target: self.target,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{GraphLinkConfig, Layout, LinkTarget};
    use crate::{Direction, Rule, ValueExt};

    #[test]
    fn a_graph_link_round_trips_through_its_envelope() {
        for target in [
            LinkTarget::Node {
                layout: Layout::Auto,
            },
            LinkTarget::Node {
                layout: Layout::From { channel: 3 },
            },
            LinkTarget::Port { channel: 1 },
        ] {
            let config = GraphLinkConfig {
                target,
                direction: Direction::Input,
                rule: Rule::equals("node.name", "mic"),
                enabled: false,
                exclusive: target.is_node(),
            };

            let value = config.encode().expect("a link encodes");
            assert_eq!(GraphLinkConfig::decode(&value), Some(config));
        }

        let value = GraphLinkConfig {
            target: LinkTarget::Node {
                layout: Layout::Auto,
            },
            direction: Direction::Input,
            rule: Rule::equals("node.name", "mic"),
            enabled: true,
            exclusive: false,
        }
        .encode()
        .unwrap();
        let json = value.to_json().unwrap();
        assert!(json.contains(r#""version":2"#), "{json}");
        assert!(json.contains(r#""exclusive":false"#), "{json}");
        assert!(
            json.contains(r#""target":{"type":"node","layout":{"type":"auto"}}"#),
            "{json}"
        );
    }

    #[test]
    fn an_unknown_graph_link_version_is_refused() {
        let value = GraphLinkConfig {
            target: LinkTarget::Port { channel: 0 },
            direction: Direction::Output,
            rule: Rule::always(),
            enabled: true,
            exclusive: false,
        }
        .encode()
        .unwrap();

        let json = value
            .to_json()
            .unwrap()
            .replace(r#""version":2"#, r#""version":3"#);
        let value = crate::value_from_json(&json).unwrap();
        assert_eq!(GraphLinkConfig::decode(&value), None);

        let first = crate::value_from_json(
            r#"{"version":1,"direction":"in","enabled":true,"rule":{"type":"all"},"target":{"type":"port","channel":0}}"#,
        )
        .unwrap();
        assert_eq!(GraphLinkConfig::decode(&first), None);

        let unversioned = crate::value_from_json(
            r#"{"channel":0,"direction":"in","rule":{"type":"all"},"enabled":true}"#,
        )
        .unwrap();
        assert_eq!(GraphLinkConfig::decode(&unversioned), None);
    }

    #[test]
    fn auto_layout_pairs_equal_widths_in_order() {
        assert_eq!(Layout::Auto.pairs(2, 2), vec![(0, 0), (1, 1)]);
        assert_eq!(Layout::Auto.pairs(1, 1), vec![(0, 0)]);
        assert_eq!(Layout::Auto.pairs(2, 0), vec![]);
        assert_eq!(Layout::Auto.pairs(0, 2), vec![]);
    }

    #[test]
    fn auto_layout_sends_a_mono_device_to_both_sides() {
        assert_eq!(Layout::Auto.pairs(1, 2), vec![(0, 0), (0, 1)]);
    }

    #[test]
    fn auto_layout_sums_a_stereo_device_onto_a_mono_strip() {
        assert_eq!(Layout::Auto.pairs(2, 1), vec![(0, 0), (1, 0)]);
        assert_eq!(Layout::Auto.pairs(4, 1).len(), 4);
    }

    #[test]
    fn auto_layout_takes_the_first_pair_of_a_wider_device() {
        assert_eq!(Layout::Auto.pairs(8, 2), vec![(0, 0), (1, 1)]);
    }

    #[test]
    fn from_layout_picks_one_channel_for_a_mono_strip() {
        let layout = Layout::From { channel: 1 };
        assert_eq!(layout.pairs(2, 1), vec![(1, 0)]);
        assert_eq!(layout.pairs(1, 1), vec![]);
    }

    #[test]
    fn from_layout_takes_a_pair_and_widens_a_last_channel() {
        assert_eq!(
            Layout::From { channel: 2 }.pairs(8, 2),
            vec![(2, 0), (3, 1)]
        );
        assert_eq!(
            Layout::From { channel: 7 }.pairs(8, 2),
            vec![(7, 0), (7, 1)]
        );
        assert_eq!(Layout::From { channel: 8 }.pairs(8, 2), vec![]);
    }
}
