//! A description of the value each known stored field holds, read from
//! [`STORED_SCHEMA`] so a stored editor can offer a typed control in place of
//! raw JSON.
//!
//! The file is one JSON object:
//!
//! ```json
//! {
//!   "version": 1,
//!   "definitions": { "<name>": <type>, ... },
//!   "targets": { "<raw target kind>": { "<key pattern>": <type>, ... }, ... }
//! }
//! ```
//!
//! A key pattern is a [`ConfigKey`] text in which `[*]` stands for any one
//! index or identifier, such as `graph-link[*]`. A type is one of:
//!
//! - `{"type": "bool"}`
//! - `{"type": "integer" | "number", "min"?, "max"?, "step"?, "unit"?}`
//! - `{"type": "string", "format"?}`, where `format` is a hint such as `color`
//! - `{"type": "enum", "values": [...]}`, each value either a text stored as
//!   itself or `{"name": <text>, "stored": <integer>}` for one stored as a
//!   number
//! - `{"type": "optional", "of": <type>}`: absent or null, or the inner type
//! - `{"type": "list", "of": <type>}`
//! - `{"type": "object", "fields": {"<name>": <type>, ...}}`, where a field of
//!   an `optional` type may be left out
//! - `{"type": "union", "tag": "<field>", "variants": {"<tag>": {"fields":
//!   {...}}, ...}}`: an object whose `tag` field picks the variant
//! - `{"ref": "<definition>"}`
//!
//! Reading is resilient: an entry that is malformed, of an unknown type, or
//! names an unknown definition is dropped on its own and recorded in
//! [`Schema::errors`]. Only a file that is not an object of this version is
//! refused as a whole.

use core::fmt;
use std::collections::BTreeMap;

use crate::{ConfigField, ConfigKey, ConfigSegment, RawTarget, Value};

/// The schema this build ships.
pub const STORED_SCHEMA: &str = include_str!("../schema/stored.json");

/// The only version of the file this build reads.
const VERSION: i64 = 1;

/// Which kind of row a [`RawTarget`] is, without the identifiers naming one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RawTargetKind {
    Global,
    Session,
    Port,
    Bus,
    Dca,
    Controller,
    Send,
    BusOutput,
    DirectOut,
    Plugin,
    Track,
    Snippet,
    Recording,
}

impl RawTargetKind {
    /// Every kind there is.
    pub const ALL: [RawTargetKind; 13] = [
        Self::Global,
        Self::Session,
        Self::Port,
        Self::Bus,
        Self::Dca,
        Self::Controller,
        Self::Send,
        Self::BusOutput,
        Self::DirectOut,
        Self::Plugin,
        Self::Track,
        Self::Snippet,
        Self::Recording,
    ];

    /// The name the schema file keys this kind by, which is the tag
    /// [`RawTarget`] is encoded with.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Session => "session",
            Self::Port => "port",
            Self::Bus => "bus",
            Self::Dca => "dca",
            Self::Controller => "controller",
            Self::Send => "send",
            Self::BusOutput => "bus-output",
            Self::DirectOut => "direct-out",
            Self::Plugin => "plugin",
            Self::Track => "track",
            Self::Snippet => "snippet",
            Self::Recording => "recording",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

impl RawTarget {
    /// Which kind of row this is.
    pub const fn kind(self) -> RawTargetKind {
        match self {
            Self::Global => RawTargetKind::Global,
            Self::Session => RawTargetKind::Session,
            Self::Port { .. } => RawTargetKind::Port,
            Self::Bus { .. } => RawTargetKind::Bus,
            Self::Dca { .. } => RawTargetKind::Dca,
            Self::Controller { .. } => RawTargetKind::Controller,
            Self::Send { .. } => RawTargetKind::Send,
            Self::BusOutput { .. } => RawTargetKind::BusOutput,
            Self::DirectOut { .. } => RawTargetKind::DirectOut,
            Self::Plugin { .. } => RawTargetKind::Plugin,
            Self::Track { .. } => RawTargetKind::Track,
            Self::Snippet { .. } => RawTargetKind::Snippet,
            Self::Recording { .. } => RawTargetKind::Recording,
        }
    }
}

/// The value one stored field, or one part of it, holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Bool,
    Integer(Range),
    Number(Range),
    String {
        format: Option<String>,
    },
    Enum(Vec<EnumValue>),
    Optional(Box<Type>),
    List(Box<Type>),
    Object(Vec<Field>),
    Union(Union),
    /// A named definition, resolved with [`Schema::resolve`].
    Ref(String),
}

