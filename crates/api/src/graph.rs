//! What livemix sees of the PipeWire graph around it.

use core::fmt;
use core::str::FromStr;
use std::collections::BTreeMap;
use std::collections::btree_map;

use musli::{Decode, Encode};
#[cfg(feature = "yew")]
use yew::html::IntoPropValue;
#[cfg(feature = "yew")]
use yew::virtual_dom::{Key, VNode};

use crate::{AudioBackendKind, Direction, Properties, Union};

/// The `node.name` property: what a link names a node by.
const NODE_NAME: &str = "node.name";
/// The `node.description` property: what a node is called, as opposed to what
/// it is named.
const NODE_DESCRIPTION: &str = "node.description";
/// The `port.name` property: what a link names a port by.
const PORT_NAME: &str = "port.name";
/// The `object.path` property, which both nodes and ports may carry.
const OBJECT_PATH: &str = "object.path";
/// The `media.class` property: which way audio goes through a node.
const MEDIA_CLASS: &str = "media.class";
/// The `audio.channel` property, which only audio ports carry.
const AUDIO_CHANNEL: &str = "audio.channel";
/// The `format.dsp` property: what a DSP-side port carries, in PipeWire's own
/// words — `32 bit float mono audio`, `8 bit raw midi`, `32 bit raw UMP`.
const FORMAT_DSP: &str = "format.dsp";

/// The `livemix.backend` property: which audio backend a node came out of.
pub const BACKEND: &str = "livemix.backend";

/// What a loopback node's name has appended to the device's own.
pub const LOOPBACK_SUFFIX: &str = "#loopback";

/// The name a device's loopback is published under.
#[inline]
pub fn loopback_name(id: &str) -> String {
    format!("{id}{LOOPBACK_SUFFIX}")
}

/// The device a loopback node's name is decorating, or `None` where it is not
/// one.
#[inline]
pub fn loopback_of(name: &str) -> Option<&str> {
    name.strip_suffix(LOOPBACK_SUFFIX)
}

/// The `livemix.period.*` properties: what one device says it will run at.
pub mod period {
    /// What the device runs at when nobody asks otherwise.
    pub const DEFAULT: &str = "livemix.period.default";
    /// What every size asked for has to be a multiple of.
    pub const FUNDAMENTAL: &str = "livemix.period.fundamental";
    /// The shortest period the device will take.
    pub const MIN: &str = "livemix.period.min";
    /// The longest.
    pub const MAX: &str = "livemix.period.max";
    /// What livemix actually opened this device at, where it has one open.
    pub const RUNNING: &str = "livemix.period.running";
    /// How many frames the buffer livemix reads or writes actually holds, where
    /// there is one open.
    pub const BUFFER: &str = "livemix.period.buffer";
}

/// What a node *is* to the audio around it: somewhere audio is sent, or
/// somewhere it comes from.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    #[musli(Text, name = "sink")]
    Sink,
    #[musli(Text, name = "source")]
    Source,
}

impl Role {
    /// The direction of the ports on a node of this role: a sink is played
    /// into, so its ports are inputs; a source is read, so its ports are
    /// outputs.
    #[inline]
    pub fn faces(self) -> Direction {
        match self {
            Role::Sink => Direction::Input,
            Role::Source => Direction::Output,
        }
    }
}

/// What one device says it will run at: a range, and the unit it counts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Periods {
    pub default: u32,
    pub fundamental: u32,
    pub min: u32,
    pub max: u32,
}

impl Periods {
    /// What a device would actually run at if asked for `wanted`.
    pub fn fit(self, wanted: u32) -> u32 {
        let period = wanted.clamp(self.min, self.max);
        let period = period - period % self.fundamental;

        if period < self.min {
            return period.saturating_add(self.fundamental).min(self.max);
        }

        period
    }

    /// What a device answered, where it answered with something usable.
    #[inline]
    pub fn checked(default: u32, fundamental: u32, min: u32, max: u32) -> Option<Self> {
        if fundamental == 0 || min == 0 || max < min {
            return None;
        }

        Some(Self {
            default,
            fundamental,
            min,
            max,
        })
    }

    /// Whether a size is one this device would run at exactly.
    #[inline]
    pub fn reaches(self, wanted: u32) -> bool {
        self.fit(wanted) == wanted
    }

