use super::{EnumValue, KeyPattern, PatternSegment, RawTargetKind, Schema, Type};
use crate::*;

fn shipped() -> Schema {
    Schema::stored()
}

/// The choices one described key offers, through any references.
fn choices(schema: &Schema, kind: RawTargetKind, key: &str) -> Vec<EnumValue> {
    let key = key.parse::<ConfigKey>().unwrap();
    let ty = schema
        .lookup(kind, &key)
        .unwrap_or_else(|| panic!("{} {key} is not described", kind.as_str()));

    match schema.resolve(ty) {
        Some(Type::Enum(values)) => values.clone(),
        Some(Type::Optional(inner)) => match schema.resolve(inner) {
            Some(Type::Enum(values)) => values.clone(),
            other => panic!("{} {key} is not an enum: {other:?}", kind.as_str()),
        },
        other => panic!("{} {key} is not an enum: {other:?}", kind.as_str()),
    }
}

/// The choices an enum stored as integers should list, from the api type.
fn stored<T: Copy>(
    all: &[T],
    name: impl Fn(T) -> String,
    stored: impl Fn(T) -> i64,
) -> Vec<EnumValue> {
    all.iter()
        .map(|&value| EnumValue {
            name: name(value),
            stored: Some(stored(value)),
        })
        .collect()
}

/// The choices an enum stored as its text should list, from its encoding.
fn text<T: musli::Encode<musli::mode::Text>>(all: &[T]) -> Vec<EnumValue> {
    all.iter()
        .map(|value| EnumValue {
            name: value_of(value)
                .and_then(|v| v.as_str().map(String::from))
                .unwrap(),
            stored: None,
        })
        .collect()
}

fn encoded<T: musli::Encode<musli::mode::Text>>(value: T) -> String {
    value_of(&value)
        .and_then(|v| v.as_str().map(String::from))
        .unwrap()
}

#[test]
fn the_shipped_schema_reads_without_errors() {
    let schema = shipped();

    assert_eq!(schema.errors(), &[]);

    for kind in RawTargetKind::ALL {
        assert!(
            !schema.fields(kind).is_empty(),
            "{} has no entries",
            kind.as_str()
        );
    }
}

/// A described key a row of that kind never holds is a field that was renamed
/// or moved and left behind here.
#[test]
fn every_described_key_is_one_its_row_holds() {
    let schema = shipped();

    for kind in RawTargetKind::ALL {
        let row: &[ConfigField] = match kind {
            RawTargetKind::Port => &ConfigField::PORT_ROW,
            RawTargetKind::Bus => &ConfigField::BUS_ROW,
            RawTargetKind::Dca => &ConfigField::DCA_ROW,
            RawTargetKind::Send => &ConfigField::SEND_ROW,
            RawTargetKind::BusOutput => &ConfigField::BUS_OUTPUT_ROW,
            RawTargetKind::DirectOut => &ConfigField::DIRECT_OUT_ROW,
            RawTargetKind::Plugin => &ConfigField::PLUGIN_ROW,
            RawTargetKind::Track => &ConfigField::TRACK_ROW,
            RawTargetKind::Snippet => &ConfigField::SNIPPET_ROW,
            RawTargetKind::Recording => &ConfigField::RECORDING_ROW,
            RawTargetKind::Session => &ConfigField::SESSION,
            RawTargetKind::Global | RawTargetKind::Controller => ConfigField::ALL,
        };

        for (pattern, _) in schema.fields(kind) {
            for segment in pattern.segments() {
                if let PatternSegment::Field(field) = segment {
                    assert_eq!(field.as_str().parse(), Ok(*field));
                }
            }

            let held = match pattern.segments() {
                [PatternSegment::Field(field)] => row.contains(field),
                [
                    PatternSegment::Field(ConfigField::GraphLink),
                    PatternSegment::Any,
                ] => kind == RawTargetKind::Port,
                [
                    PatternSegment::Field(ConfigField::Controller),
                    PatternSegment::Any,
                ] => kind == RawTargetKind::Controller,
                _ => false,
            };

            assert!(
                held,
                "{} {pattern} is not a key its row holds",
                kind.as_str()
            );
        }
    }
}

