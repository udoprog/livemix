//! The desk as a file somebody can keep: what an export writes and an import
//! reads back.
//!
//! **This is its own shape, not the database's.** Each section is written as
//! the things a person set up (strips, routes, buses, plugins), under the
//! identifiers the desk knew them by, so an import can either put them back
//! where they were or add them beside what is there under fresh ones.

mod export_rule;

use std::collections::BTreeMap;

use musli::{Decode, Encode};

use crate::{
    BusId, ChainHost, ChainPorts, Channel, ChannelMap, Color, ConfigKey, ControlAddress,
    ControllerId, DcaId, DcaTarget, Direction, Insertion, Kind, LinkTarget, MidiBindingId,
    MidiMode, MidiProtocol, MidiRange, MixId, PluginId, PluginKey, PluginKind, PluginTap,
    PluginWidth, Polarity, PortId, Rule, StripTemplateId, SurfaceId, Takeover, Trigger, Value,
};

/// What every desk file says it is, so a file of something else is refused
/// before any of it is read as a desk.
pub const DESK_FILE_FORMAT: &str = "livemix-desk";

/// Bumped when the shape changes incompatibly. A file of a later version is
/// refused whole rather than read in part.
pub const DESK_FILE_VERSION: u32 = 2;

/// One part of the desk a file can hold, chosen on its own when exporting and
/// importing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum DeskSection {
    /// Input and output strips and everything routed between the desk's
    /// strips: direct outs, sends, bus outputs and links out to devices.
    Strips,
    Buses,
    Plugins,
    Controllers,
    Layouts,
    Mixers,
    Settings,
}

impl DeskSection {
    /// Every section, in the order a form offers them.
    pub const ALL: [Self; 7] = [
        Self::Strips,
        Self::Buses,
        Self::Plugins,
        Self::Controllers,
        Self::Layouts,
        Self::Mixers,
        Self::Settings,
    ];

    /// A short, stable word for the section, which a browser test names it by.
    pub fn short(self) -> &'static str {
        match self {
            Self::Strips => "strips",
            Self::Buses => "buses",
            Self::Plugins => "plugins",
            Self::Controllers => "controllers",
            Self::Layouts => "layouts",
            Self::Mixers => "mixers",
            Self::Settings => "settings",
        }
    }
}

/// What an import does with what the desk already has.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum DeskImportMode {
    /// Everything in the file is made again beside what is there, under fresh
    /// identifiers.
    #[default]
    Add,
    /// Each chosen section is swapped for the file's, whole.
    Replace,
}

/// Why a file was not read as a desk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeskFileError {
    /// Not JSON, not a desk file, or a desk file missing what it must hold.
    Malformed,
    /// Written by a later livemix, in a shape this one does not know.
    Newer,
}

/// The file itself.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskFile {
    pub format: String,
    pub version: u32,
    #[musli(default, skip_encoding_if = empty_option)]
    pub strips: Option<DeskStrips>,
    #[musli(default, skip_encoding_if = empty_option)]
    pub buses: Option<DeskBuses>,
    #[musli(default, skip_encoding_if = empty_option)]
    pub plugins: Option<Vec<DeskChain>>,
    #[musli(default, skip_encoding_if = empty_option)]
    pub controllers: Option<DeskControllers>,
    #[musli(default, skip_encoding_if = empty_option)]
    pub layouts: Option<DeskLayouts>,
    #[musli(default, skip_encoding_if = empty_option)]
    pub mixers: Option<DeskMixers>,
    #[musli(default, skip_encoding_if = empty_option)]
    pub settings: Option<DeskSettings>,
}

fn empty_option<T: Default + PartialEq>(section: &Option<T>) -> bool {
    section.as_ref().is_none_or(crate::is_default)
}

/// Only what tells a desk file and its version apart, read before the rest so a
/// later file is refused as newer rather than as malformed.
#[derive(Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Header {
    format: String,
    version: u32,
    #[musli(default)]
    sections: Vec<DeskSection>,
}

