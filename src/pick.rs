//! Asking for a file: the profile picture, or a deck list or spreadsheet to
//! import.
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

/// Asks for a deck list or spreadsheet file (.csv, .txt); `done` gets its
/// name and bytes.
#[cfg(target_arch = "wasm32")]
pub fn deck_file(done: impl FnOnce(String, Vec<u8>) + 'static) {
    use eframe::wasm_bindgen::{closure::Closure, JsCast};
    use eframe::web_sys;
    let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
    let Some(input) = document.create_element("input").ok().and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
    else {
        return;
    };
    input.set_type("file");
    input.set_accept(".csv,.tsv,.txt,.dec,text/csv,text/plain,text/tab-separated-values");
    let chosen = input.clone();
    let on_change = Closure::once_into_js(move || {
        let Some(file) = chosen.files().and_then(|list| list.get(0)) else { return };
        let name = file.name();
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(buffer) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                done(name, js_sys::Uint8Array::new(&buffer).to_vec());
            }
        });
    });
    input.set_onchange(Some(on_change.unchecked_ref()));
    input.click();
}

/// Asks for a deck list or spreadsheet file (.csv, .txt); `done` gets its
/// name and bytes.
#[cfg(not(target_arch = "wasm32"))]
pub fn deck_file(done: impl FnOnce(String, Vec<u8>) + 'static) {
    let file = rfd::FileDialog::new().add_filter("Deck list or spreadsheet", &["csv", "tsv", "txt", "dec"]).pick_file();
    if let Some(p) = file {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Ok(bytes) = std::fs::read(&p) {
            done(name, bytes);
        }
    }
}

/// A file's bytes as text: UTF-8, else Latin-1 (near enough to Excel's "CSV" on
/// Windows), without a byte-order mark.
pub fn file_text(bytes: &[u8]) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t.to_string(),
        // Latin-1 for most; the 0x80–0x9F block is close enough (quotes and
        // dashes become their Latin-1 control codes, never in a card name).
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    };
    text.trim_start_matches('\u{feff}').to_string()
}