#[test]
fn integer_enums_match_their_stored_discriminants() {
    use RawTargetKind as K;

    let schema = shipped();

    let kinds = stored(
        &[Kind::Unknown, Kind::Mono, Kind::Stereo, Kind::None],
        |k| String::from(k.short()),
        Kind::to_stored,
    );

    for kind in [K::Port, K::Bus] {
        assert_eq!(choices(&schema, kind, "kind"), kinds);
    }

    let mut all = vec![Insertion::Unknown];
    all.extend(Insertion::ALL);
    let insertions = stored(&all, encoded, Insertion::to_stored);

    for (kind, key) in [
        (K::Send, "meter"),
        (K::Send, "insertion"),
        (K::DirectOut, "insertion"),
        (K::Plugin, "insertion"),
        (K::Track, "insertion"),
        (K::Track, "feed-insertion"),
        (K::Track, "playback-insertion"),
    ] {
        assert_eq!(
            choices(&schema, kind, key),
            insertions,
            "{} {key}",
            kind.as_str()
        );
    }

    for value in &insertions {
        assert_eq!(
            value.stored.map(Insertion::from_stored).map(encoded),
            Some(value.name.clone())
        );
    }

    assert_eq!(
        choices(&schema, K::Track, "audio-layout"),
        stored(
            &[
                TrackAudioLayout::None,
                TrackAudioLayout::Mono,
                TrackAudioLayout::Stereo
            ],
            encoded,
            TrackAudioLayout::to_stored,
        )
    );

    assert_eq!(
        choices(&schema, K::Track, "fold"),
        stored(&[Fold::Refuse, Fold::Natural], encoded, Fold::to_stored)
    );

    assert_eq!(
        choices(&schema, K::Track, "capture"),
        stored(&TrackCapture::ALL, encoded, TrackCapture::to_stored)
    );

    assert_eq!(
        choices(&schema, K::Recording, "signal"),
        stored(&[Signal::Audio, Signal::Midi], encoded, Signal::to_stored)
    );

    assert_eq!(
        choices(&schema, K::Recording, "format"),
        stored(&SampleFormat::ALL, encoded, SampleFormat::to_stored)
    );
}

#[test]
fn text_enums_match_their_encodings() {
    let schema = shipped();

    assert_eq!(
        choices(&schema, RawTargetKind::Port, "app-hold"),
        text(&AppHold::ALL)
    );

    for hold in AppHold::ALL {
        assert_eq!(encoded(hold), hold.as_str());
    }

    assert_eq!(
        schema.resolve(schema.definition("insertion-text").unwrap()),
        Some(&Type::Enum(text(&Insertion::ALL)))
    );

    for kind in [RawTargetKind::Port, RawTargetKind::Bus] {
        let key = ConfigField::Meter.key();
        let Some(Type::List(tap)) = schema.lookup(kind, &key).and_then(|ty| schema.resolve(ty))
        else {
            panic!("{} meter is not a list", kind.as_str());
        };

        assert_eq!(
            schema.resolve(tap),
            Some(&Type::Enum(text(&Insertion::ALL))),
            "{} meter",
            kind.as_str()
        );
    }

    assert_eq!(
        schema.resolve(schema.definition("direction").unwrap()),
        Some(&Type::Enum(text(&[Direction::Input, Direction::Output])))
    );

    let Some(Type::Object(graph)) = schema.lookup(RawTargetKind::Global, &ConfigField::Graph.key())
    else {
        panic!("graph is not an object");
    };

    let backend = &graph.iter().find(|f| f.name == "backend").unwrap().ty;
    assert_eq!(
        backend,
        &Type::Optional(Box::new(Type::Enum(text(AudioBackendKind::ALL))))
    );

    let key = Controller::key(ControllerId::new(0x1f));
    let Some(Type::Object(controller)) = schema.lookup(RawTargetKind::Controller, &key) else {
        panic!("a controller row is not an object");
    };

    let protocol = &controller.iter().find(|f| f.name == "protocol").unwrap().ty;
    assert_eq!(
        protocol,
        &Type::Optional(Box::new(Type::Enum(text(&MidiProtocol::ALL))))
    );
}

