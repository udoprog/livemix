//! The HTTP API: addressable parameters as JSON under `/api/`, answering only
//! while **Settings > Address > HTTP API** is on.
//!
//! - `GET /api/entities` lists everything, `?kind=input` narrows it.
//! - `GET /api/entities/{entity}` is one entity and whatever stands on it.
//! - `GET /api/params/{address}` reads one parameter.
//! - `PUT /api/params/{address}` sets it from `{"value": ...}`.
//! - `POST /api/toggle/{address}` flips a switch or fires a trigger.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use musli::{Decode, Encode};

use api::ValueExt;

use crate::shared::{ParamError, Shared};

/// Every entity a listing answers with.
#[derive(Encode)]
#[musli(Text, name_all = "kebab-case")]
struct Entities {
    entities: Vec<api::Entity>,
}

/// What went wrong, as every refusal says it.
#[derive(Encode)]
#[musli(Text, name_all = "kebab-case")]
struct Refusal {
    error: String,
}

/// The body of a `PUT`, whichever of text, number or switch its value is.
#[derive(Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Put<T> {
    value: T,
}

pub(super) async fn handler(
    State(state): State<super::WebState>,
    method: Method,
    Path(rest): Path<String>,
    uri: Uri,
    body: Bytes,
) -> Response {
    let (status, json) = answer(&state.shared, &method, &rest, uri.query(), &body);
    (status, [(header::CONTENT_TYPE, "application/json")], json).into_response()
}

/// Whether the HTTP API has been turned on.
fn enabled(shared: &Shared) -> bool {
    shared
        .shared()
        .config()
        .lock()
        .get(&api::ServerConfig::KEY)
        .and_then(api::ServerConfig::decode)
        .is_some_and(|config| config.http_api)
}

/// One request below `/api/`, answered as a status and its JSON.
pub(super) fn answer(
    shared: &Shared,
    method: &Method,
    rest: &str,
    query: Option<&str>,
    body: &[u8],
) -> (StatusCode, String) {
    if !enabled(shared) {
        return refuse(
            StatusCode::NOT_FOUND,
            "The HTTP API is off. Turn it on in Settings > Address.",
        );
    }

    let (route, address) = match rest.split_once('/') {
        Some((route, address)) => (route, Some(address)),
        None => (rest, None),
    };

    let state = shared.shared();

    let result = match (route, address, method) {
        ("entities", entity, &Method::GET) => {
            let kind = match query_value(query, "kind") {
                Some(word) => match api::EntityKind::parse(&word) {
                    Some(kind) => Some(kind),
                    None => {
                        return refuse(
                            StatusCode::BAD_REQUEST,
                            &format!("{word} is not a kind of entity"),
                        );
                    }
                },
                None => None,
            };

            let entity = entity.filter(|entity| !entity.is_empty());

            return match state.select_entities(entity, kind) {
                Ok(entities) => ok(&Entities { entities }),
                Err(error) => failed(error),
            };
        }
        ("params", Some(address), &Method::GET) => state.read_param(address),
        ("params", Some(address), &Method::PUT) => {
            let Some(value) = written_value(body) else {
                return refuse(
                    StatusCode::BAD_REQUEST,
                    "Send the value as {\"value\": ...}",
                );
            };

            state.write_param(address, &api::ParamChange::Set { value })
        }
        ("toggle", Some(address), &Method::POST) => {
            state.write_param(address, &api::ParamChange::Toggle)
        }
        ("entities" | "params" | "toggle", Some(_), _) | ("entities", None, _) => {
            return refuse(
                StatusCode::METHOD_NOT_ALLOWED,
                &format!("{method} is not answered here"),
            );
        }
        _ => {
            return refuse(StatusCode::NOT_FOUND, &format!("Nothing is at /api/{rest}"));
        }
    };

    match result {
        Ok(param) => ok(&param),
        Err(error) => failed(error),
    }
}

