//! Print › Setup… on Windows: what is said before the driver's own dialog opens.

use craft_ui_panels::dialog::Dialog as FrameworkDialog;
use craft_ui_panels::sections::{DialogRole, FooterButton};
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::Text;
use serde_json::json;

use crate::dialogs::Dialog;
use crate::i18n::tr;

/// The draft's field while the notice shows.
const SHOWN: &str = "_setupNotice";

const NOTICE: &str = "Set what you can here in the Print dialog. The same setting made differently in the printer's own dialog can conflict with it.";

/// Shows the notice from the next [`answer`] on.
pub(super) fn ask(d: &mut Dialog) {
    d.fields.insert(SHOWN.into(), json!(true));
}

/// Shows the notice the draft waits on, over its dialog. Returns whether the driver's dialog is to open: OK was chosen in this
/// call. Escape closes the notice and opens nothing.
pub(super) fn answer(lang: &str, ctx: &egui::Context, d: &mut Dialog) -> bool {
    if !d.fields.contains_key(SHOWN) {
        return false;
    }
    let id = egui::Id::unique("designcraft_print_setup_notice");
    let shown = egui::Area::new(id).order(egui::Order::Foreground).show(ctx, |ui| {
        FrameworkDialog::new(tr(lang, "Printer Setup").to_owned())
            .opened(Bind::given(true))
            .buttons([FooterButton::new(tr(lang, "OK").to_owned(), DialogRole::Accept)])
            .show(ui, |ui, _| {
                Text::new(tr(lang, NOTICE).to_owned()).sizing(Sizing::FillWidth).show(ui);
            })
            .output
    });
    let (accepted, closed) = (shown.inner.picked == Some(0), shown.inner.closed.is_some());
    if accepted || closed {
        d.fields.remove(SHOWN);
        ctx.request_repaint();
    }
    accepted
}
