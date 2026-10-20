//! Entities and their parameters, laid out for a terminal.

use std::fmt::Write;

/// One line per entity: kind, name and id, with what stands on another
/// entity indented under it.
pub(crate) fn list(entities: &[api::Entity]) -> String {
    let kind = column(entities.iter().map(|entity| entity.kind.as_str().len()));
    let name = column(
        entities
            .iter()
            .map(|entity| indent(entity).len() + label(entity).len()),
    );

    let mut out = String::new();

    for entity in entities {
        let named = format!("{}{}", indent(entity), label(entity));

        _ = writeln!(
            out,
            "{:<kind$}  {named:<name$}  {}",
            entity.kind.as_str(),
            entity.id
        );
    }

    out
}

/// Each entity as a heading, then its parameters: name, where it stands, its
/// range, and its address.
pub(crate) fn params(entities: &[api::Entity]) -> String {
    let mut out = String::new();

    for (index, entity) in entities.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }

        _ = writeln!(
            out,
            "{} {} ({})",
            entity.kind.as_str(),
            label(entity),
            entity.id
        );

        let name = column(entity.params.iter().map(|param| shown(param).len()));
        let text = column(entity.params.iter().map(|param| param.text.len()));
        let span = column(entity.params.iter().map(|param| range(param).len()));

        for param in &entity.params {
            _ = writeln!(
                out,
                "  {:<name$}  {:<text$}  {:<span$}  {}",
                shown(param),
                param.text,
                range(param),
                param.address
            );
        }
    }

    out
}

/// A parameter after a change: where it now stands.
pub(crate) fn changed(param: &api::Param) -> String {
    match param.kind {
        api::ParamKind::Trigger => format!("{}: fired\n", shown(param)),
        _ => format!("{}\n", param.text),
    }
}

/// What a parameter is called on screen: its label where it has one, since a
/// route's name is its address.
fn shown(param: &api::Param) -> &str {
    if param.label.is_empty() {
        &param.name
    } else {
        &param.label
    }
}

/// The values a parameter takes.
fn range(param: &api::Param) -> String {
    match param.kind {
        api::ParamKind::Switch => String::from("on/off"),
        api::ParamKind::Trigger => String::from("trigger"),
        api::ParamKind::Choice => param.choices.join("/"),
        api::ParamKind::Number if param.unit == "dB" && param.min <= dsp::SILENCE_DB => {
            format!("-inf..{} dB", number(param.max))
        }
        api::ParamKind::Number if param.unit.is_empty() => {
            format!("{}..{}", number(param.min), number(param.max))
        }
        api::ParamKind::Number => format!(
            "{}..{} {}",
            number(param.min),
            number(param.max),
            param.unit
        ),
    }
}

fn number(value: f32) -> String {
    let mut text = format!("{value:.2}");

    while text.contains('.') && (text.ends_with('0') || text.ends_with('.')) {
        text.pop();
    }

    text
}

/// What an entity is called on screen, which is its id where it has no name.
fn label(entity: &api::Entity) -> &str {
    if entity.name.is_empty() {
        &entity.id
    } else {
        &entity.name
    }
}

fn indent(entity: &api::Entity) -> &'static str {
    if entity.parent.is_some() { "  " } else { "" }
}

fn column(widths: impl Iterator<Item = usize>) -> usize {
    widths.max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::range;

    fn param(kind: api::ParamKind, min: f32, max: f32, unit: &str) -> api::Param {
        api::Param {
            address: String::from("in:1/gain"),
            name: String::from("gain"),
            label: String::new(),
            kind,
            value: 0.0,
            min,
            max,
            unit: unit.to_owned(),
            text: String::new(),
            choices: vec![String::from("bell"), String::from("shelf")],
        }
    }

    #[test]
    fn a_range_reads_as_the_values_it_takes() {
        assert_eq!(
            range(&param(api::ParamKind::Number, -144.0, 12.0, "dB")),
            "-inf..12 dB"
        );
        assert_eq!(
            range(&param(api::ParamKind::Number, -1.0, 1.0, "")),
            "-1..1"
        );
        assert_eq!(
            range(&param(api::ParamKind::Number, 20.0, 20000.0, "Hz")),
            "20..20000 Hz"
        );
        assert_eq!(
            range(&param(api::ParamKind::Switch, 0.0, 1.0, "")),
            "on/off"
        );
        assert_eq!(
            range(&param(api::ParamKind::Choice, 0.0, 1.0, "")),
            "bell/shelf"
        );
    }
}