#[derive(Encode)]
#[musli(Text, name_all = "kebab-case")]
struct Export<'a> {
    format: &'a str,
    version: u32,
    #[musli(skip_encoding_if = Vec::is_empty)]
    sections: Vec<DeskSection>,
    #[musli(skip_encoding_if = empty_option)]
    strips: &'a Option<DeskStrips>,
    #[musli(skip_encoding_if = empty_option)]
    buses: &'a Option<DeskBuses>,
    #[musli(skip_encoding_if = empty_option)]
    plugins: &'a Option<Vec<DeskChain>>,
    #[musli(skip_encoding_if = empty_option)]
    controllers: &'a Option<DeskControllers>,
    #[musli(skip_encoding_if = empty_option)]
    layouts: &'a Option<DeskLayouts>,
    #[musli(skip_encoding_if = empty_option)]
    mixers: &'a Option<DeskMixers>,
    #[musli(skip_encoding_if = empty_option)]
    settings: &'a Option<DeskSettings>,
}

impl Default for DeskFile {
    fn default() -> Self {
        Self {
            format: String::from(DESK_FILE_FORMAT),
            version: DESK_FILE_VERSION,
            strips: None,
            buses: None,
            plugins: None,
            controllers: None,
            layouts: None,
            mixers: None,
            settings: None,
        }
    }
}

impl DeskFile {
    /// The sections this file holds, in the order a form offers them.
    pub fn sections(&self) -> Vec<DeskSection> {
        DeskSection::ALL
            .into_iter()
            .filter(|&section| self.holds(section))
            .collect()
    }

    /// Whether this file holds `section`. Export records selected empty
    /// sections in its manifest so importing them can still clear a section.
    pub fn holds(&self, section: DeskSection) -> bool {
        match section {
            DeskSection::Strips => self.strips.is_some(),
            DeskSection::Buses => self.buses.is_some(),
            DeskSection::Plugins => self.plugins.is_some(),
            DeskSection::Controllers => self.controllers.is_some(),
            DeskSection::Layouts => self.layouts.is_some(),
            DeskSection::Mixers => self.mixers.is_some(),
            DeskSection::Settings => self.settings.is_some(),
        }
    }

    /// The file as text, laid out to be read.
    pub fn to_json(&self) -> Option<String> {
        musli::json::to_string_pretty(&Export {
            format: &self.format,
            version: self.version,
            sections: self.sections(),
            strips: &self.strips,
            buses: &self.buses,
            plugins: &self.plugins,
            controllers: &self.controllers,
            layouts: &self.layouts,
            mixers: &self.mixers,
            settings: &self.settings,
        })
        .ok()
    }

    /// Read a file, refusing it whole where it is not a desk this build can
    /// read.
    pub fn from_json(text: &str) -> Result<Self, DeskFileError> {
        let header = musli::json::from_str::<Header>(text).map_err(|_| DeskFileError::Malformed)?;

        if header.format != DESK_FILE_FORMAT {
            return Err(DeskFileError::Malformed);
        }

        if header.version > DESK_FILE_VERSION {
            return Err(DeskFileError::Newer);
        }

        if header.version != DESK_FILE_VERSION {
            return Err(DeskFileError::Malformed);
        }

        let mut file = musli::json::from_str::<Self>(text).map_err(|_| DeskFileError::Malformed)?;
        for section in header.sections {
            match section {
                DeskSection::Strips => {
                    file.strips.get_or_insert_default();
                }
                DeskSection::Buses => {
                    file.buses.get_or_insert_default();
                }
                DeskSection::Plugins => {
                    file.plugins.get_or_insert_default();
                }
                DeskSection::Controllers => {
                    file.controllers.get_or_insert_default();
                }
                DeskSection::Layouts => {
                    file.layouts.get_or_insert_default();
                }
                DeskSection::Mixers => {
                    file.mixers.get_or_insert_default();
                }
                DeskSection::Settings => {
                    file.settings.get_or_insert_default();
                }
            }
        }
        Ok(file)
    }
}

