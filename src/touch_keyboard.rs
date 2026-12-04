//! Brings up the on-screen keyboard on iPhones and iPads.
//!
//! egui types into a hidden `<input>` that eframe adds to the page (its
//! "text agent"), and focuses it on the frame AFTER a text field is tapped.
//! iOS Safari only opens the keyboard when focus happens inside the tap's own
//! event handler, so with eframe 0.29 alone the keyboard never appears there
//! (Android doesn't mind). So: every text field reports where it was drawn
//! (`note`), and a touch listener that runs before eframe's focuses the hidden
//! input itself when a tap ends on one. eframe then finds it already focused
//! and carries on as usual.
//!
//! Every text field (TextEdit, DragValue) must pass its response to `note`.

use eframe::egui;

#[cfg(target_arch = "wasm32")]
mod imp {
    use eframe::egui;
    use eframe::wasm_bindgen::{closure::Closure, JsCast};
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fields {
        /// This frame's text fields, in egui points.
        drawing: Vec<egui::Rect>,
        /// The last finished frame's, which a tap is checked against.
        shown: Vec<egui::Rect>,
        zoom: f32,
    }

    thread_local! {
        static FIELDS: RefCell<Fields> = RefCell::new(Fields { zoom: 1.0, ..Default::default() });
    }

    pub fn note(rect: egui::Rect) {
        FIELDS.with(|f| f.borrow_mut().drawing.push(rect));
    }

    pub fn new_frame(ctx: &egui::Context) {
        FIELDS.with(|f| {
            let mut f = f.borrow_mut();
            f.shown = std::mem::take(&mut f.drawing);
            f.zoom = ctx.zoom_factor();
        });
    }

    /// Whether a tap at this page position (CSS pixels) is on a text field.
    fn on_field(x: f32, y: f32) -> bool {
        let Some(canvas) = eframe::web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("the_canvas_id"))
        else {
            return false;
        };
        let r = canvas.get_bounding_client_rect();
        FIELDS.with(|f| {
            let f = f.borrow();
            let pos = egui::pos2((x - r.left() as f32) / f.zoom, (y - r.top() as f32) / f.zoom);
            f.shown.iter().any(|rect| rect.contains(pos))
        })
    }

    /// Listens for taps ending, ahead of eframe (capture phase on the window).
    pub fn install() {
        let Some(window) = eframe::web_sys::window() else { return };
        let on_touchend = Closure::<dyn FnMut(eframe::web_sys::TouchEvent)>::new(|e: eframe::web_sys::TouchEvent| {
            let Some(t) = e.changed_touches().get(0) else { return };
            if !on_field(t.client_x() as f32, t.client_y() as f32) {
                return;
            }
            // eframe's hidden input: the only <input> straight under <body>.
            let agent = eframe::web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.query_selector("body > input").ok().flatten())
                .and_then(|el| el.dyn_into::<eframe::web_sys::HtmlElement>().ok());
            if let Some(input) = agent {
                let _ = input.focus();
            }
        });
        let options = eframe::web_sys::AddEventListenerOptions::new();
        options.set_capture(true);
        let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
            "touchend",
            on_touchend.as_ref().unchecked_ref(),
            &options,
        );
        on_touchend.forget(); // for the life of the page
    }
}

/// Records a text field's place; returns the response for chaining.
/// A field with something else on top of it (an open drop-down's list) isn't
/// recorded: a tap on that list mustn't bring up the keyboard for the field
/// underneath (James, 2026-12-04: the keyboard "interfering with the
/// selection" of a theme on the commander screen).
pub fn note(response: egui::Response) -> egui::Response {
    #[cfg(target_arch = "wasm32")]
    if !covered(&response) {
        imp::note(response.rect);
    }
    response
}

/// Whether another layer (a popup, a window) lies over the field's middle.
#[cfg(target_arch = "wasm32")]
fn covered(response: &egui::Response) -> bool {
    response.ctx.layer_id_at(response.rect.center()).is_some_and(|top| top != response.layer_id)
}

/// Call at the start of every frame.
pub fn new_frame(_ctx: &egui::Context) {
    #[cfg(target_arch = "wasm32")]
    imp::new_frame(_ctx);
}

/// Call once, when the app starts.
pub fn install() {
    #[cfg(target_arch = "wasm32")]
    imp::install();
}
