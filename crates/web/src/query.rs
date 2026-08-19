//! What the address says about how this page was opened.
//!
//! **A fact about the launch, not a setting**, which is the whole reason it is
//! read from the query rather than kept anywhere: `--serve` is the same kind of
//! thing on the server, and nothing stores that either. A diagnostic that
//! outlived the page it was asked for on would be one somebody left switched on
//! by accident and then spent an afternoon reading the consequences of.
//!
//! Nothing here is authoritative and nothing here is a preference. There is no
//! router, so the query is the one thing a page can be handed *before* it
//! connects — which is exactly when the connection's own format has to be
//! decided.

use musli_web::api::Format;

/// Which format the websocket is asked to speak: `?format=json` for the one that
/// can be read by eye.
const FORMAT: &str = "format";

/// One parameter of the address, if it is there and not empty.
///
/// An absent parameter and an empty one are the same answer: `?format=` is
/// somebody who has not said which, and reading it as a name would be reading a
/// refusal as a choice.
fn param(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let params = web_sys::UrlSearchParams::new_with_str(&search).ok()?;
    let value = params.get(name)?;
    (!value.is_empty()).then_some(value)
}

/// The format this page asks the websocket to speak.
///
/// **Descriptive unless the address says otherwise**, and the address may only
/// say something the connection can actually survive. A keyed value crosses as
/// `musli::value::Value` and decoding one asks the decoder what it is looking
/// at, so a format that is not self-descriptive answers nothing: `wire` would
/// drop every config event in the opening burst — ports and buses arriving,
/// names and colours not — which is a bug this application has already paid for
/// once. That leaves two, and the other is JSON.
///
/// **JSON is the [`Text`] mode**, so what crosses is what the `*_config` tables
/// hold: fields keyed by name, enums spelled as the word, and identifiers as the
/// base64 they are called by. Which is the point — the traffic reads like the
/// database rather than like a hexdump.
///
/// A name this build cannot answer for leaves the default standing and says so
/// in the console. Refusing to connect at all would be a mistyped diagnostic
/// costing somebody the whole application.
///
/// [`Text`]: musli::mode::Text
pub(crate) fn format() -> Format {
    let Some(name) = param(FORMAT) else {
        return Format::Descriptive;
    };

    let Some(&format) = Format::ALL.iter().find(|f| f.name() == name) else {
        tracing::warn!(
            asked = name,
            "Not a format; speaking {}",
            Format::Descriptive
        );

        return Format::Descriptive;
    };

    // Two refusals rather than one, because they are two different mistakes and
    // only one of them is the asker's: a format this build was not compiled with
    // is a feature that is off, and one that cannot describe itself is a format
    // that would appear to work and quietly lose the settings.
    if !format.is_supported() {
        tracing::warn!(%format, "That format is not built in; speaking {}", Format::Descriptive);
        return Format::Descriptive;
    }

    if !format.is_self_descriptive() {
        tracing::warn!(
            %format,
            "That format cannot carry a configuration value; speaking {}",
            Format::Descriptive
        );

        return Format::Descriptive;
    }

    tracing::info!(%format, "Speaking a format the address asked for");
    format
}