/// Strips and the routes between them.
#[derive(Debug, Default, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskStrips {
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub ports: Vec<DeskPort>,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub direct_outs: Vec<DeskDirectOut>,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub sends: Vec<DeskSend>,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub bus_outputs: Vec<DeskBusOutput>,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub links: Vec<DeskLink>,
}

/// One input or output strip.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskPort {
    pub id: PortId,
    pub direction: Direction,
    #[musli(default, skip_encoding_if = String::is_empty)]
    pub name: String,
    pub order: u32,
    pub channel: Channel,
    pub kind: Kind,
    pub midi_enabled: bool,
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub color: Color,
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub text_color: Color,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub controllers: Vec<ControllerId>,
    pub gain: f32,
    pub trim: f32,
    pub output_gain: f32,
    pub output_delay: u32,
    #[musli(default, skip_encoding_if = Option::is_none)]
    pub report_latency: Option<bool>,
    #[musli(default)]
    pub auto_output_delay: bool,
    pub polarity: Polarity,
    pub balance: f32,
    pub mute: bool,
    pub solo: bool,
    pub analyze: bool,
    pub meter: Insertion,
    pub monitor: bool,
    /// Whether the strip's rules make links. Written only where it does not.
    #[musli(default = connected, skip_encoding_if = is_connected)]
    pub connected: bool,
    /// Whether the strip offers to be disconnected. Written only where it does.
    #[musli(default, skip_encoding_if = is_off)]
    pub disconnectable: bool,
    pub desktop: bool,
    pub device: bool,
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub app_hold: crate::AppHold,
    pub width: u32,
    #[musli(default, skip_encoding_if = Option::is_none)]
    pub layout: Option<Value>,
}

fn connected() -> bool {
    true
}

fn is_connected(connected: &bool) -> bool {
    *connected
}

fn is_off(flag: &bool) -> bool {
    !*flag
}

/// A strip fed straight into an output strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct DeskDirectOut {
    pub from: PortId,
    pub to: PortId,
    pub channels: ChannelMap,
    pub insertion: Insertion,
}

/// A strip sent into a bus.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct DeskSend {
    pub port: PortId,
    pub bus: BusId,
    pub enabled: bool,
    pub gain: f32,
    pub balance: f32,
    pub mute: bool,
    pub solo: bool,
    pub analyze: bool,
    pub meter: Insertion,
    pub insertion: Insertion,
    pub channels: ChannelMap,
}

/// A bus delivered to an output strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct DeskBusOutput {
    pub bus: BusId,
    pub port: PortId,
    pub channels: ChannelMap,
}

/// A standing link between a strip and what a rule finds out in the graph:
/// whole devices over the strip, or ports onto one channel of it.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskLink {
    pub port: PortId,
    pub target: LinkTarget,
    #[musli(Text, with = export_rule)]
    pub rule: Rule,
    pub enabled: bool,
}

/// Buses and DCAs.
#[derive(Debug, Default, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskBuses {
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub buses: Vec<DeskBus>,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub dcas: Vec<DeskDca>,
}

/// One bus.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskBus {
    pub id: BusId,
    #[musli(default, skip_encoding_if = String::is_empty)]
    pub name: String,
    pub order: u32,
    pub kind: Kind,
    pub midi_enabled: bool,
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub color: Color,
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub text_color: Color,
    pub gain: f32,
    pub balance: f32,
    pub mute: bool,
    pub solo: bool,
    pub analyze: bool,
    pub meter: Insertion,
    pub desktop: bool,
    pub width: u32,
    #[musli(default, skip_encoding_if = Option::is_none)]
    pub layout: Option<Value>,
}