    /// The smallest period this device will take that is still at least
    /// `frames` long.
    pub fn at_least(self, frames: u32) -> u32 {
        let period = frames.clamp(self.min, self.max);

        let over = period % self.fundamental;

        if over == 0 {
            return period;
        }

        let up = period + (self.fundamental - over);

        // Past what this device takes, so the multiple below is the only one
        // left — which is exactly `fit`.
        match up > self.max {
            true => self.fit(period),
            false => up,
        }
    }

    /// Every size this device will run at, shortest first.
    pub fn all(self) -> impl Iterator<Item = u32> {
        let first = self.fit(self.min);

        core::iter::successors(Some(first), move |&period| {
            let next = period.checked_add(self.fundamental)?;
            (next <= self.max).then_some(next)
        })
        .take(Self::LISTED + 1)
    }

    /// How many sizes are worth putting in a menu before it stops being one.
    pub const LISTED: usize = 16;

    /// The sizes a menu offers for this device, shortest first.
    pub fn offered(self, powers: &[u32]) -> Vec<u32> {
        let mut offered: Vec<u32> = self.all().collect();

        if offered.len() <= Self::LISTED {
            return offered;
        }

        offered.clear();

        // Snapped rather than filtered: a power of two inside the range is
        // usually *not* reachable, and dropping those would leave a device
        // counting in 441s with an empty list.
        for &power in powers {
            if power < self.min || power > self.max {
                continue;
            }

            offered.push(self.fit(power));
        }

        offered.push(self.fit(self.min));
        offered.push(self.fit(self.max));
        offered.push(self.fit(self.default));

        offered.sort_unstable();
        offered.dedup();
        offered
    }
}

/// The id PipeWire gave an object in its graph.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[repr(transparent)]
#[musli(transparent)]
pub struct GlobalId(u32);

impl GlobalId {
    /// Construct an id from the raw number PipeWire assigned.
    #[inline]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    /// The raw number PipeWire assigned.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for GlobalId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Debug for GlobalId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for GlobalId {
    type Err = core::num::ParseIntError;

    #[inline]
    fn from_str(string: &str) -> Result<Self, Self::Err> {
        Ok(Self(string.parse()?))
    }
}

#[cfg(feature = "yew")]
impl IntoPropValue<VNode> for GlobalId {
    #[inline]
    fn into_prop_value(self) -> VNode {
        self.to_string().into()
    }
}

#[cfg(feature = "yew")]
impl From<GlobalId> for Key {
    #[inline]
    fn from(id: GlobalId) -> Self {
        Key::from(u128::from(id.0))
    }
}

/// The properties one object in the graph announced itself with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Encode, Decode)]
#[musli(transparent)]
pub struct Props(BTreeMap<String, String>);

impl Props {
    /// An empty set of properties.
    #[inline]
    pub fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// The value of one property.
    #[inline]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    /// Whether the object carries this property at all.
    #[inline]
    pub fn contains(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// Every property, in key order.
    #[inline]
    pub fn iter(&self) -> btree_map::Iter<'_, String, String> {
        self.0.iter()
    }

    /// How many properties there are.
    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are no properties at all.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Add a property.
    #[inline]
    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.0.insert(key.into(), value.into());
    }

    /// Take one back off again.
    #[inline]
    pub fn remove(&mut self, key: &str) {
        self.0.remove(key);
    }
}

impl Properties for Props {
    #[inline]
    fn get(&self, key: &str) -> Option<&str> {
        Props::get(self, key)
    }
}

