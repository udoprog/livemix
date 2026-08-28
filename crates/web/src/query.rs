//! What the address says about how this page was opened.

use musli_web::api::Format;

/// Which format the websocket is asked to speak: `?format=json` for the one that
/// can be read by eye.
const FORMAT: &str = "format";

/// One parameter of the address, if it is there and not empty.
fn param(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let params = web_sys::UrlSearchParams::new_with_str(&search).ok()?;
    let value = params.get(name)?;
    (!value.is_empty()).then_some(value)
}

/// The format this page asks the websocket to speak.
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
