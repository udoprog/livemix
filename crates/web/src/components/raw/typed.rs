//! Which control a stored row is edited with, from what the schema says it
//! holds.

use api::Value;
use api::schema::{EnumValue, Range, Schema, Type};
use musli::value::Any;

use super::form::{self, Tree};

/// The control a described row is edited with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Control<'a> {
    Switch,
    Choice(&'a [EnumValue]),
    Integer(&'a Range),
    Number(&'a Range),
    Text,
    /// A form of its own, for an object, a list or a union.
    Form(&'a Type),
}

impl Control<'_> {
    /// Whether this is a form rather than one control.
    pub(super) fn is_form(&self) -> bool {
        matches!(self, Self::Form(_))
    }
}

/// A row's control, and whether the row may also hold nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Typed<'a> {
    pub(super) control: Control<'a>,
    pub(super) optional: bool,
}

impl<'a> Typed<'a> {
    /// The control for a value of `ty`, or `None` where the row stays on raw
    /// JSON: a type that cannot be resolved, or one optional twice over.
    pub(super) fn of(schema: &'a Schema, ty: &'a Type) -> Option<Self> {
        let (ty, optional) = match schema.resolve(ty)? {
            Type::Optional(inner) => (schema.resolve(inner)?, true),
            ty => (ty, false),
        };

        let control = match ty {
            Type::Bool => Control::Switch,
            Type::Enum(values) => Control::Choice(values),
            Type::Integer(range) => Control::Integer(range),
            Type::Number(range) => Control::Number(range),
            Type::String { .. } => Control::Text,
            Type::Object(_) | Type::List(_) | Type::Union(_) => Control::Form(ty),
            Type::Optional(_) | Type::Ref(_) => return None,
        };

        Some(Self { control, optional })
    }

    /// Whether `value` can be shown in the control without being changed. A
    /// number outside its range still fits; the field marks it.
    pub(super) fn fits(&self, schema: &Schema, value: &Value) -> bool {
        if is_null(value) {
            return self.optional;
        }

        match self.control {
            Control::Switch => value.as_bool().is_some(),
            Control::Choice(values) => values.iter().any(|choice| choice.matches(value)),
            Control::Integer(_) => integer(value).is_some(),
            Control::Number(_) => value.as_f64().is_some(),
            Control::Text => value.as_str().is_some(),
            Control::Form(ty) => Tree::of(value).is_some_and(|tree| form::fits(schema, ty, &tree)),
        }
    }
}

/// Whether `value` holds nothing.
pub(super) fn is_null(value: &Value) -> bool {
    matches!(value.as_any(), Any::Empty | Any::Option(None))
}

/// `value` as a whole number, where it is one, including a real with nothing
/// after the point.
pub(super) fn integer(value: &Value) -> Option<i64> {
    const EXACT: f64 = (1u64 << 53) as f64;

    if let Some(integer) = value.as_i64() {
        return Some(integer);
    }

    let real = value.as_f64()?;
    (real.fract() == 0.0 && real.abs() <= EXACT).then_some(real as i64)
}

#[cfg(test)]
mod tests {
    use api::{ConfigField, Value};

    use super::*;

    const FILE: &str = r#"{
        "version": 1,
        "definitions": {
            "on": { "type": "bool" },
            "kind": { "type": "enum", "values": [{ "name": "mono", "stored": 1 }, { "name": "stereo", "stored": 2 }] }
        },
        "targets": {
            "port": {
                "mute": { "ref": "on" },
                "kind": { "ref": "kind" },
                "app-hold": { "type": "enum", "values": ["suggest", "enforce"] },
                "ord": { "type": "integer", "min": 0 },
                "gain": { "type": "number", "min": 0, "step": 0.01 },
                "name": { "type": "string" },
                "color": { "type": "optional", "of": { "type": "string", "format": "color" } },
                "width": { "type": "optional", "of": { "type": "optional", "of": { "type": "integer" } } },
                "controller": { "type": "list", "of": { "type": "string" } },
                "channel": { "type": "object", "fields": {} }
            }
        }
    }"#;

    fn typed(schema: &Schema, field: ConfigField) -> Option<Typed<'_>> {
        let ty = schema.lookup(api::schema::RawTargetKind::Port, &field.key())?;
        Typed::of(schema, ty)
    }

    fn json(text: &str) -> Value {
        api::value_from_json(text).unwrap()
    }

    /// **Each simple type is edited with its own control**, through any
    /// reference, and a type this view does not draw stays on raw JSON.
    #[test]
    fn each_type_is_edited_with_its_control() {
        let schema = Schema::parse(FILE);
        assert!(schema.errors().is_empty(), "{:?}", schema.errors());

        let control = |field| typed(&schema, field).map(|typed| typed.control);

        assert_eq!(control(ConfigField::Mute), Some(Control::Switch));
        assert!(matches!(
            control(ConfigField::Kind),
            Some(Control::Choice(values)) if values.len() == 2
        ));
        assert!(matches!(
            control(ConfigField::AppHold),
            Some(Control::Choice(values)) if values[1].name == "enforce"
        ));
        assert!(matches!(
            control(ConfigField::Ord),
            Some(Control::Integer(range)) if range.min == Some(0.0)
        ));
        assert!(matches!(
            control(ConfigField::Gain),
            Some(Control::Number(range)) if range.step == Some(0.01)
        ));
        assert_eq!(control(ConfigField::Name), Some(Control::Text));

        let color = typed(&schema, ConfigField::Color).unwrap();
        assert_eq!(color.control, Control::Text);
        assert!(color.optional);
        assert!(!typed(&schema, ConfigField::Name).unwrap().optional);

        for field in [ConfigField::Controller, ConfigField::Channel] {
            assert!(
                control(field).is_some_and(|control| control.is_form()),
                "{field:?}"
            );
        }

        assert_eq!(control(ConfigField::Width), None);
    }

    /// **A value that is not of its type does not fit**, so the row opens on
    /// raw JSON rather than showing it as something it is not.
    #[test]
    fn a_value_of_another_type_does_not_fit() {
        let schema = Schema::parse(FILE);
        let fits = |field, text: &str| typed(&schema, field).unwrap().fits(&schema, &json(text));

        assert!(fits(ConfigField::Mute, "true"));
        assert!(!fits(ConfigField::Mute, "1"));
        assert!(!fits(ConfigField::Mute, "\"yes\""));
        assert!(!fits(ConfigField::Mute, "null"));

        assert!(fits(ConfigField::Kind, "2"));
        assert!(!fits(ConfigField::Kind, "9"), "an unlisted choice");
        assert!(!fits(ConfigField::Kind, "\"stereo\""));
        assert!(fits(ConfigField::AppHold, "\"enforce\""));
        assert!(!fits(ConfigField::AppHold, "\"always\""));

        assert!(fits(ConfigField::Ord, "3"));
        assert!(fits(ConfigField::Ord, "3.0"));
        assert!(
            fits(ConfigField::Ord, "-4"),
            "out of range is marked, not refused"
        );
        assert!(!fits(ConfigField::Ord, "2.5"));
        assert!(!fits(ConfigField::Ord, "\"3\""));

        assert!(fits(ConfigField::Gain, "0.25"));
        assert!(fits(ConfigField::Gain, "1"));
        assert!(!fits(ConfigField::Gain, "true"));

        assert!(fits(ConfigField::Name, "\"Kick\""));
        assert!(!fits(ConfigField::Name, "5"));

        assert!(
            fits(ConfigField::Color, "null"),
            "an optional row holds nothing"
        );
        assert!(fits(ConfigField::Color, "\"#ff0000\""));
    }

    /// **The schema this build ships draws the rows a strip is mostly made of**
    /// with controls, and a graph link with a form.
    #[test]
    fn the_shipped_schema_draws_a_ports_rows_with_controls() {
        let schema = Schema::stored();

        assert_eq!(
            typed(&schema, ConfigField::MidiEnabled).map(|typed| typed.control),
            Some(Control::Switch)
        );
        assert!(matches!(
            typed(&schema, ConfigField::Kind).map(|typed| typed.control),
            Some(Control::Choice(_))
        ));
        assert!(
            typed(&schema, ConfigField::Meter).is_some_and(|typed| typed.control.is_form()),
            "the meter taps are a list, drawn as a form"
        );

        let link = api::graph_link_key(api::GraphLinkId::new(1));
        let ty = schema
            .lookup(api::schema::RawTargetKind::Port, &link)
            .unwrap();
        assert!(Typed::of(&schema, ty).is_some_and(|typed| typed.control.is_form()));
    }
}