/// A `PUT` body as the text a parameter is set from: `{"value": ...}`, a bare
/// JSON value, or plain text.
fn written_value(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?.trim();

    if let Ok(put) = musli::json::from_str::<Put<String>>(text) {
        return Some(put.value);
    }

    if let Ok(put) = musli::json::from_str::<Put<bool>>(text) {
        return Some(switch(put.value));
    }

    if let Ok(put) = musli::json::from_str::<Put<f64>>(text) {
        return Some(put.value.to_string());
    }

    let Some(value) = api::value_from_json(text) else {
        return (!text.is_empty()).then(|| text.to_owned());
    };

    if let Some(text) = value.as_string() {
        return Some(text);
    }

    if let Some(on) = value.as_bool() {
        return Some(switch(on));
    }

    value.as_f64().map(|number| number.to_string())
}

fn switch(on: bool) -> String {
    String::from(if on { "on" } else { "off" })
}

/// One `key=value` from a query string.
fn query_value(query: Option<&str>, key: &str) -> Option<String> {
    query?
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(name, _)| *name == key)
        .map(|(_, value)| value.to_owned())
}

fn ok<T>(value: &T) -> (StatusCode, String)
where
    T: Encode<musli::mode::Text>,
{
    match musli::json::to_string(value) {
        Ok(json) => (StatusCode::OK, json),
        Err(error) => refuse(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

fn failed(error: ParamError) -> (StatusCode, String) {
    let status = match error {
        ParamError::NotFound(_) => StatusCode::NOT_FOUND,
        ParamError::Invalid(_) => StatusCode::BAD_REQUEST,
    };

    refuse(status, &error.to_string())
}

fn refuse(status: StatusCode, message: &str) -> (StatusCode, String) {
    let json = musli::json::to_string(&Refusal {
        error: message.to_owned(),
    })
    .unwrap_or_else(|_| String::from("{}"));

    (status, json)
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};

    use super::answer;
    use crate::config::Config;
    use crate::shared::Shared;

    fn desk(on: bool) -> Shared {
        let mut config = Config::default_desk();

        config.config.insert(
            api::ServerConfig::KEY,
            api::ServerConfig {
                http_api: on,
                ..Default::default()
            }
            .encode()
            .expect("stored server config"),
        );

        Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
            .expect("shared state")
    }

    fn get(shared: &Shared, rest: &str) -> (StatusCode, String) {
        answer(shared, &Method::GET, rest, None, b"")
    }

    #[test]
    fn every_route_answers_404_while_the_api_is_off() {
        let shared = desk(false);

        for (method, rest) in [
            (Method::GET, "entities"),
            (Method::GET, "entities/Ch 1"),
            (Method::GET, "params/Ch 1/gain"),
            (Method::PUT, "params/Ch 1/gain"),
            (Method::POST, "toggle/Ch 1/mute"),
        ] {
            let (status, json) = answer(&shared, &method, rest, None, br#"{"value":-6}"#);
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {rest}: {json}");
            assert!(json.contains("\"error\""), "{json}");
        }

        let (_, json) = get(&shared, "params/Ch 1/gain");
        assert!(!json.contains("dB"), "a parameter leaked while off: {json}");

        let state = shared.shared();
        let (status, _) = answer(&shared, &Method::POST, "toggle/Ch 1/mute", None, b"");
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(state.read_param("Ch 1/mute").unwrap().value, 0.0);
    }

    /// Absent is off: a desk whose server row never mentioned the API does not
    /// serve it.
    #[test]
    fn a_desk_that_never_said_is_off() {
        let shared = Shared::from_config(
            &Config::default_desk(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();

        assert_eq!(get(&shared, "entities").0, StatusCode::NOT_FOUND);
    }

    #[test]
    fn the_entities_are_listed_and_narrowed() {
        let shared = desk(true);

        let (status, json) = get(&shared, "entities");
        assert_eq!(status, StatusCode::OK, "{json}");
        assert!(json.contains("\"name\":\"Ch 1\""), "{json}");
        assert!(json.contains("\"kind\":\"routing\""), "{json}");

        let (status, json) = answer(&shared, &Method::GET, "entities", Some("kind=bus"), b"");
        assert_eq!(status, StatusCode::OK, "{json}");
        assert!(json.contains("\"kind\":\"bus\""), "{json}");
        assert!(!json.contains("\"kind\":\"input\""), "{json}");

        let (status, json) = answer(&shared, &Method::GET, "entities", Some("kind=nope"), b"");
        assert_eq!(status, StatusCode::BAD_REQUEST, "{json}");

        let (status, json) = get(&shared, "entities/Ch 1");
        assert_eq!(status, StatusCode::OK, "{json}");
        assert!(json.contains("\"name\":\"Ch 1\""), "{json}");
        assert!(!json.contains("\"name\":\"Ch 2\""), "{json}");

        let (status, json) = get(&shared, "entities/Ch 9");
        assert_eq!(status, StatusCode::NOT_FOUND, "{json}");
    }

    #[test]
    fn a_parameter_is_read_set_and_toggled() {
        let shared = desk(true);

        let (status, json) = get(&shared, "params/Ch 1/gain");
        assert_eq!(status, StatusCode::OK, "{json}");
        assert!(json.contains("\"text\":\"+0.0 dB\""), "{json}");

        for body in [&br#"{"value":-6}"#[..], br#"{"value":"-6 dB"}"#, b"-6"] {
            let (status, json) = answer(&shared, &Method::PUT, "params/Ch 1/gain", None, body);
            assert_eq!(status, StatusCode::OK, "{json}");
            assert!(json.contains("\"text\":\"-6.0 dB\""), "{json}");
        }

        let address = shared.shared().read_param("Ch 1/gain").unwrap().address;

        assert_eq!(
            get(&shared, "params/Ch 1/gain").1,
            format!(
                r#"{{"address":"{address}","name":"gain","kind":"number","value":-6.0,"min":-144.0,"max":12.0,"unit":"dB","text":"-6.0 dB"}}"#
            ),
            "the manual shows a parameter in this shape"
        );

        let (status, json) = answer(
            &shared,
            &Method::PUT,
            "params/Ch 1/mute",
            None,
            br#"{"value":true}"#,
        );
        assert_eq!(status, StatusCode::OK, "{json}");
        assert!(json.contains("\"text\":\"on\""), "{json}");

        let (status, json) = answer(&shared, &Method::POST, "toggle/Ch 1/mute", None, b"");
        assert_eq!(status, StatusCode::OK, "{json}");
        assert!(json.contains("\"text\":\"off\""), "{json}");

        let (status, json) = answer(
            &shared,
            &Method::PUT,
            "params/Ch 1/gain",
            None,
            br#"{"value":40}"#,
        );
        assert_eq!(status, StatusCode::BAD_REQUEST, "{json}");
        assert!(json.contains("\"error\""), "{json}");

        let (status, json) = answer(&shared, &Method::POST, "toggle/Ch 1/gain", None, b"");
        assert_eq!(status, StatusCode::BAD_REQUEST, "{json}");

        let (status, json) = get(&shared, "params/Ch 1/nonesuch");
        assert_eq!(status, StatusCode::NOT_FOUND, "{json}");

        let (status, json) = answer(&shared, &Method::DELETE, "params/Ch 1/gain", None, b"");
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{json}");

        let (status, json) = get(&shared, "nonesuch");
        assert_eq!(status, StatusCode::NOT_FOUND, "{json}");
    }

    /// The canonical address a listing prints is accepted back as it is.
    #[test]
    fn a_listed_address_is_taken_back() {
        let shared = desk(true);
        let address = shared.shared().read_param("Ch 2/solo").unwrap().address;

        let (status, json) = answer(
            &shared,
            &Method::POST,
            &format!("toggle/{address}"),
            None,
            b"",
        );
        assert_eq!(status, StatusCode::OK, "{json}");
        assert!(
            json.contains(&format!("\"address\":\"{address}\"")),
            "{json}"
        );
        assert!(json.contains("\"value\":1"), "{json}");
    }
}
