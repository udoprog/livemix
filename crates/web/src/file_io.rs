//! **Text files in and out of the browser**: handing one to the browser to
//! save, and reading back one somebody picked.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{Blob, BlobPropertyBag, File, FileReader, HtmlAnchorElement, Url};
use yew::Callback;

/// How long the page holds on to a download's contents after asking the
/// browser to save them. Letting go at once can cancel the save in some
/// browsers, and nothing reads them again after this.
const RELEASE_AFTER_MS: i32 = 60_000;

/// **Offer `text` to the browser as a file called `name`**, the way a link to
/// a file with that name would.
pub(crate) fn download_text(name: &str, media_type: &str, text: &str) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("no document"))?;
    let body = document
        .body()
        .ok_or_else(|| JsValue::from_str("no body"))?;

    let options = BlobPropertyBag::new();
    options.set_type(media_type);

    let parts = js_sys::Array::of1(&JsValue::from_str(text));
    let blob = Blob::new_with_str_sequence_and_options(&parts, &options)?;
    let url = Url::create_object_url_with_blob(&blob)?;

    let anchor = document
        .create_element("a")?
        .dyn_into::<HtmlAnchorElement>()?;
    anchor.set_href(&url);
    anchor.set_download(name);
    anchor.set_hidden(true);

    body.append_child(&anchor)?;
    anchor.click();
    anchor.remove();

    let release = Closure::once_into_js(move || {
        _ = Url::revoke_object_url(&url);
    });

    window.set_timeout_with_callback_and_timeout_and_arguments_0(
        release.unchecked_ref(),
        RELEASE_AFTER_MS,
    )?;

    Ok(())
}

/// **Read `file` as text**, answering `done` with what it holds, or with
/// `None` where the browser could not read it.
pub(crate) fn read_text(file: &File, done: Callback<Option<String>>) {
    let reader = match FileReader::new() {
        Ok(reader) => reader,
        Err(_) => {
            done.emit(None);
            return;
        }
    };

    let watching = reader.clone();
    let answered = done.clone();

    let onloadend = Closure::once_into_js(move || {
        let text = watching.result().ok().and_then(|result| result.as_string());
        answered.emit(text);
    });

    reader.set_onloadend(Some(onloadend.unchecked_ref()));

    if reader.read_as_text(file).is_err() {
        reader.set_onloadend(None);
        done.emit(None);
    }
}

/// A file's name without what follows its last dot, which is what a thing
/// made from the file is called when the file itself says nothing.
pub(crate) fn file_stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

/// A name that can stand as a file's name, with the characters file systems
/// refuse replaced.
pub(crate) fn file_name(name: &str) -> String {
    let name = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect::<String>();

    name.trim_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::{file_name, file_stem};

    #[test]
    fn a_stem_drops_only_the_last_extension() {
        assert_eq!(file_stem("Second set.json"), "Second set");
        assert_eq!(file_stem("v1.2 mix.json"), "v1.2 mix");
        assert_eq!(file_stem("plain"), "plain");
        assert_eq!(file_stem(".json"), ".json");
    }

    #[test]
    fn a_file_name_has_nothing_a_file_system_refuses() {
        assert_eq!(file_name(" Live: A/B? "), "Live_ A_B_");
        assert_eq!(file_name("..."), "");
        assert_eq!(file_name("Set\u{7}"), "Set_");
    }
}