/// The tagged unions name the variants the encoded values carry, so an
/// editor picking a variant writes one the desk reads back.
#[test]
fn a_graph_link_row_is_described_by_its_union() {
    let schema = shipped();

    let key = graph_link_key(GraphLinkId::new(0x2a));
    let ty = schema.lookup(RawTargetKind::Port, &key).unwrap();

    let Some(Type::Object(fields)) = schema.resolve(ty) else {
        panic!("graph-link is not an object");
    };

    let target = &fields.iter().find(|f| f.name == "target").unwrap().ty;
    let Type::Union(target) = target else {
        panic!("target is not a union");
    };

    for link in [
        LinkTarget::Node {
            layout: Layout::From { channel: 1 },
        },
        LinkTarget::Port { channel: 0 },
    ] {
        let value = value_of(&link).unwrap();
        assert!(target.variant_of(&value).is_some(), "{link:?}");
    }

    let Some(Type::Union(rule)) = schema.resolve(schema.definition("rule").unwrap()) else {
        panic!("rule is not a union");
    };

    let set = |property: &str| Rule::Set {
        property: String::from(property),
    };

    for case in [
        Rule::All {
            rules: vec![set("a"), set("b")],
        },
        Rule::Any { rules: vec![] },
        Rule::Not {
            rule: Box::new(set("a")),
        },
        Rule::Equals {
            property: String::from("media.class"),
            value: String::from("Audio/Sink"),
        },
        set("node.name"),
    ] {
        let value = value_of(&case).unwrap();
        assert!(rule.variant_of(&value).is_some(), "{case:?}");
    }

    assert_eq!(schema.lookup(RawTargetKind::Bus, &key), None);
}

#[test]
fn an_undescribed_key_is_left_raw() {
    let schema = shipped();

    assert_eq!(
        schema.lookup(RawTargetKind::Plugin, &"band[0].gain".parse().unwrap()),
        None
    );
    assert_eq!(
        schema.lookup(RawTargetKind::Dca, &ConfigField::Trim.key()),
        None
    );
    assert!(
        schema
            .lookup(RawTargetKind::Port, &ConfigField::Trim.key())
            .is_some()
    );
}

#[test]
fn a_malformed_entry_is_dropped_on_its_own() {
    let schema = Schema::parse(
        r#"{
          "version": 1,
          "definitions": {
            "good": { "type": "bool" },
            "bad": { "type": "nonesuch" }
          },
          "targets": {
            "port": {
              "mute": { "type": "bool" },
              "solo": { "type": "integer", "min": "low" },
              "nonesuch": { "type": "bool" },
              "gain": { "ref": "missing" },
              "trim": { "ref": "bad" },
              "kind": { "type": "enum", "values": ["mono", 7, "mono", { "name": "stereo", "stored": 2 }] },
              "analyze": { "type": "object", "fields": { "a": { "type": "bool" }, "b": 3 } },
              "monitor": { "ref": "good" }
            },
            "nonesuch": { "mute": { "type": "bool" } }
          }
        }"#,
    );

    let port = |key: ConfigField| schema.lookup(RawTargetKind::Port, &key.key());

    assert_eq!(port(ConfigField::Mute), Some(&Type::Bool));
    assert_eq!(port(ConfigField::Solo), None);
    assert_eq!(port(ConfigField::Gain), None);
    assert_eq!(
        port(ConfigField::Monitor).and_then(|ty| schema.resolve(ty)),
        Some(&Type::Bool)
    );

    let trim = port(ConfigField::Trim).unwrap();
    assert_eq!(schema.resolve(trim), None);

    assert_eq!(
        port(ConfigField::Kind),
        Some(&Type::Enum(vec![
            EnumValue {
                name: String::from("mono"),
                stored: None,
            },
            EnumValue {
                name: String::from("stereo"),
                stored: Some(2),
            },
        ]))
    );

    let Some(Type::Object(fields)) = port(ConfigField::Analyze) else {
        panic!("analyze was dropped whole");
    };
    assert_eq!(fields.len(), 1);

    let paths = schema
        .errors()
        .iter()
        .map(|error| error.path.as_str())
        .collect::<Vec<_>>();

    assert_eq!(
        paths,
        [
            "definitions.bad",
            "targets.port.solo",
            "targets.port.nonesuch",
            "targets.port.gain",
            "targets.port.kind.values[1]",
            "targets.port.kind.values[2]",
            "targets.port.analyze.b",
            "targets.nonesuch",
            "targets.port.trim",
        ]
    );
}