/// One DCA, and the strips it rides.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskDca {
    pub id: DcaId,
    #[musli(default, skip_encoding_if = String::is_empty)]
    pub name: String,
    pub order: u32,
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub color: Color,
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub text_color: Color,
    pub gain: f32,
    pub mute: bool,
    pub solo: bool,
    pub desktop: bool,
    pub width: u32,
    #[musli(default, skip_encoding_if = Option::is_none)]
    pub layout: Option<Value>,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub targets: Vec<DcaTarget>,
}

/// The plugins standing on one strip or bus.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskChain {
    pub host: ChainHost,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub plugins: Vec<DeskPlugin>,
}

/// One plugin, with every parameter it was set to.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskPlugin {
    pub id: PluginId,
    pub kind: PluginKind,
    #[musli(default, skip_encoding_if = String::is_empty)]
    pub name: String,
    pub insertion: Insertion,
    pub order: u32,
    pub enabled: bool,
    pub width: PluginWidth,
    #[musli(default, skip_encoding_if = BTreeMap::is_empty)]
    pub parameters: BTreeMap<ConfigKey, Value>,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub keys: Vec<PluginKey>,
    pub ports: ChainPorts,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub taps: Vec<PluginTap>,
}

/// Controllers and the mappings that move the desk from them.
#[derive(Debug, Default, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct DeskControllers {
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub controllers: Vec<DeskController>,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub mappings: Vec<DeskMapping>,
}

/// One controller.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct DeskController {
    pub id: ControllerId,
    #[musli(default, skip_encoding_if = empty_option)]
    pub name: Option<String>,
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub color: Color,
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub text_color: Color,
    pub order: u32,
    pub advertise: bool,
    pub protocol: MidiProtocol,
    pub feedback: bool,
}

/// One mapping: a message from a controller, and the control it moves.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct DeskMapping {
    pub id: MidiBindingId,
    pub controller: ControllerId,
    pub control: ControlAddress,
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub trigger: Trigger,
    pub mode: MidiMode,
    pub takeover: Takeover,
    #[musli(default, skip_encoding_if = Option::is_none)]
    pub range: Option<MidiRange>,
    pub enabled: bool,
}

/// Strip layouts and control surfaces, each as the page that draws it stores
/// it.
#[derive(Debug, Default, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskLayouts {
    #[musli(default, skip_encoding_if = BTreeMap::is_empty)]
    pub strip_layouts: BTreeMap<StripTemplateId, Value>,
    #[musli(default, skip_encoding_if = BTreeMap::is_empty)]
    pub surfaces: BTreeMap<SurfaceId, Value>,
}

/// The mixers of the session that exported them, each as the page that draws
/// it stores it.
#[derive(Debug, Default, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskMixers {
    /// Whether these are only the mixers somebody chose out of more. Replacing
    /// with a partial set swaps just the mixers it holds and keeps the others;
    /// replacing with a whole one leaves the session exactly its mixers.
    #[musli(default, skip_encoding_if = crate::is_default)]
    pub partial: bool,
    #[musli(default, skip_encoding_if = BTreeMap::is_empty)]
    pub mixers: BTreeMap<MixId, Value>,
}

/// The desk's settings: those every session shares, and those of the session
/// that exported them.
#[derive(Debug, Default, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
#[musli(global)]
pub struct DeskSettings {
    #[musli(default, skip_encoding_if = BTreeMap::is_empty)]
    pub desk: BTreeMap<ConfigKey, Value>,
    #[musli(default, skip_encoding_if = BTreeMap::is_empty)]
    pub session: BTreeMap<ConfigKey, Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ValueExt;

