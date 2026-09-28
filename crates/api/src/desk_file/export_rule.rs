use musli::alloc::Global;
use musli::{Context, Decode, Decoder, Encode, Encoder};

use crate::{Rule, rule::InvalidPattern};

// Compacting a file must not change the stored and wire rule formats.
#[derive(Encode, Decode)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
#[musli(global)]
enum ExportRule {
    All {
        #[musli(default, skip_encoding_if = Vec::is_empty)]
        rules: Vec<ExportRule>,
    },
    Any {
        #[musli(default, skip_encoding_if = Vec::is_empty)]
        rules: Vec<ExportRule>,
    },
    Not {
        rule: Box<ExportRule>,
    },
    #[musli(Text, name = "eq")]
    Equals {
        property: String,
        #[musli(default, skip_encoding_if = String::is_empty)]
        value: String,
    },
    #[musli(Text, name = "match")]
    Matches {
        property: String,
        #[musli(default, skip_encoding_if = String::is_empty)]
        pattern: String,
    },
    Set {
        property: String,
    },
}

impl From<&Rule> for ExportRule {
    fn from(rule: &Rule) -> Self {
        match rule {
            Rule::All { rules } => Self::All {
                rules: rules.iter().map(Self::from).collect(),
            },
            Rule::Any { rules } => Self::Any {
                rules: rules.iter().map(Self::from).collect(),
            },
            Rule::Not { rule } => Self::Not {
                rule: Box::new(Self::from(rule.as_ref())),
            },
            Rule::Equals { property, value } => Self::Equals {
                property: property.clone(),
                value: value.clone(),
            },
            Rule::Matches { property, pattern } => Self::Matches {
                property: property.clone(),
                pattern: pattern.to_string(),
            },
            Rule::Set { property } => Self::Set {
                property: property.clone(),
            },
        }
    }
}

impl ExportRule {
    fn into_rule(self) -> Result<Rule, InvalidPattern> {
        Ok(match self {
            Self::All { rules } => Rule::All {
                rules: rules
                    .into_iter()
                    .map(Self::into_rule)
                    .collect::<Result<_, _>>()?,
            },
            Self::Any { rules } => Rule::Any {
                rules: rules
                    .into_iter()
                    .map(Self::into_rule)
                    .collect::<Result<_, _>>()?,
            },
            Self::Not { rule } => Rule::Not {
                rule: Box::new(rule.into_rule()?),
            },
            Self::Equals { property, value } => Rule::Equals { property, value },
            Self::Matches { property, pattern } => Rule::matches(property, &pattern)?,
            Self::Set { property } => Rule::Set { property },
        })
    }
}

pub(super) fn encode<E>(rule: &Rule, encoder: E) -> Result<(), E::Error>
where
    E: Encoder<Mode = musli::mode::Text>,
{
    ExportRule::from(rule).encode(encoder)
}

pub(super) fn decode<'de, D>(decoder: D) -> Result<Rule, D::Error>
where
    D: Decoder<'de, Mode = musli::mode::Text, Allocator = Global>,
{
    let cx = decoder.cx();
    ExportRule::decode(decoder)?
        .into_rule()
        .map_err(|error| cx.custom(error))
}