#[test]
fn another_version_is_refused_whole() {
    for text in [
        r#"{ "version": 2, "targets": { "port": { "mute": { "type": "bool" } } } }"#,
        r#"{ "targets": { "port": { "mute": { "type": "bool" } } } }"#,
        "[]",
        "not json",
    ] {
        let schema = Schema::parse(text);
        assert_eq!(
            schema.lookup(RawTargetKind::Port, &ConfigField::Mute.key()),
            None
        );
        assert_eq!(schema.errors().len(), 1, "{text}");
    }
}

#[test]
fn a_key_pattern_matches_any_member_of_its_family() {
    let pattern = KeyPattern::parse("dock.left").unwrap();
    assert!(pattern.matches(&dock_key(ConfigField::Left)));
    assert!(!pattern.matches(&dock_key(ConfigField::Right)));

    let pattern = KeyPattern::parse("window[*]").unwrap();
    assert_eq!(pattern.to_string(), "window[*]");
    assert!(pattern.matches(&window_key(WindowId::new(0x1f))));
    assert!(pattern.matches(&"window[3]".parse().unwrap()));
    assert!(!pattern.matches(&ConfigField::Window.key()));
    assert!(!pattern.matches(&"window[3].gain".parse().unwrap()));

    for bad in [
        "",
        "[*]",
        "nonesuch",
        "window[*",
        "window..gain",
        "window gain",
    ] {
        assert!(KeyPattern::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn every_raw_target_has_its_kind() {
    let kinds = [
        RawTarget::Global,
        RawTarget::Session,
        RawTarget::Port { id: PortId::new(1) },
        RawTarget::Bus { id: BusId::new(1) },
        RawTarget::Dca { id: DcaId::new(1) },
        RawTarget::Controller {
            id: ControllerId::new(1),
        },
        RawTarget::Send {
            bus: BusId::new(1),
            port: PortId::new(1),
        },
        RawTarget::BusOutput {
            bus: BusId::new(1),
            port: PortId::new(1),
        },
        RawTarget::DirectOut {
            from: PortId::new(1),
            to: PortId::new(2),
        },
        RawTarget::Plugin {
            host: ChainHost::Port { id: PortId::new(1) },
            id: PluginId::new(1),
        },
        RawTarget::Track {
            id: TrackId::new(1),
        },
        RawTarget::Snippet {
            id: SnippetId::new(1),
        },
        RawTarget::Recording {
            id: RecordingId::new(1),
        },
    ];

    for (target, kind) in kinds.into_iter().zip(RawTargetKind::ALL) {
        assert_eq!(target.kind(), kind);

        let value = value_of(&target).unwrap();
        let tag = value
            .as_map()
            .and_then(|map| super::member(map, "type"))
            .and_then(|v| v.as_str())
            .map(String::from);
        assert_eq!(tag.as_deref(), Some(kind.as_str()));
    }
}