    #[test]
    fn a_desk_file_round_trips_through_its_text() {
        let port = PortId::new(0x1f);
        let bus = BusId::new(0x2e);

        let file = DeskFile {
            strips: Some(DeskStrips {
                ports: vec![DeskPort {
                    id: port,
                    direction: Direction::Input,
                    name: String::from("Vocal"),
                    order: 3,
                    channel: Channel::Mono,
                    kind: Kind::Stereo,
                    midi_enabled: false,
                    color: Color::EMPTY,
                    text_color: Color::EMPTY,
                    controllers: Vec::new(),
                    gain: 0.5,
                    trim: 1.0,
                    output_gain: 1.0,
                    output_delay: 0,
                    report_latency: Some(true),
                    auto_output_delay: false,
                    polarity: Polarity::FLAT,
                    balance: -0.25,
                    mute: true,
                    solo: false,
                    analyze: false,
                    meter: Insertion::PostFader,
                    monitor: false,
                    connected: false,
                    disconnectable: true,
                    desktop: true,
                    device: false,
                    app_hold: crate::AppHold::Suggest,
                    width: 3,
                    layout: Some(Value::from(String::from("compact"))),
                }],
                sends: vec![DeskSend {
                    port,
                    bus,
                    enabled: true,
                    gain: 0.75,
                    balance: 0.0,
                    mute: false,
                    solo: false,
                    analyze: false,
                    meter: Insertion::PostFaderEffects,
                    insertion: Insertion::PreFader,
                    channels: ChannelMap::AUTO,
                }],
                ..DeskStrips::default()
            }),
            settings: Some(DeskSettings {
                desk: BTreeMap::from([(
                    crate::ConfigField::Solo.key(),
                    Value::from(String::from("afl")),
                )]),
                session: BTreeMap::new(),
            }),
            ..DeskFile::default()
        };

        let text = file.to_json().expect("a desk file writes");
        let back = DeskFile::from_json(&text).expect("a desk file reads back");

        assert_eq!(back, file);
        assert_eq!(
            back.sections(),
            vec![DeskSection::Strips, DeskSection::Settings]
        );
    }