impl<K, V> FromIterator<(K, V)> for Props
where
    K: Into<String>,
    V: Into<String>,
{
    #[inline]
    fn from_iter<I>(iter: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
    {
        Self(
            iter.into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        )
    }
}

impl<'a> IntoIterator for &'a Props {
    type Item = (&'a String, &'a String);
    type IntoIter = btree_map::Iter<'a, String, String>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// A node in the PipeWire graph.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct GraphNode {
    pub id: GlobalId,
    pub props: Props,
}

impl GraphNode {
    /// The `node.name`, which is what a link names a node by.
    #[inline]
    pub fn name(&self) -> Option<&str> {
        self.props.get(NODE_NAME)
    }

    /// The `node.description`: what the node is called, as opposed to what it is
    /// named.
    #[inline]
    pub fn description(&self) -> Option<&str> {
        self.props.get(NODE_DESCRIPTION)
    }

    /// The `object.path`, if the node carries one.
    #[inline]
    pub fn object_path(&self) -> Option<&str> {
        self.props.get(OBJECT_PATH)
    }

    /// Which audio backend this node came out of, as it was stamped. See
    /// [`BACKEND`].
    #[inline]
    pub fn backend(&self) -> Option<&str> {
        self.props.get(BACKEND)
    }

    /// The same, resolved to the backend it names.
    #[inline]
    pub fn backend_kind(&self) -> Option<AudioBackendKind> {
        self.backend()?.parse().ok()
    }

    /// What this node is to the audio around it, as its `media.class` says.
    #[inline]
    pub fn role(&self) -> Option<Role> {
        match self.props.get(MEDIA_CLASS)? {
            class if class.contains("Sink") => Some(Role::Sink),
            class if class.contains("Source") => Some(Role::Source),
            _ => None,
        }
    }

    /// What periods this node's device will run at, where it said. See
    /// [`period`].
    #[inline]
    pub fn periods(&self) -> Option<Periods> {
        let number = |key| self.props.get(key)?.parse::<u32>().ok();

        Some(Periods {
            default: number(period::DEFAULT)?,
            fundamental: number(period::FUNDAMENTAL)?,
            min: number(period::MIN)?,
            max: number(period::MAX)?,
        })
    }

    /// What livemix opened this node's device at, where it has it open. See
    /// [`period::RUNNING`].
    #[inline]
    pub fn running_period(&self) -> Option<u32> {
        self.props.get(period::RUNNING)?.parse::<u32>().ok()
    }

    /// How many frames the buffer livemix is reading or writing on this node's
    /// device holds, where it has one open. See [`period::BUFFER`].
    #[inline]
    pub fn buffer_frames(&self) -> Option<u32> {
        self.props.get(period::BUFFER)?.parse::<u32>().ok()
    }

    /// What sample rate this node's device is running at, where it said.
    #[inline]
    pub fn rate(&self) -> Option<u32> {
        self.props.get("audio.rate")?.parse::<u32>().ok()
    }

    /// How many channels it carries, where it said.
    #[inline]
    pub fn channels(&self) -> Option<u32> {
        self.props.get("audio.channels")?.parse::<u32>().ok()
    }

    /// What to put on screen for this node: its description where it has one,
    /// its name otherwise, and its id if it has neither: an unnamed row is
    /// still a row somebody has to be able to point at.
    #[inline]
    pub fn label(&self) -> String {
        match self.description().or_else(|| self.name()) {
            Some(label) => label.to_owned(),
            None => self.id.to_string(),
        }
    }
}

/// A port in the PipeWire graph, belonging to a [`GraphNode`].
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct GraphPort {
    pub id: GlobalId,
    pub node: GlobalId,
    pub direction: Direction,
    pub props: Props,
}

impl GraphPort {
    /// The `port.name`, which is what a link names a port by.
    #[inline]
    pub fn name(&self) -> Option<&str> {
        self.props.get(PORT_NAME)
    }

    /// The `audio.channel` (`FL`, `FR`, `MONO`, …), if the port carries one.
    #[inline]
    pub fn audio_channel(&self) -> Option<&str> {
        self.props.get(AUDIO_CHANNEL)
    }

    /// The `object.path`, if the port carries one of its own. A port often does
    /// not, and its node's is the next best thing; see [`GraphPort::matched`],
    /// which is that rule stated once for every key rather than for this one.
    #[inline]
    pub fn object_path(&self) -> Option<&str> {
        self.props.get(OBJECT_PATH)
    }

    /// Whether this port carries MIDI.
    #[inline]
    pub fn is_midi(&self) -> bool {
        self.props
            .get(FORMAT_DSP)
            .is_some_and(|f| f.contains("midi") || f.contains("UMP"))
    }

    /// What to put on screen for this port: its name, or its id if it has none.
    #[inline]
    pub fn label(&self) -> String {
        match self.name() {
            Some(label) => label.to_owned(),
            None => self.id.to_string(),
        }
    }

    /// This port's properties over its node's, which is what a rule is matched
    /// against.
    #[inline]
    pub fn matched<'a>(&'a self, node: &'a GraphNode) -> Union<&'a Props, &'a Props> {
        Union(&self.props, &node.props)
    }
}

#[cfg(test)]
mod tests {
    use super::{BACKEND, LOOPBACK_SUFFIX, Periods, loopback_name, loopback_of, period};
    use crate::{AudioBackendKind, Direction, GlobalId, GraphNode, GraphPort, Props, Rule};

