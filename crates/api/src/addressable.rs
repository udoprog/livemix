//! Everything on the desk that has an address, listed with where each of its
//! controls stands, for a client that has no surface of its own to read them
//! off: the command line, and the HTTP API.

use musli::{Decode, Encode};

use crate::is_default;

/// What kind of thing an [`Entity`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum EntityKind {
    Input,
    Output,
    Bus,
    Send,
    Dca,
    Effect,
    Track,
    Routing,
    Desk,
}

impl EntityKind {
    pub const ALL: [EntityKind; 9] = [
        EntityKind::Input,
        EntityKind::Output,
        EntityKind::Bus,
        EntityKind::Send,
        EntityKind::Dca,
        EntityKind::Effect,
        EntityKind::Track,
        EntityKind::Routing,
        EntityKind::Desk,
    ];

    /// The word this kind is written and filtered by.
    pub fn as_str(self) -> &'static str {
        match self {
            EntityKind::Input => "input",
            EntityKind::Output => "output",
            EntityKind::Bus => "bus",
            EntityKind::Send => "send",
            EntityKind::Dca => "dca",
            EntityKind::Effect => "effect",
            EntityKind::Track => "track",
            EntityKind::Routing => "routing",
            EntityKind::Desk => "desk",
        }
    }

    /// Read a kind back, accepting the short prefixes addresses use too.
    pub fn parse(word: &str) -> Option<Self> {
        let word = word.trim().to_ascii_lowercase();

        Some(match word.as_str() {
            "input" | "in" => EntityKind::Input,
            "output" | "out" => EntityKind::Output,
            "bus" => EntityKind::Bus,
            "send" => EntityKind::Send,
            "dca" => EntityKind::Dca,
            "effect" | "fx" => EntityKind::Effect,
            "track" => EntityKind::Track,
            "routing" | "route" => EntityKind::Routing,
            "desk" | "global" => EntityKind::Desk,
            _ => return None,
        })
    }
}

/// How a parameter is worked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum ParamKind {
    /// On or off; `value` is 0 or 1 and it can be toggled.
    Switch,
    /// Fires when set on or toggled, and holds no state of its own.
    Trigger,
    /// A number between `min` and `max`, in `unit`.
    Number,
    /// One of `choices`, by name or by its position as `value`.
    Choice,
}

/// One addressable parameter and where it stands now.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Param {
    /// The full address, which reads back as a [`crate::ControlAddress`].
    pub address: String,
    /// The part of the address after the entity, unique within it.
    pub name: String,
    /// What a person calls it, where that says more than `name`.
    #[musli(default, skip_encoding_if = is_default)]
    pub label: String,
    pub kind: ParamKind,
    pub value: f32,
    pub min: f32,
    pub max: f32,
    #[musli(default, skip_encoding_if = is_default)]
    pub unit: String,
    /// The value as it reads, unit and all.
    pub text: String,
    #[musli(default, skip_encoding_if = is_default)]
    pub choices: Vec<String>,
}

/// One thing on the desk with addressable parameters.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Entity {
    /// What it is selected by when its name is ambiguous, and, for every
    /// entity but an effect's on/off switch, what its parameters' addresses
    /// begin with.
    pub id: String,
    pub kind: EntityKind,
    pub name: String,
    /// The `id` of the entity this one stands on: a send's bus, an effect's
    /// strip.
    #[musli(default, skip_encoding_if = is_default)]
    pub parent: Option<String>,
    pub params: Vec<Param>,
}

/// **List entities and their parameters.** With `entity`, only the one it
/// selects (by id, or by name with an optional kind prefix) and the entities
/// standing on it; with `kind`, only entities of that kind.
#[derive(Debug, Default, Encode, Decode)]
pub struct ListEntitiesRequest {
    pub entity: Option<String>,
    pub kind: Option<EntityKind>,
}

/// The entities asked for, or the reason the selection matched nothing.
#[derive(Debug, Default, Encode, Decode)]
pub struct ListEntitiesResponse {
    pub entities: Vec<Entity>,
    pub error: Option<String>,
}

/// Read one parameter by address.
#[derive(Debug, Encode, Decode)]
pub struct ReadParamRequest {
    pub address: String,
}

/// What to do to one parameter.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum ParamChange {
    /// Set it to a value written as text: a number with or without its unit,
    /// `on` or `off`, or a choice's name.
    Set { value: String },
    /// Flip a switch, or fire a trigger.
    Toggle,
}

/// Change one parameter by address.
#[derive(Debug, Encode, Decode)]
pub struct WriteParamRequest {
    pub address: String,
    pub change: ParamChange,
}

/// The parameter as it stands after the request, or why there is none.
#[derive(Debug, Default, Encode, Decode)]
pub struct ParamResponse {
    pub param: Option<Param>,
    pub error: Option<String>,
}