    #[test]
    fn exported_rules_omit_empty_fields_and_keep_their_meaning() {
        for rule in [
            Rule::always(),
            Rule::never(),
            Rule::not(Rule::always()),
            Rule::equals("node.name", ""),
            Rule::parse(r#"node.name = "USB" and port.name ~ "playback.*""#).unwrap(),
            Rule::set("node.name"),
            Rule::matches("node.name", "").unwrap(),
        ] {
            let link = DeskLink {
                port: PortId::new(1),
                target: LinkTarget::Port { channel: 0 },
                rule,
                enabled: false,
            };
            let json = musli::json::to_string(&link).unwrap();
            assert!(!json.contains(":[]"), "{json}");
            assert!(!json.contains(":\"\""), "{json}");
            assert!(json.contains("\"enabled\":false"), "{json}");
            assert_eq!(musli::json::from_str::<DeskLink>(&json).unwrap(), link);
        }
    }

    #[test]
    fn exported_links_name_their_target_in_kebab_case() {
        let device = DeskLink {
            port: PortId::new(1),
            target: LinkTarget::Node {
                layout: crate::Layout::From { channel: 2 },
            },
            rule: Rule::equals("node.name", "mic"),
            enabled: true,
        };
        let json = musli::json::to_string(&device).unwrap();
        assert!(
            json.contains(r#""target":{"type":"node","layout":{"type":"from","channel":2}}"#),
            "{json}"
        );
        assert_eq!(musli::json::from_str::<DeskLink>(&json).unwrap(), device);

        let port = DeskLink {
            target: LinkTarget::Port { channel: 1 },
            ..device
        };
        let json = musli::json::to_string(&port).unwrap();
        assert!(
            json.contains(r#""target":{"type":"port","channel":1}"#),
            "{json}"
        );
        assert_eq!(musli::json::from_str::<DeskLink>(&json).unwrap(), port);
    }

    #[test]
    fn a_later_file_is_refused_as_newer() {
        let text = format!(
            r#"{{"format": "{DESK_FILE_FORMAT}", "version": {}, "strips": "anything"}}"#,
            DESK_FILE_VERSION + 1
        );

        assert_eq!(DeskFile::from_json(&text), Err(DeskFileError::Newer));
    }

    #[test]
    fn something_that_is_not_a_desk_is_refused_as_malformed() {
        for text in [
            "",
            "not json",
            "[]",
            r#"{"version": 1}"#,
            r#"{"format": "livemix-project", "version": 1}"#,
            r#"{"format": "livemix-desk", "version": 0}"#,
            r#"{"format": "livemix-desk", "version": 1, "strips": {"ports": 3}}"#,
            r#"{"format": "livemix-desk", "version": 1, "buses": {"buses": [], "dcas": []}}"#,
            r#"{"format": "livemix-desk", "version": 2, "strips": {"ports": 3}}"#,
        ] {
            assert_eq!(
                DeskFile::from_json(text),
                Err(DeskFileError::Malformed),
                "{text}"
            );
        }
    }

    #[test]
    fn empty_sections_are_omitted_from_exports() {
        let file = DeskFile {
            strips: Some(DeskStrips::default()),
            buses: Some(DeskBuses::default()),
            plugins: Some(Vec::new()),
            controllers: Some(DeskControllers::default()),
            layouts: Some(DeskLayouts::default()),
            mixers: Some(DeskMixers::default()),
            settings: Some(DeskSettings::default()),
            ..DeskFile::default()
        };
        let text = file.to_json().unwrap();
        let value: BTreeMap<String, Value> = musli::json::from_str(&text).unwrap();
        assert_eq!(
            value.len(),
            3,
            "only format, version and the section manifest: {text}"
        );
        assert!(!text.contains("[]"), "{text}");
        assert!(!text.contains("{}"), "{text}");
        assert_eq!(DeskFile::from_json(&text).unwrap(), file);
    }

    /// **A file of some of the mixers says so**, and keeps saying so with
    /// none of them in it; a file of every mixer says nothing about it.
    #[test]
    fn a_partial_set_of_mixers_round_trips_and_says_it_is_partial() {
        let mixer = MixId::new(0x1f);
        let stored = Value::from(String::from("mixer"));

        let file = DeskFile {
            strips: Some(DeskStrips::default()),
            mixers: Some(DeskMixers {
                partial: true,
                mixers: BTreeMap::from([(mixer, stored.clone())]),
            }),
            ..DeskFile::default()
        };

        let text = file.to_json().unwrap();
        let value: BTreeMap<String, Value> = musli::json::from_str(&text).unwrap();
        let mixers: BTreeMap<String, Value> = value["mixers"].decode().unwrap();
        assert_eq!(mixers["partial"].to_bool(), Some(true), "{text}");
        let held: BTreeMap<MixId, Value> = mixers["mixers"].decode().unwrap();
        assert_eq!(held, BTreeMap::from([(mixer, stored)]), "{text}");
        assert_eq!(DeskFile::from_json(&text).unwrap(), file);

        let none = DeskFile {
            mixers: Some(DeskMixers {
                partial: true,
                mixers: BTreeMap::new(),
            }),
            ..DeskFile::default()
        };
        let text = none.to_json().unwrap();
        assert!(!text.contains("{}"), "{text}");
        assert_eq!(DeskFile::from_json(&text).unwrap(), none);

        let whole = DeskFile {
            mixers: Some(DeskMixers::default()),
            ..DeskFile::default()
        };
        let text = whole.to_json().unwrap();
        assert!(!text.contains("partial"), "{text}");
        assert_eq!(DeskFile::from_json(&text).unwrap(), whole);
        assert_eq!(whole.sections(), vec![DeskSection::Mixers]);
    }

    #[test]
    fn an_empty_section_is_still_held() {
        let text =
            r#"{"format": "livemix-desk", "version": 2, "buses": {"buses": [], "dcas": []}}"#;
        let file = DeskFile::from_json(text).expect("reads");

        assert_eq!(file.sections(), vec![DeskSection::Buses]);
    }
}
