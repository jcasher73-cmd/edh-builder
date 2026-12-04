//! Asking for a picture file: the profile picture.
//!
//! In a browser, a hidden `<input type="file">` is made and clicked, which
//! opens the phone's photo picker or the computer's file dialog. The click
//! happens on the frame after the user's own click, which browsers still
//! count as the user's doing (it is within their "user activation" window).
//! On the desktop, the system's file dialog.
//!
//! Nothing happens if the user cancels.

/// Asks for a picture; `done` gets the chosen file's bytes.
#[cfg(target_arch = "wasm32")]
pub fn image(done: impl FnOnce(Vec<u8>) + 'static) {
    use eframe::wasm_bindgen::{closure::Closure, JsCast};
    use eframe::web_sys;
    let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(input) = document.create_element("input").ok().and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
    else {
        return;
    };
    input.set_type("file");
    input.set_accept("image/png,image/jpeg");
    let chosen = input.clone();
    let on_change = Closure::once_into_js(move || {
        let Some(file) = chosen.files().and_then(|list| list.get(0)) else { return };
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(buffer) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                done(js_sys::Uint8Array::new(&buffer).to_vec());
            }
        });
    });
    input.set_onchange(Some(on_change.unchecked_ref()));
    input.click();
}

/// Asks for a picture; `done` gets the chosen file's bytes.
#[cfg(not(target_arch = "wasm32"))]
pub fn image(done: impl FnOnce(Vec<u8>) + 'static) {
    let file = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg"]).pick_file();
    if let Some(bytes) = file.and_then(|p| std::fs::read(p).ok()) {
        done(bytes);
    }
}