/// The bounds and presentation of a numeric value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Range {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
}

/// One choice of an enum.
#[derive(Debug, Clone, PartialEq)]
pub struct EnumValue {
    /// The canonical text of the choice.
    pub name: String,
    /// The integer it is stored as, or `None` where it is stored as its name.
    pub stored: Option<i64>,
}

impl EnumValue {
    /// The value a row holding this choice holds.
    pub fn value(&self) -> Value {
        match self.stored {
            Some(stored) => Value::i64(stored),
            None => Value::from(self.name.clone()),
        }
    }

    /// Whether `value` is this choice as stored.
    pub fn matches(&self, value: &Value) -> bool {
        match self.stored {
            Some(stored) => value.as_i64() == Some(stored),
            None => value.as_str() == Some(self.name.as_str()),
        }
    }
}

/// One named member of an object or a union variant.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
}

/// An object whose `tag` field says which variant the rest of it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Union {
    pub tag: String,
    pub variants: Vec<Variant>,
}

impl Union {
    /// The variant `value` is, by its tag.
    pub fn variant_of(&self, value: &Value) -> Option<&Variant> {
        let tag = member(value.as_map()?, &self.tag)?.as_str()?;
        self.variants.iter().find(|variant| variant.name == tag)
    }
}

/// One variant of a [`Union`], and the fields beside its tag.
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<Field>,
}

/// One segment of a [`KeyPattern`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternSegment {
    Field(ConfigField),
    /// Any one index or identifier.
    Any,
}

/// A configuration key, or a family of them told apart by an identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPattern {
    segments: Vec<PatternSegment>,
}

impl KeyPattern {
    /// The segments of the pattern.
    pub fn segments(&self) -> &[PatternSegment] {
        &self.segments
    }

    /// Whether `key` is one this pattern describes.
    pub fn matches(&self, key: &ConfigKey) -> bool {
        let key = key.as_slice();

        key.len() == self.segments.len()
            && self
                .segments
                .iter()
                .zip(key)
                .all(|(pattern, segment)| match (pattern, segment) {
                    (PatternSegment::Field(a), ConfigSegment::Field(b)) => a == b,
                    (PatternSegment::Any, ConfigSegment::Index(_) | ConfigSegment::Id(_)) => true,
                    _ => false,
                })
    }

    fn parse(text: &str) -> Result<Self, String> {
        let mut segments = Vec::new();
        let mut rest = text.trim();

        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("[*]") {
                if segments.is_empty() {
                    return Err(String::from("a key pattern starts with a field"));
                }

                segments.push(PatternSegment::Any);
                rest = after;
                continue;
            }

            if !segments.is_empty() {
                rest = rest
                    .strip_prefix('.')
                    .ok_or_else(|| format!("expected `.` or `[*]` before {rest:?}"))?;
            }

            let end = rest.find(['.', '[']).unwrap_or(rest.len());
            let (word, after) = rest.split_at(end);

            let field = word
                .parse::<ConfigField>()
                .map_err(|_| format!("{word:?} is not a configuration field"))?;

            segments.push(PatternSegment::Field(field));
            rest = after;
        }

        if segments.is_empty() {
            return Err(String::from("an empty key pattern"));
        }

        Ok(Self { segments })
    }
}

impl fmt::Display for KeyPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, segment) in self.segments.iter().enumerate() {
            match segment {
                PatternSegment::Field(field) => {
                    if at > 0 {
                        f.write_str(".")?;
                    }
                    f.write_str(field.as_str())?;
                }
                PatternSegment::Any => f.write_str("[*]")?,
            }
        }

        Ok(())
    }
}