    /// **The decoration has to come off again exactly.** What arrives back
    /// from the control plane is a `node.name` out of a stored rule, and it
    /// has to name a device the machine can be asked for — so a name that
    /// decorates and a name that is undecorated must not be confusable either
    /// way round.
    #[test]
    fn a_loopback_name_says_which_device_it_is() {
        // The shape a Windows endpoint identifier actually has.
        let id = "{0.0.0.00000000}.{a1b2c3d4-0000-0000-0000-000000000000}";

        let decorated = loopback_name(id);

        assert_eq!(decorated, format!("{id}{LOOPBACK_SUFFIX}"));
        assert_eq!(loopback_of(&decorated), Some(id));

        // And the device's own name is not one: the sink and the source are
        // two things to patch, and reading one as the other would open the
        // wrong half of the device.
        assert_eq!(loopback_of(id), None);

        // Nothing real can collide, because no endpoint identifier holds a `#`.
        assert!(!id.contains('#'), "the decoration would be ambiguous");
    }

    /// **What is asked for is not what is granted**, and every way it can be
    /// refused is a stream that does not open at all: a period outside the
    /// range or off the fundamental is `AUDCLNT_E_INVALID_DEVICE_PERIOD`.
    #[test]
    fn a_wanted_period_is_brought_within_what_the_device_takes() {
        // The ordinary shape: a 480-frame fundamental, so 128 is not on offer
        // and the smallest thing that is comes back instead.
        let ordinary = Periods::checked(480, 480, 480, 4800).expect("a usable answer");

        assert_eq!(ordinary.fit(128), 480);
        assert_eq!(ordinary.fit(480), 480);
        assert_eq!(ordinary.fit(1024), 960);
        assert_eq!(ordinary.fit(999_999), 4800);

        // **Down, not to nearest.** 1024 is nearer 1080 than 960 on a 120-frame
        // fundamental, and answering 1080 would be quietly handing back more
        // latency than was asked for.
        let fine = Periods::checked(480, 120, 120, 4800).expect("a usable answer");
        assert_eq!(fine.fit(1024), 960);

        // A minimum that is not itself a multiple of the fundamental: rounding
        // down lands under it, so the multiple above is the first one that
        // fits.
        let awkward = Periods::checked(512, 128, 400, 4800).expect("a usable answer");
        assert_eq!(awkward.fit(500), 512);

        // A device that answered with nothing usable is one that has not
        // really answered, and is left to open at its own period.
        assert_eq!(Periods::checked(480, 0, 480, 4800), None);
        assert_eq!(Periods::checked(480, 480, 0, 4800), None);
        assert_eq!(Periods::checked(480, 480, 4800, 480), None);
    }

    /// **A floor rounds the other way from a request**, which is the whole
    /// reason there are two of these: `fit` must never hand back more latency
    /// than was asked for, and `at_least` must never hand back less time than
    /// was meant.
    #[test]
    fn a_floor_rounds_up_where_a_request_rounds_down() {
        let fine = Periods::checked(480, 128, 128, 4800).expect("a usable answer");

        // 144 frames is three milliseconds at 48k, and 128 is under it.
        assert_eq!(fine.at_least(144), 256);
        assert_eq!(fine.fit(144), 128);

        // Already on a multiple, so there is nothing to round.
        assert_eq!(fine.at_least(256), 256);

        // Under the minimum is the minimum; over the maximum is the largest
        // multiple that is still inside it, which 4800 is not.
        assert_eq!(fine.at_least(1), 128);
        assert_eq!(fine.at_least(999_999), 4736);

        // **A maximum that is not itself a multiple** is the one case where
        // rounding up leaves the range: the multiple below is then all there
        // is, which is `fit`'s answer.
        let awkward = Periods::checked(512, 128, 128, 500).expect("a usable answer");
        assert_eq!(awkward.at_least(400), 384);
    }

    fn node() -> GraphNode {
        GraphNode {
            id: GlobalId::new(41),
            props: [
                ("node.name", "alsa_input.usb-Focusrite"),
                ("node.description", "Scarlett 2i2"),
                ("object.path", "alsa:pcm:0"),
            ]
            .into_iter()
            .collect(),
        }
    }

