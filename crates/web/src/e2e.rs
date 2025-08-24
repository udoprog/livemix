use wasm_bindgen::prelude::*;

#[wasm_bindgen]
unsafe extern "C" {
    // Notify that the given state is reached.
    #[wasm_bindgen(js_namespace = e2e)]
    pub(crate) fn set_page(s: &str);

    // Notify that the given response has been received.
    //
    // This will only trigger one listener that is queued up.
    #[wasm_bindgen(js_namespace = e2e)]
    pub(crate) fn set_response(s: &str);
}