/// One entry of the file that could not be read, and was left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError {
    /// Where in the file, as a dotted path of the members leading to it.
    pub path: String,
    pub message: String,
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// Every known stored field's type, by target kind and key.
#[derive(Debug, Clone, Default)]
pub struct Schema {
    definitions: BTreeMap<String, Type>,
    targets: BTreeMap<RawTargetKind, Vec<(KeyPattern, Type)>>,
    errors: Vec<SchemaError>,
}

impl Schema {
    /// The schema this build ships, see [`STORED_SCHEMA`].
    pub fn stored() -> Self {
        Self::parse(STORED_SCHEMA)
    }

    /// Read a schema file. Never fails: what cannot be read is left out and
    /// reported in [`Schema::errors`].
    pub fn parse(text: &str) -> Self {
        let mut schema = Self::default();

        let Ok(root) = musli::json::from_str::<Value>(text) else {
            schema.error("", "not JSON");
            return schema;
        };

        let Some(root) = root.as_map() else {
            schema.error("", "not an object");
            return schema;
        };

        match member(root, "version").and_then(Value::as_i64) {
            Some(VERSION) => {}
            Some(other) => {
                schema.error("version", format!("version {other} is not {VERSION}"));
                return schema;
            }
            None => {
                schema.error("version", "missing");
                return schema;
            }
        }

        let definitions = member(root, "definitions").and_then(Value::as_map);

        let mut parser = Parser {
            names: definitions
                .into_iter()
                .flatten()
                .filter_map(|(name, _)| name.as_str())
                .collect(),
            errors: Vec::new(),
        };

        for (name, value) in definitions.into_iter().flatten() {
            let Some(name) = name.as_str() else {
                continue;
            };

            let path = format!("definitions.{name}");

            if let Some(ty) = parser.ty(&path, value) {
                schema.definitions.insert(String::from(name), ty);
            }
        }

        match member(root, "targets").map(Value::as_map) {
            Some(Some(targets)) => {
                for (kind, entries) in targets {
                    let name = kind.as_str().unwrap_or_default();
                    let path = format!("targets.{name}");

                    let Some(kind) = RawTargetKind::from_name(name) else {
                        parser.error(&path, "not a raw target kind");
                        continue;
                    };

                    let Some(entries) = entries.as_map() else {
                        parser.error(&path, "not an object");
                        continue;
                    };

                    let fields = schema.targets.entry(kind).or_default();

                    for (key, value) in entries {
                        let text = key.as_str().unwrap_or_default();
                        let path = format!("{path}.{text}");

                        let pattern = match KeyPattern::parse(text) {
                            Ok(pattern) => pattern,
                            Err(message) => {
                                parser.error(&path, message);
                                continue;
                            }
                        };

                        if let Some(ty) = parser.ty(&path, value) {
                            fields.push((pattern, ty));
                        }
                    }
                }
            }
            Some(None) => parser.error("targets", "not an object"),
            None => parser.error("targets", "missing"),
        }

        schema.errors.extend(parser.errors);
        schema.check_references();
        schema
    }

    /// What could not be read, in file order.
    pub fn errors(&self) -> &[SchemaError] {
        &self.errors
    }

    /// The type of the value `key` holds on a row of `kind`, or `None` where
    /// the field is not described and is edited as raw JSON.
    pub fn lookup(&self, kind: RawTargetKind, key: &ConfigKey) -> Option<&Type> {
        self.targets
            .get(&kind)?
            .iter()
            .find(|(pattern, _)| pattern.matches(key))
            .map(|(_, ty)| ty)
    }