    fn port() -> GraphPort {
        GraphPort {
            id: GlobalId::new(42),
            node: GlobalId::new(41),
            direction: Direction::Output,
            props: [
                ("port.name", "capture_FL"),
                ("audio.channel", "FL"),
                ("object.path", "alsa:pcm:0:capture_0"),
            ]
            .into_iter()
            .collect(),
        }
    }

    #[test]
    fn a_port_is_matched_together_with_its_node() {
        let node = node();
        let port = port();
        let props = port.matched(&node);

        // Which is what lets one rule name the device and the channel, the way
        // a person names them.
        let rule = Rule::parse(r#"node.name ~ "^alsa_" and port.name = "capture_FL""#).unwrap();
        assert!(rule.is_match(&props));

        // Where both carry a key, the port's own answer is the one given.
        let rule = Rule::parse(r#"object.path = "alsa:pcm:0:capture_0""#).unwrap();
        assert!(rule.is_match(&props));

        // A key neither of them carries is absent, not empty.
        let rule = Rule::parse("media.class is unset").unwrap();
        assert!(rule.is_match(&props));
    }

    #[test]
    fn a_label_is_always_something_that_can_be_pointed_at() {
        assert_eq!(node().label(), "Scarlett 2i2");
        assert_eq!(port().label(), "capture_FL");

        // A node with nothing to call it is still a row somebody has to be able
        // to name, so it falls back to the number `pw-dump` shows.
        let anonymous = GraphNode {
            id: GlobalId::new(41),
            props: Props::new(),
        };

        assert_eq!(anonymous.label(), "41");
    }
    /// **The key and its values are a compatibility surface.** Every stored link
    /// that names a backend names it by this spelling, so a rename here quietly
    /// retires whatever anybody had patched.
    #[test]
    fn the_stamped_backend_is_spelled_the_way_it_is_configured() {
        assert_eq!(BACKEND, "livemix.backend");

        for &kind in AudioBackendKind::ALL {
            let node = GraphNode {
                id: GlobalId::new(1),
                props: [(BACKEND, kind.name())].into_iter().collect(),
            };

            // What is stamped is what a rule matches on, and what it resolves
            // back to is the same backend the settings page names.
            assert_eq!(node.backend(), Some(kind.name()));
            assert_eq!(node.backend_kind(), Some(kind));
        }
    }

    /// A node from a livemix that predates the key, or from one newer than this
    /// build, is still a node that can be patched.
    #[test]
    fn an_unstamped_or_unknown_backend_is_not_a_failure() {
        let anonymous = GraphNode {
            id: GlobalId::new(1),
            props: Props::new(),
        };

        assert_eq!(anonymous.backend(), None);
        assert_eq!(anonymous.backend_kind(), None);

        let future = GraphNode {
            id: GlobalId::new(2),
            props: [(BACKEND, "coreaudio")].into_iter().collect(),
        };

        assert_eq!(future.backend(), Some("coreaudio"));
        assert_eq!(future.backend_kind(), None);
    }

    /// **A range is not a list, and this is the case that says so.** A device
    /// reporting 128 to 480 in multiples of 128 will not take 480 — the number
    /// it named as its own ceiling — and a menu built from the ends alone offers
    /// exactly one size it would round away.
    #[test]
    fn a_ceiling_is_not_necessarily_a_size_the_device_takes() {
        let periods = Periods {
            default: 480,
            fundamental: 128,
            min: 128,
            max: 480,
        };

        assert_eq!(periods.all().collect::<Vec<_>>(), [128, 256, 384]);

        assert!(periods.reaches(128));
        assert!(periods.reaches(384));

        assert!(
            !periods.reaches(480),
            "the ceiling is not a multiple of 128"
        );
        assert_eq!(periods.fit(480), 384);

        // And the menu says the same, rather than offering 480 because the
        // device mentioned it.
        assert_eq!(
            periods.offered(&[16, 32, 64, 128, 256, 512]),
            [128, 256, 384]
        );
    }

    /// **A real sound card, read off the machine this was written on.** The
    /// built-in output of a laptop: `min 128, max 480, fundamental 32`, which is
    /// twelve sizes and the reported case — the menu would not offer 480, the
    /// device's own default and the one size it is certainly happy at.
    #[test]
    fn a_built_in_output_is_offered_every_size_it_takes() {
        let periods = Periods {
            default: 480,
            fundamental: 32,
            min: 128,
            max: 480,
        };

        let offered = periods.offered(&[16, 32, 64, 128, 256, 512, 1024, 2048, 4096]);

        assert_eq!(
            offered,
            [128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448, 480]
        );

        // The two the old menu had, and the ten it did not — 480 among them.
        assert!(offered.contains(&128));
        assert!(offered.contains(&256));
        assert!(offered.contains(&480));
    }

    /// **A device that counts in ones takes anything inside its range**, so
    /// every power of two in it is reachable exactly and the menu is the list it
    /// always was — narrowed to what the device will take, which is the other
    /// half of the same fault: 16 was being offered to a device whose floor is
    /// 128.
    #[test]
    fn a_unit_of_one_offers_the_powers_of_two_inside_the_range() {
        let periods = Periods {
            default: 480,
            fundamental: 1,
            min: 128,
            max: 480,
        };

        let offered = periods.offered(&[16, 32, 64, 128, 256, 512, 1024]);

        assert!(offered.contains(&128));
        assert!(offered.contains(&256));

        // Nothing under the floor or over the ceiling, which is what was being
        // offered and silently corrected.
        assert!(!offered.contains(&16));
        assert!(!offered.contains(&512));

        // The ends and the device's own default, which the powers of two miss
        // entirely — and 480 is reachable here, unlike above.
        assert!(offered.contains(&480));
        assert!(offered.iter().all(|&size| periods.reaches(size)));
    }

    /// **Short lists are given whole.** A device counting in 480s has three
    /// answers, and all three belong on the menu — a selection of three is not a
    /// selection.
    #[test]
    fn a_device_with_few_answers_offers_all_of_them() {
        let periods = Periods {
            default: 480,
            fundamental: 480,
            min: 480,
            max: 1440,
        };

        assert_eq!(periods.all().collect::<Vec<_>>(), [480, 960, 1440]);
        assert_eq!(periods.offered(&[128, 256, 512]), [480, 960, 1440]);
    }

    /// **And a long one is bounded rather than being a menu nobody reads.** A
    /// device counting in ones over a wide range has thousands of answers, so
    /// what it gets is the sizes somebody thinks in.
    #[test]
    fn a_device_with_many_answers_offers_a_readable_few() {
        let periods = Periods {
            default: 1024,
            fundamental: 1,
            min: 16,
            max: 8192,
        };

        let powers = [16, 32, 64, 128, 256, 512, 1024, 2048, 4096];
        let offered = periods.offered(&powers);

        assert!(offered.len() <= Periods::LISTED);

        for power in powers {
            assert!(
                offered.contains(&power),
                "{power} is reachable and not offered"
            );
        }

        assert!(offered.contains(&8192), "the ceiling is not offered");
    }

    /// **Every size a menu offers is one the device grants exactly**, whatever
    /// its numbers are. The whole promise of the list: what is picked is what
    /// runs, with no rounding to explain afterwards.
    #[test]
    fn nothing_offered_is_rounded_away() {
        let powers = [16, 32, 64, 128, 256, 512, 1024, 2048, 4096];

        for fundamental in [1, 8, 16, 128, 147, 441, 480] {
            for (min, max) in [(16, 8192), (128, 480), (480, 480), (441, 4410), (1, 96)] {
                let periods = Periods {
                    default: min,
                    fundamental,
                    min,
                    max,
                };

                for size in periods.offered(&powers) {
                    assert!(
                        periods.reaches(size),
                        "at {periods:?} the menu offers {size}, which fits to {}",
                        periods.fit(size)
                    );

                    assert!(
                        (min..=max).contains(&size),
                        "at {periods:?} the menu offers {size}, outside the range"
                    );
                }
            }
        }
    }

    /// A node says all four numbers or none, so a client reading three of them
    /// is a client that cannot work out what is reachable.
    #[test]
    fn a_node_reports_every_period_number_or_none() {
        assert_eq!(node().periods(), None);

        let mut props = node().props;
        props.insert(period::DEFAULT, "480");
        props.insert(period::FUNDAMENTAL, "128");
        props.insert(period::MIN, "128");

        let partial = GraphNode {
            id: GlobalId::new(41),
            props: props.clone(),
        };

        assert_eq!(partial.periods(), None, "three numbers are not an answer");

        props.insert(period::MAX, "480");

        let whole = GraphNode {
            id: GlobalId::new(41),
            props,
        };

        assert_eq!(
            whole.periods(),
            Some(Periods {
                default: 480,
                fundamental: 128,
                min: 128,
                max: 480,
            })
        );
    }
}
