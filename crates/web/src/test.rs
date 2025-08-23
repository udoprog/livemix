use wasm_bindgen::prelude::*;

#[wasm_bindgen]
unsafe extern "C" {
    // Notify that the given state is reached.
    #[wasm_bindgen(js_namespace = window)]
    pub(crate) fn notify(s: &str);
}