    /// Every described key of one kind of row, in file order.
    pub fn fields(&self, kind: RawTargetKind) -> &[(KeyPattern, Type)] {
        self.targets
            .get(&kind)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// One named definition.
    pub fn definition(&self, name: &str) -> Option<&Type> {
        self.definitions.get(name)
    }

    /// Follow `ty` through any references to the type it stands for, or
    /// `None` where it names a definition that was left out.
    pub fn resolve<'a>(&'a self, mut ty: &'a Type) -> Option<&'a Type> {
        for _ in 0..=self.definitions.len() {
            let Type::Ref(name) = ty else {
                return Some(ty);
            };

            ty = self.definitions.get(name)?;
        }

        None
    }

    fn error(&mut self, path: &str, message: impl Into<String>) {
        self.errors.push(SchemaError {
            path: String::from(path),
            message: message.into(),
        });
    }

    /// Report a reference to a definition that was itself left out, which
    /// [`Schema::resolve`] answers as undescribed.
    fn check_references(&mut self) {
        fn walk(
            ty: &Type,
            definitions: &BTreeMap<String, Type>,
            path: &str,
            out: &mut Vec<SchemaError>,
        ) {
            let fields = |fields: &[Field], out: &mut Vec<SchemaError>| {
                for field in fields {
                    walk(
                        &field.ty,
                        definitions,
                        &format!("{path}.{}", field.name),
                        out,
                    );
                }
            };

            match ty {
                Type::Ref(name) if !definitions.contains_key(name) => out.push(SchemaError {
                    path: String::from(path),
                    message: format!("definition {name:?} was left out"),
                }),
                Type::Optional(inner) | Type::List(inner) => walk(inner, definitions, path, out),
                Type::Object(members) => fields(members, out),
                Type::Union(union) => {
                    for variant in &union.variants {
                        fields(&variant.fields, out);
                    }
                }
                _ => {}
            }
        }

        let mut out = Vec::new();

        for (name, ty) in &self.definitions {
            walk(
                ty,
                &self.definitions,
                &format!("definitions.{name}"),
                &mut out,
            );
        }

        for (kind, fields) in &self.targets {
            for (pattern, ty) in fields {
                let path = format!("targets.{}.{pattern}", kind.as_str());
                walk(ty, &self.definitions, &path, &mut out);
            }
        }

        self.errors.extend(out);
    }
}

/// The member of a JSON object named `name`.
fn member<'a>(map: &'a [(Value, Value)], name: &str) -> Option<&'a Value> {
    map.iter()
        .find(|(key, _)| key.as_str() == Some(name))
        .map(|(_, value)| value)
}

struct Parser<'a> {
    names: Vec<&'a str>,
    errors: Vec<SchemaError>,
}

