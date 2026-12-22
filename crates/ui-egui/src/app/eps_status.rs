//! The status line about an EPS that was just placed: its artwork is converted after the placement, so how it is drawn
//! is known a moment later.

use crate::DesignApp;
use crate::i18n::tr;

impl DesignApp {
    /// Says how the EPS placed last is drawn, once that is known. The canvas repaints when it is
    /// (`designcraft_render::images::set_waker`), which brings the frame that asks here.
    pub(super) fn tell_placed_eps(&mut self) {
        let Some(placed) = designcraft_engine::cmd::take_placed_eps(&mut self.session) else { return };
        let lang = &self.ui.language;
        let text = match (&placed.reason, placed.warnings) {
            (Some(reason), _) => {
                let words = if placed.placeholder { "Placed {name} (placeholder only: {reason})" } else { "Placed {name} (preview only: {reason})" };
                tr(lang, words).replace("{reason}", tr(lang, reason))
            }
            (None, 0) => tr(lang, "Placed {name} (vector artwork)").to_owned(),
            (None, 1) => tr(lang, "Placed {name} (vector artwork, 1 warning)").to_owned(),
            (None, n) => tr(lang, "Placed {name} (vector artwork, {n} warnings)").replace("{n}", &n.to_string()),
        };
        self.status(text.replace("{name}", &placed.name));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::time::{Duration, Instant};

    use designcraft_engine::Session;
    use serde_json::json;

    use super::*;

    #[test]
    fn the_status_line_says_how_a_placed_eps_is_drawn_once_that_is_known() {
        let eps = |body: &str| {
            let file = format!("%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 60 30\n%%EndComments\n{body}\n%%EOF\n");
            json!({"base64": designcraft_engine::cmd::base64_encode(file.as_bytes()), "name": "a.eps"})
        };
        for (body, says) in [("0 0 moveto 60 30 lineto stroke", "(vector artwork)"), ("1 0 idiv", "(placeholder only: ")] {
            let mut app = DesignApp::new_for_panel_tests(Session::new(), Default::default());
            app.run("file.new", json!({})).unwrap();
            app.run("file.place", eps(body)).unwrap();
            let started = Instant::now();
            while !app.ui.status.contains(says) {
                assert!(started.elapsed() < Duration::from_secs(60), "{body}: {}", app.ui.status);
                std::thread::sleep(Duration::from_millis(5));
                app.tell_placed_eps();
            }
            assert!(app.ui.status.starts_with("Placed a.eps"), "{}", app.ui.status);
        }
    }
}