impl Parser<'_> {
    fn error(&mut self, path: &str, message: impl Into<String>) {
        self.errors.push(SchemaError {
            path: String::from(path),
            message: message.into(),
        });
    }

    /// One type, or `None` (and an error) where it cannot be read.
    fn ty(&mut self, path: &str, value: &Value) -> Option<Type> {
        let Some(map) = value.as_map() else {
            self.error(path, "a type is an object");
            return None;
        };

        if let Some(name) = member(map, "ref") {
            let Some(name) = name.as_str() else {
                self.error(path, "`ref` is a definition's name");
                return None;
            };

            if !self.names.contains(&name) {
                self.error(path, format!("no definition named {name:?}"));
                return None;
            }

            return Some(Type::Ref(String::from(name)));
        }

        let Some(kind) = member(map, "type").and_then(Value::as_str) else {
            self.error(path, "missing `type`");
            return None;
        };

        Some(match kind {
            "bool" => Type::Bool,
            "integer" => Type::Integer(self.range(path, map)?),
            "number" => Type::Number(self.range(path, map)?),
            "string" => Type::String {
                format: self.text(path, map, "format")?,
            },
            "enum" => Type::Enum(self.values(path, map)?),
            "optional" => Type::Optional(Box::new(self.inner(path, map)?)),
            "list" => Type::List(Box::new(self.inner(path, map)?)),
            "object" => Type::Object(self.fields(path, map)?),
            "union" => Type::Union(self.union(path, map)?),
            other => {
                self.error(path, format!("unknown type {other:?}"));
                return None;
            }
        })
    }

    fn inner(&mut self, path: &str, map: &[(Value, Value)]) -> Option<Type> {
        let Some(of) = member(map, "of") else {
            self.error(path, "missing `of`");
            return None;
        };

        self.ty(&format!("{path}.of"), of)
    }

    fn text(&mut self, path: &str, map: &[(Value, Value)], name: &str) -> Option<Option<String>> {
        match member(map, name) {
            None => Some(None),
            Some(value) => match value.as_str() {
                Some(text) => Some(Some(String::from(text))),
                None => {
                    self.error(path, format!("`{name}` is text"));
                    None
                }
            },
        }
    }

    fn range(&mut self, path: &str, map: &[(Value, Value)]) -> Option<Range> {
        let mut number = |name: &str| match member(map, name) {
            None => Some(None),
            Some(value) => match value.as_f64() {
                Some(number) => Some(Some(number)),
                None => {
                    self.error(path, format!("`{name}` is a number"));
                    None
                }
            },
        };

        let min = number("min")?;
        let max = number("max")?;
        let step = number("step")?;

        if let (Some(min), Some(max)) = (min, max)
            && min > max
        {
            self.error(path, "`min` is above `max`");
            return None;
        }

        Some(Range {
            min,
            max,
            step,
            unit: self.text(path, map, "unit")?,
        })
    }

    fn values(&mut self, path: &str, map: &[(Value, Value)]) -> Option<Vec<EnumValue>> {
        let Some(values) = member(map, "values").and_then(Value::as_sequence) else {
            self.error(path, "`values` is a list");
            return None;
        };

        let mut out = Vec::<EnumValue>::new();

        for (at, value) in values.iter().enumerate() {
            let path = format!("{path}.values[{at}]");

            let parsed = if let Some(name) = value.as_str() {
                EnumValue {
                    name: String::from(name),
                    stored: None,
                }
            } else if let Some(entry) = value.as_map()
                && let Some(name) = member(entry, "name").and_then(Value::as_str)
                && let Some(stored) = member(entry, "stored").and_then(Value::as_i64)
            {
                EnumValue {
                    name: String::from(name),
                    stored: Some(stored),
                }
            } else {
                self.error(
                    &path,
                    "a text, or `{\"name\": <text>, \"stored\": <integer>}`",
                );
                continue;
            };

            if out.iter().any(|seen| seen.name == parsed.name) {
                self.error(&path, format!("{:?} is listed twice", parsed.name));
                continue;
            }

            out.push(parsed);
        }

        if out.is_empty() {
            self.error(path, "an enum with no values");
            return None;
        }

        Some(out)
    }

    fn fields(&mut self, path: &str, map: &[(Value, Value)]) -> Option<Vec<Field>> {
        let Some(fields) = member(map, "fields").and_then(Value::as_map) else {
            self.error(path, "`fields` is an object");
            return None;
        };

        let mut out = Vec::new();

        for (name, value) in fields {
            let Some(name) = name.as_str() else {
                continue;
            };

            if let Some(ty) = self.ty(&format!("{path}.{name}"), value) {
                out.push(Field {
                    name: String::from(name),
                    ty,
                });
            }
        }

        Some(out)
    }

    fn union(&mut self, path: &str, map: &[(Value, Value)]) -> Option<Union> {
        let Some(tag) = member(map, "tag").and_then(Value::as_str) else {
            self.error(path, "`tag` names the field that picks a variant");
            return None;
        };

        let Some(variants) = member(map, "variants").and_then(Value::as_map) else {
            self.error(path, "`variants` is an object");
            return None;
        };

        let mut out = Vec::new();

        for (name, value) in variants {
            let Some(name) = name.as_str() else {
                continue;
            };

            let path = format!("{path}.{name}");

            let Some(variant) = value.as_map() else {
                self.error(&path, "a variant is an object");
                continue;
            };

            let fields = match member(variant, "fields") {
                None => Vec::new(),
                Some(_) => match self.fields(&path, variant) {
                    Some(fields) => fields,
                    None => continue,
                },
            };

            out.push(Variant {
                name: String::from(name),
                fields,
            });
        }

        if out.is_empty() {
            self.error(path, "a union with no variants");
            return None;
        }

        Some(Union {
            tag: String::from(tag),
            variants: out,
        })
    }
}

#[cfg(test)]
mod tests;
