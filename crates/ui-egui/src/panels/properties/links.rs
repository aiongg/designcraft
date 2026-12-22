use super::{DesignApp, FIELD_H, Tokens, Value, block, divider, json, sel_info, sub, units};
use crate::app::file_dialogs::Bound;

mod clip;
mod columns;
mod info;
mod navigate;
mod rows;
mod state;
mod table;
#[cfg(test)]
mod tests;
pub(crate) use clip::copy_info;
pub(crate) use info::lead_link;
pub(crate) use state::show_placement;
pub use state::{LinkKey, LinksViews, RowSize};

/// Whether a Links action button was activated.
struct LinkButton {
    clicked: bool,
}

/// A Links action: `(kind, id, action)` names its target (an asset, a story, the document) and what it does.
type LinkAction<'a> = (&'a str, u64, &'a str);

/// A Links action button labelled `label` (translated here), tipped `tip` (translated by the caller) when given.
fn link_button(app: &DesignApp, ui: &mut egui::Ui, key: LinkAction<'_>, label: &str, tip: Option<&str>, enabled: bool) -> LinkButton {
    let (kind, target, action) = key;
    // Keep document and actual asset/story identity explicit, independent of translated labels.
    let uid = app.session.active().map(|st| st.uid);
    let id = ui.make_persistent_id(("links_action", uid, (kind, target), action));
    let label = crate::i18n::tr(&app.ui.language, label);
    use craft_ui_widgets::contract::{Props as _, Show as _};
    let mut button = craft_ui_widgets::buttons::Button::new(label.to_owned()).id(id).enabled(enabled);
    if let Some(tip) = tip {
        button = button.tooltip(tip.to_owned());
    }
    let out = button.show(ui);
    // SDK activation is authoritative: egui's extra click rule need not match it.
    LinkButton { clicked: out.clicked() }
}

/// Links: status (missing / modified / embedded), page and effective resolution of every placed
/// graphic and linked text file; Relink, Go To Link, Update Link, Embed Link for the chosen row.
pub fn links_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
    // The installed runtime owns Escape and exposes it as an untaken window Cancel, so
    // egui's raw key_pressed no longer sees it. Give only our existing confirmation that
    // real event; never invent a key, bypass a popup, or confirm/replace the story here.
    if app.ui.dialog.as_ref().is_some_and(|d| d.id == "updateLink") && !egui::Popup::is_any_open(ui.ctx()) {
        use craft_ui_widgets::runtime::keys::{Intent, with_window_intents};
        if with_window_intents(ui.ctx(), crate::i18n::is_rtl(&app.ui.language), |keys| keys.take(Intent::Cancel)) {
            crate::dialogs::cancel(app);
        }
    }
    // The panel scrolls itself, so its height is known here: inside a scrolling body no height bounds it.
    let room = info::panel_room(ui);
    use craft_ui_widgets::contract::{Props as _, ShowContainer as _};
    craft_ui_widgets::layout_components::Stack::new()
        .id_salt("links_panel_body")
        .fill_width()
        .scroll(craft_ui_widgets::contract::Scroll::vertical())
        .show(ui, |ui, _| table::links_body(app, ui, room));
}

/// The placed graphics and linked text files the Links panel lists, and whether their statuses could not be checked;
/// `None` without a document.
fn link_rows(app: &mut DesignApp, ui: &egui::Ui) -> Option<(std::sync::Arc<Vec<Value>>, bool)> {
    let details = info::details_wanted(app);
    let st = app.session.active()?;
    // Whether a linked file is still there and unchanged is asked of the file system, and a
    // network path may take an operating-system timeout to answer: native builds list the links
    // from the document and take their statuses from a check on a background worker.
    #[cfg(not(target_arch = "wasm32"))]
    let refresh = {
        let doc = std::sync::Arc::clone(&st.doc);
        let snapshot = crate::links_worker::Snapshot {
            key: crate::links_worker::Key::new(st.uid, &doc, st.path.as_deref()),
            doc: std::sync::Arc::clone(&doc),
            cache: std::sync::Arc::clone(&app.session.cache),
            document: st.path.as_ref().map(std::path::PathBuf::from),
            details,
        };
        let refresh = app.links_worker.rows(ui.ctx(), snapshot);
        // A file the check read and found unchanged isn't read again, in this session or the next.
        if !refresh.verified.is_empty() {
            designcraft_engine::cmd::remember_link_files(&mut app.session, &doc, &refresh.verified);
        }
        refresh
    };
    #[cfg(not(target_arch = "wasm32"))]
    let rows = std::sync::Arc::clone(&refresh.values);
    // Web builds have no filesystem to wait for: the list is refreshed at most twice a second.
    #[cfg(target_arch = "wasm32")]
    let rows = {
        let key = egui::Id::unique("links_panel");
        let now = ui.input(|i| i.time);
        let rev = (st.uid, st.revision, details);
        let cached: Option<(f64, (u64, u64, bool), Vec<Value>)> = ui.data(|d| d.get_temp(key));
        match cached {
            Some((at, r, rows)) if r == rev && now - at < 0.5 => rows,
            _ => {
                let rows =
                    app.session.execute("links.list", &json!({"details": details})).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
                ui.data_mut(|d| d.insert_temp(key, (now, rev, rows.clone())));
                rows
            }
        }
    };
    #[cfg(target_arch = "wasm32")]
    let rows = std::sync::Arc::new(rows);
    #[cfg(not(target_arch = "wasm32"))]
    let unavailable = refresh.unavailable;
    #[cfg(target_arch = "wasm32")]
    let unavailable = false;
    Some((rows, unavailable))
}

/// The Links actions under the list: Relink…, Go To, Update and Embed (or Unlink, Unembed…) for the lead row, then
/// Relink to Folder….
fn link_actions(app: &mut DesignApp, ui: &mut egui::Ui, rows: &[Value], lead: Option<&rows::Row>) {
    // The graphic or the linked story the row stands for: a placement's actions are its graphic's.
    let chosen = lead.and_then(|row| match row.key {
        LinkKey::Story(story) => Some(story.0),
        LinkKey::Asset(_) | LinkKey::Item(_) => row.asset.map(|asset| asset.0),
    });
    ui.horizontal_wrapped(|ui| {
        let (Some(aid), Some(key)) = (chosen, lead.map(|row| row.key)) else {
            note(ui, crate::i18n::tr(&app.ui.language, "Choose a link."));
            return;
        };
        // A linked text file is addressed by its story.
        let is_text = matches!(key, LinkKey::Story(_));
        let kind = if is_text { "story" } else { "asset" };
        let target = if is_text { json!({"story": aid}) } else { json!({"asset": aid}) };
        // A browser hands over the chosen files' bytes, not paths: they arrive through the inbox.
        let browser = app.services.open_async.is_some();
        if link_button(app, ui, (kind, aid, "relink"), "Relink…", None, true).clicked {
            if browser {
                // A linked text story is read from its path, which a browser doesn't give: say so rather than ignore
                // the click.
                if is_text {
                    app.status(crate::i18n::tr(&app.ui.language, "A linked text file can't be relinked in the browser"));
                } else {
                    app.request_files(&format!("relink:{aid}"));
                }
            } else {
                relink_link(app, aid, is_text);
            }
        }
        if link_button(app, ui, (kind, aid, "go_to"), "Go To", None, true).clicked {
            navigate::go_to_link(app, key);
        }
        let row = rows.iter().find(|r| r["asset"].as_u64() == Some(aid));
        let status = row.and_then(|r| r["status"].as_str()).unwrap_or("");
        let edited = rows.iter().any(|r| r["story"].as_u64() == Some(aid) && r["edited"].as_bool() == Some(true));
        let edited_tip = crate::i18n::tr(&app.ui.language, "This story was edited in the layout: you'll be asked before those edits are replaced");
        // A graphic is updated only when its file changed; a linked story can always be imported again.
        let update = link_button(app, ui, (kind, aid, "update"), "Update", edited.then_some(edited_tip), is_text || status == "modified");
        if update.clicked {
            update_links(app, target.clone());
        }
        if is_text {
            if link_button(app, ui, ("story", aid, "unlink"), "Unlink", None, true).clicked {
                let _ = app.run("links.embed", target.clone());
            }
        } else if status == "embedded" {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let tip = crate::i18n::tr(&app.ui.language, "Keep the graphic in a file and link to it");
                if link_button(app, ui, ("asset", aid, "unembed"), "Unembed\u{2026}", Some(tip), true).clicked {
                    app.unembed_link(aid);
                }
            }
        } else {
            let tip = crate::i18n::tr(&app.ui.language, "Copy the file into the document");
            let embed = link_button(app, ui, ("asset", aid, "embed"), "Embed", Some(tip), !matches!(status, "missing" | "modified"));
            if embed.clicked
                && let Err(e) = app.run("links.embed", target.clone())
            {
                app.status_error("Embed", e);
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        // The folder holding the moved graphics: missing links are looked up there by name. In a browser, which hands
        // over files rather than paths, the folder's files are chosen instead.
        let browser = app.services.open_async.is_some();
        // A linked story's id is not an asset id: only a graphic row picks the starting folder.
        let chosen_graphic = chosen.filter(|aid| rows.iter().any(|r| r["asset"].as_u64() == Some(*aid)));
        let tip = crate::i18n::tr(&app.ui.language, "Choose the folder holding the moved graphics");
        if link_button(app, ui, ("document", 0, "relink_folder"), "Relink to Folder…", Some(tip), true).clicked {
            if browser {
                app.request_files("relinkFiles");
            } else if let Err(e) = relink_to_folder(app, chosen_graphic) {
                app.status_error("Relink", e);
            }
        }
        // Every graphic whose file changed, and every linked text file that did, in one undo step. The panel offers it
        // only when something changed, so it never replaces content the user hasn't seen flagged.
        let any_modified = rows.iter().any(|r| r["status"] == "modified");
        let tip = crate::i18n::tr(&app.ui.language, "Reload every link whose file has changed");
        if link_button(app, ui, ("document", 0, "update_all"), "Update All", Some(tip), any_modified).clicked {
            update_links(app, json!({}));
        }
        link_options(app, ui, rows, chosen);
    });
}

/// What a Link Options row asked for.
enum LinkOption {
    /// Relink File Extension… for the graphic.
    Extension(u64),
    FindMissing,
    /// Unlink the graphic: its id, whether to ask first (its file is missing and it is not auto-embedded) and its name.
    Unlink(u64, bool, String),
    /// Search for Missing Links in the Chosen Folder, turned on or off.
    SearchFolder(bool),
}

/// The Link Options menu button at the end of the Relink to Folder… row, and its menu: Relink File
/// Extension…, Find Missing Links…, Unlink, and the check item Search for Missing Links in the
/// Chosen Folder, which Relink… and Relink to Folder… follow. The menu gives the focus back to its
/// button when it closes.
fn link_options(app: &mut DesignApp, ui: &mut egui::Ui, rows: &[Value], chosen: Option<u64>) {
    use craft_ui_widgets::buttons::IconButton;
    use craft_ui_widgets::contract::{PopupKind, Props as _, Show as _, ShowContainer as _, Trigger};
    use craft_ui_widgets::display::Divider;
    use craft_ui_widgets::menu::{Menu, MenuItem};
    use craft_ui_widgets::primitives::IconSpec;
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    // A graphic's row; a linked text file's row has a story instead.
    let graphic = chosen.and_then(|aid| rows.iter().find(|r| r["asset"].as_u64() == Some(aid)));
    // An auto-embedded graphic keeps its full bytes even when its file is missing, so it unlinks without asking.
    let graphic = graphic.map(|r| {
        let ask = r["status"] == "missing" && r["autoEmbedded"] != true;
        (r["asset"].as_u64().unwrap_or_default(), r["status"].as_str().unwrap_or_default(), r["name"].as_str().unwrap_or_default(), ask)
    });
    // A browser hands over files, not paths: nothing can be looked up by name there.
    let browser = app.services.open_async.is_some() || cfg!(target_arch = "wasm32");
    let any_missing = rows.iter().any(|r| r["asset"].is_u64() && r["status"] == "missing" && r["autoEmbedded"] != true);
    let search_folder = app.ui.relink_search_folder;
    let label = tr("Link Options");
    let uid = app.session.active().map(|st| st.uid);
    let opener = IconButton::new(IconSpec::svg(crate::icons::id("menu")))
        .id_salt(("links_options", uid))
        .size(craft_theme::ControlSize::Sm)
        .label(label.clone())
        .tooltip(label.clone())
        .popup(PopupKind::Menu)
        .show(ui);
    let shown = Menu::new(label).id_salt(("links_options_menu", uid)).opened_by(&opener, Trigger::Click).show(ui, |ui, _| {
        let mut picked = None;
        let desktop_only = tr(crate::dialogs::relink_forms::NEEDS_DESKTOP);
        let mut extension = MenuItem::new(tr("Relink File Extension…")).id_salt("relink_extension").enabled(graphic.is_some() && !browser);
        let mut find = MenuItem::new(tr("Find Missing Links…")).id_salt("find_missing").enabled(any_missing && !browser);
        if browser {
            extension = extension.disabled_reason(desktop_only.clone());
            find = find.disabled_reason(desktop_only);
        }
        if extension.show(ui).ran
            && let Some((aid, _, _, _)) = graphic
        {
            picked = Some(LinkOption::Extension(aid));
        }
        if find.show(ui).ran {
            picked = Some(LinkOption::FindMissing);
        }
        // An embedded graphic has no link to drop, and a status still being checked can't yet tell whether to ask.
        let unlinkable = graphic.filter(|(_, status, _, _)| !matches!(*status, "embedded" | "checking"));
        if MenuItem::new(tr("Unlink")).id_salt("unlink").enabled(unlinkable.is_some()).show(ui).ran
            && let Some((aid, _, name, ask)) = unlinkable
        {
            picked = Some(LinkOption::Unlink(aid, ask, name.to_owned()));
        }
        Divider::horizontal().show(ui);
        // The browser relinks only the missing graphics, from files it is handed, and can't look
        // for the others: the setting would change nothing there.
        let mut search_item =
            MenuItem::new(tr("Search for Missing Links in the Chosen Folder")).id_salt("search_folder").check(search_folder).enabled(!browser);
        if browser {
            search_item = search_item.disabled_reason(tr(crate::dialogs::relink_forms::NEEDS_DESKTOP));
        }
        if search_item.show(ui).ran {
            picked = Some(LinkOption::SearchFolder(!search_folder));
        }
        picked
    });
    let result = match shown.inner.flatten() {
        None => return,
        Some(LinkOption::Extension(aid)) => app.run("links.relinkExtensionDialog", json!({"asset": aid})).map_err(|e| ("Relink File Extension", e)),
        Some(LinkOption::FindMissing) => app.run("links.findMissingDialog", json!({})).map_err(|e| ("Find Missing Links", e)),
        Some(LinkOption::Unlink(aid, true, name)) => {
            let uid = app.session.active().map_or(0, |st| st.uid);
            app.ui.dialog = Some(crate::dialogs::relink_forms::unlink_question(uid, aid, &name));
            Ok(Value::Null)
        }
        // Its error is already in the status line.
        Some(LinkOption::Unlink(aid, false, _)) => crate::dialogs::relink_forms::run_unlink(app, aid).or(Ok(Value::Null)),
        Some(LinkOption::SearchFolder(on)) => {
            app.run("links.searchChosenFolder", json!({"on": on})).map_err(|e| ("Search for Missing Links in the Chosen Folder", e))
        }
    };
    if let Err((feature, e)) = result {
        app.status_error(feature, e);
    }
}

/// Relink… on the desktop: asks for the new file of graphic `aid` (linked story `aid` when
/// `is_text`), starting where Preferences › File Handling › Default Relink Folder says. With Link
/// Options › Search for Missing Links in the Chosen Folder on, a graphic's relink also relinks the
/// other missing graphics found beside the new file (`findOthers`), and the status line says how
/// many.
pub(crate) fn relink_link(app: &mut DesignApp, aid: u64, is_text: bool) {
    let mut target = if is_text { json!({"story": aid}) } else { json!({"asset": aid}) };
    if !is_text && app.ui.relink_search_folder {
        target["findOthers"] = json!(true);
    }
    let start = app.relink_start_folder((!is_text).then_some(aid));
    let asked = app.ask_open_at("relink", Bound::Document, start, move |app, path| {
        app.remember_relink_pick(&path);
        if let Ok(r) = app.run("links.relink", crate::app::file_dialogs::with_path(&target, "path", path)) {
            crate::dialogs::relink_forms::relink_status(app, &r);
        }
        Ok(Value::Null)
    });
    if let Err(e) = asked {
        app.status_error("Relink", e);
    }
}

/// A small dim note ("Choose a link."), in the framework's faint text.
fn note(ui: &mut egui::Ui, text: &str) {
    use craft_ui_widgets::contract::Show as _;
    craft_ui_widgets::display::Text::new(text.to_owned()).shade(craft_ui_widgets::display::Shade::Faint).show(ui);
}

/// The proxy of a linked graphic, drawn to fit a square of `edge` points. `None` when the graphic has no proxy or it
/// can't be decoded; the answer is kept per proxy so a failed decode isn't retried every frame.
fn proxy_thumb(ctx: &egui::Context, uid: u64, doc: &designcraft_doc::Document, asset: u64, edge: f32) -> Option<egui::TextureHandle> {
    let proxy = doc.assets.get(&designcraft_doc::AssetId(asset))?.proxy.as_ref()?;
    let key = egui::Id::NULL.with(("links_thumb", uid, asset, proxy.data.key().0, edge.to_bits()));
    if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(key)) {
        return cached;
    }
    let tex = designcraft_render::images::decoded(&proxy.data, 0).and_then(|pm| {
        let (w, h) = (pm.width() as usize, pm.height() as usize);
        if w == 0 || h == 0 {
            return None;
        }
        // Nearest-neighbour reduction to the thumbnail's size at twice the density.
        let k = f64::from(2.0 * edge) / w.max(h) as f64;
        let (tw, th) = (((w as f64 * k) as usize).clamp(1, w), ((h as f64 * k) as usize).clamp(1, h));
        let src = pm.data_as_u8_slice();
        let mut px: Vec<u8> = Vec::with_capacity(tw * th * 4);
        for y in 0..th {
            for x in 0..tw {
                let i = ((y * h / th) * w + x * w / tw) * 4;
                let c = src.get(i..i + 4)?;
                px.extend_from_slice(c);
            }
        }
        Some(ctx.load_texture(format!("links-thumb-{asset}"), egui::ColorImage::from_rgba_premultiplied([tw, th], &px), egui::TextureOptions::LINEAR))
    });
    ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
    tex
}

impl DesignApp {
    /// Unembed Link: the graphic is linked to its original file when that still holds the same
    /// bytes, else to a copy written into a folder the user picks.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn unembed_link(&mut self, asset: u64) {
        if self.run("links.unembed", json!({"asset": asset})).is_ok() {
            return;
        }
        let asked = self.ask_folder("Choose a folder for the linked file", Bound::Document, move |app, dir| {
            app.run("links.unembed", json!({"asset": asset, "dir": dir})).inspect_err(|e| app.status_error("Unembed", e))
        });
        if let Err(e) = asked {
            self.status_error("Unembed", e);
        }
    }
}

/// Relink to Folder: asks for the folder holding the moved graphics, starting where a relink of
/// the chosen graphic `asset` would, and looks links up there by name: the missing ones while Link
/// Options › Search for Missing Links in the Chosen Folder is on, else every graphic.
pub(crate) fn relink_to_folder(app: &mut DesignApp, asset: Option<u64>) -> Result<Value, String> {
    let title = crate::i18n::tr(&app.ui.language, "Relink to Folder").to_string();
    let start = app.relink_start_folder(asset);
    app.ask_folder_at(&title, Bound::Document, start, |app, dir| {
        app.remember_relink_pick(&dir);
        let missing_only = app.ui.relink_search_folder;
        if let Ok(v) = app.run("links.relinkFolder", json!({"dir": dir, "missingOnly": missing_only})) {
            crate::dialogs::relink_forms::relink_folder_status(app, &v);
        }
        Ok(Value::Null)
    })
}

/// Update Link from the Links panel or the menu (`{asset}`, `{story}`, or `{}` for all): asks
/// first when a linked text story edited in the layout would lose those edits, as InDesign's
/// Links panel does. The `links.update` command itself doesn't ask (as in InDesign scripting).
pub fn update_links(app: &mut DesignApp, target: Value) {
    let edited = edited_linked_stories(app, &target);
    if edited.is_empty() {
        let _ = run_update_links(app, target);
    } else {
        let files = edited.join(", ");
        app.ui.dialog = Some(crate::dialogs::Dialog::new("updateLink", json!({"target": target, "files": files})));
    }
}

/// The names of the linked text files `links.update target` would read again over edits made
/// in the layout: stories edited here whose files changed too.
pub(crate) fn edited_linked_stories(app: &mut DesignApp, target: &Value) -> Vec<String> {
    let one = target.get("story").and_then(Value::as_u64);
    let all = one.is_none() && target.get("asset").is_none() && target.get("assets").is_none();
    let wanted = |r: &Value| (all || (one.is_some() && r["story"].as_u64() == one)) && r["edited"] == true;
    // Which linked stories were edited in the layout is in the document. Only when one was are
    // the files asked whether it changed too: `links.list` asks every linked file, on this
    // thread, and a share that doesn't answer would hold up every other update.
    let any_edited = app.session.active().is_some_and(|st| {
        let document = st.path.as_deref().map(std::path::Path::new);
        designcraft_engine::cmd::preview_document_links(&st.doc, &app.session.cache, document).iter().any(wanted)
    });
    if !any_edited {
        return Vec::new();
    }
    let rows = app.session.execute("links.list", &json!({})).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    rows.iter().filter(|r| wanted(r) && r["status"] == "modified").filter_map(|r| r["name"].as_str().map(str::to_owned)).collect()
}

/// Run `links.update`; its first warning goes to the status bar.
pub(crate) fn run_update_links(app: &mut DesignApp, target: Value) -> Result<Value, String> {
    let r = app.run("links.update", target)?;
    if let Some(w) = r["warnings"].as_array().and_then(|w| w.first()).and_then(Value::as_str) {
        app.status(w.to_string());
    }
    Ok(r)
}

pub fn info_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
    framework::info_panel(app, ui)
}

/// The Info panel's lines: the selection's position, size, fill and stroke, or the document's page, story and item
/// counts (none without a document).
fn info_lines(app: &mut DesignApp) -> Vec<String> {
    let u = units(app);
    match sel_info(app) {
        Some(i) => {
            let f = |v: f64| designcraft_geom::format_measure(v, u);
            vec![
                format!("X: {}   Y: {}", f(i.page_rect.x0), f(i.page_rect.y0)),
                format!("W: {}   H: {}", f(i.page_rect.width()), f(i.page_rect.height())),
                format!("{}: {}   {}: {}", crate::i18n::tr(&app.ui.language, "Fill"), i.fill, crate::i18n::tr(&app.ui.language, "Stroke"), i.stroke),
            ]
        }
        None => app
            .session
            .active()
            .map(|st| {
                format!(
                    "{} · {} · {}",
                    crate::i18n::count_label(&app.ui.language, "pages", st.doc.page_count()),
                    crate::i18n::count_label(&app.ui.language, "stories", st.doc.stories.len()),
                    crate::i18n::count_label(&app.ui.language, "items", st.doc.all_items().len())
                )
            })
            .into_iter()
            .collect(),
    }
}

/// The Info panel's last line: how long the canvas took to render.
fn render_line(app: &DesignApp) -> String {
    format!("{} {:.1} ms", crate::i18n::tr(&app.ui.language, "Render"), app.perf.render_ms)
}

// PREFLIGHT_ADAPTER_BEGIN
/// A result is a navigation target, never a row index or whichever item happens to be selected.
/// Keep the worker's last-known issues visible, but a held press cannot follow a new document
/// incarnation, revision, item, page, kind or message.
fn preflight_issue_button(app: &DesignApp, ui: &mut egui::Ui, issue: &designcraft_engine::cmd::preflight::Issue, page: Option<&str>) -> bool {
    let owner = app.session.active().map(|st| (st.uid, st.identity_epoch, st.revision));
    let id = ui.make_persistent_id(("preflight_issue", owner, issue.severity, issue.kind, &issue.message, issue.item, issue.page));
    let target_exists = app.session.active().is_some_and(|st| {
        issue.item.is_none_or(|id| st.doc.item(designcraft_doc::ItemId(id)).is_some()) && issue.page.is_none_or(|p| p < st.doc.page_count())
    });
    let sign = if issue.severity == "error" { "⛔" } else { "⚠" };
    let text = format!("{sign}  {}", issue.message);
    // Page and item context distinguish identical messages and expose the complete action name.
    let name = match (page, issue.item) {
        (Some(page), Some(item)) => format!("{text} · page {page} · item {item}"),
        (Some(page), None) => format!("{text} · page {page}"),
        (None, Some(item)) => format!("{text} · item {item}"),
        (None, None) => text,
    };
    use craft_behavior::Proposal;
    use craft_theme::ControlSize;
    use craft_ui_widgets::contract::{Props as _, Show as _};
    use craft_ui_widgets::display::{Elide, Shade, Text};
    use craft_ui_widgets::style::{TypeRole, Variant};
    // The row reads as the native one did: the sign at the panel's edge, the whole message wrapped beside it, and the
    // page on a line of its own under the message. The button covers the row and keeps the complete name as its
    // accessible name; its face paints nothing, for the sign and message laid over it (they take no input).
    const PAD_Y: f32 = 2.0;
    let width = ui.available_width();
    let mut mark = Text::new(sign).role(TypeRole::Label).enabled(target_exists);
    let mark_size = mark.measure_in(ui, Proposal::Ideal);
    let indent = mark_size.x + 4.0;
    let room = (width - indent).max(40.0);
    let mut message = Text::new(issue.message.clone()).role(TypeRole::Label).enabled(target_exists);
    let height = message.measure_in(ui, Proposal::Width(room)).y.max(mark_size.y);
    let row = block(ui, height + 2.0 * PAD_Y);
    let clicked = craft_ui_widgets::buttons::Button::new(name)
        .painted("")
        .id(id)
        .enabled(target_exists)
        .size(ControlSize::Sm)
        .variant(Variant::GHOST)
        .show_at(ui, row)
        .clicked();
    mark.show_at(ui, sub(row, 0.0, PAD_Y, mark_size.x, mark_size.y));
    message.show_at(ui, sub(row, indent, PAD_Y, room, height));
    if let Some(page) = page {
        let mut line = Text::new(format!("page {page}")).role(TypeRole::Caption).shade(Shade::Muted).elide(Elide::End);
        let line_h = line.measure_in(ui, Proposal::Ideal).y;
        let at = block(ui, line_h);
        line.show_at(ui, sub(at, indent, 0.0, room, line_h));
    }
    clicked
}
// PREFLIGHT_ADAPTER_END

pub fn preflight_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
    framework::preflight_panel(app, ui)
}

/// The Preflight panel's status: Checking, No errors, or the error and warning counts.
fn preflight_status(app: &DesignApp, checking: bool, issues: &[designcraft_engine::cmd::preflight::Issue], errors: usize) -> String {
    if checking {
        crate::i18n::tr(&app.ui.language, "Checking").to_string()
    } else if issues.is_empty() {
        crate::i18n::tr(&app.ui.language, "No errors").to_string()
    } else {
        format!(
            "{}, {}",
            crate::i18n::count_label(&app.ui.language, "errors", errors),
            crate::i18n::count_label(&app.ui.language, "warnings", issues.len() - errors)
        )
    }
}

/// The colour of the Preflight status dot: dim while checking, green without errors, red with them.
fn preflight_dot(t: &Tokens, checking: bool, errors: usize) -> egui::Color32 {
    if checking {
        t.text_dim
    } else if errors == 0 {
        t.good
    } else {
        t.bad
    }
}

/// Goes to a Preflight issue: selects its item and shows its page.
fn preflight_go_to(app: &mut DesignApp, issue: &designcraft_engine::cmd::preflight::Issue) {
    if let Some(id) = issue.item {
        let _ = app.run("selection.set", json!({"ids": [id]}));
    }
    if let Some(p) = issue.page {
        crate::canvas::go_to_page(app, p);
    }
}

/// The Info and Preflight panels on the craft UI framework: every control and label is a framework component.
mod framework {
    use super::{
        DesignApp, FIELD_H, Tokens, block, divider, info_lines, preflight_dot, preflight_go_to, preflight_issue_button, preflight_status,
        render_line, sub,
    };
    use craft_ui_widgets::contract::Show as _;
    use craft_ui_widgets::display::{Shade, Text};

    pub(super) fn info_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
        for line in info_lines(app) {
            Text::new(line).show(ui);
        }
        Text::new(render_line(app)).shade(Shade::Muted).show(ui);
    }

    pub(super) fn preflight_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
        let found = crate::preflight_worker::issues(app, ui.ctx());
        // The active document's first check hasn't ended.
        let checking = found.is_none() && app.session.active().is_some();
        let issues = found.unwrap_or_default();
        let errors = issues.iter().filter(|i| i.severity == "error").count();
        let b = block(ui, FIELD_H);
        // The status dot is drawing only; the status text after it is what is read out.
        let t = Tokens::get(ui.ctx());
        ui.painter().circle_filled(sub(b, 0.0, 6.0, 10.0, 10.0).center(), 4.5, preflight_dot(&t, checking, errors));
        Text::new(preflight_status(app, checking, &issues, errors)).show_at(ui, sub(b, 16.0, 0.0, (b.width() - 16.0).max(40.0), FIELD_H));
        divider(ui);
        for i in issues.iter() {
            let page = i.page.filter(|_| app.session.active().is_some()).map(|p| app.session.page_label(p));
            // The row shows the issue's page on its own line, under the message.
            if preflight_issue_button(app, ui, i, page.as_deref()) {
                preflight_go_to(app, i);
            }
        }
    }
}

// PREFLIGHT_TESTS_BEGIN
#[cfg(test)]
mod ui_preflight_navigation_tests {
    use super::*;
    use designcraft_doc::{Document, ItemId, Selection};
    use designcraft_engine::cmd::preflight::Issue;
    use egui::{Event, Key, Modifiers, PointerButton, vec2};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    use std::sync::Arc;

    type History = Vec<(String, Arc<Document>, Selection)>;
    struct QuietDoc {
        uid: u64,
        epoch: u64,
        document: Arc<Document>,
        saved: Arc<Document>,
        undo: History,
        redo: History,
        saved_revision: u64,
        history_limit: usize,
        dirty: bool,
        selection: Selection,
    }

    fn quiet(app: &DesignApp) -> Vec<QuietDoc> {
        let history = |entries: &[designcraft_engine::HistoryEntry]| -> History {
            entries.iter().map(|entry| (entry.label.clone(), entry.doc.clone(), entry.selection.clone())).collect()
        };
        app.session
            .documents()
            .iter()
            .map(|st| QuietDoc {
                uid: st.uid,
                epoch: st.identity_epoch,
                document: Arc::clone(&st.doc),
                saved: Arc::clone(&st.saved_doc),
                undo: history(&st.history.undo),
                redo: history(&st.history.redo),
                saved_revision: st.saved_revision,
                history_limit: st.history.limit,
                dirty: st.is_dirty(),
                selection: st.selection.clone(),
            })
            .collect()
    }

    fn assert_quiet(app: &DesignApp, before: &[QuietDoc], navigation_uid: Option<u64>) {
        let now = quiet(app);
        assert_eq!(now.len(), before.len());
        for (now, before) in now.iter().zip(before) {
            assert_eq!(
                (now.uid, now.epoch, now.saved_revision, now.history_limit, now.dirty),
                (before.uid, before.epoch, before.saved_revision, before.history_limit, before.dirty)
            );
            assert!(Arc::ptr_eq(&now.document, &before.document), "navigation preserves each document allocation");
            assert!(Arc::ptr_eq(&now.saved, &before.saved), "navigation preserves each saved allocation");
            assert_eq!(now.document.as_ref(), before.document.as_ref());
            assert_eq!(now.saved.as_ref(), before.saved.as_ref());
            assert_eq!(now.undo, before.undo);
            assert_eq!(now.redo, before.redo);
            if Some(now.uid) != navigation_uid {
                assert_eq!(now.selection, before.selection, "another document is not a navigation target");
            }
        }
    }

    fn fixture() -> (DesignApp, Vec<u64>) {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 3, "facingPages": false})).unwrap();
        let mut items = Vec::new();
        for page in 0..3 {
            let spread = app.session.active().unwrap().doc.page_loc(page).unwrap().0;
            let text = if page == 2 { String::new() } else { "Words that do not fit the frame. ".repeat(40) };
            let result = app.run("frame.create", json!({"spread": spread, "rect": [72, 72, 200, 100], "content": "text", "text": text})).unwrap();
            items.push(result["id"].as_u64().unwrap());
        }
        app.run("selection.set", json!({"ids": []})).unwrap();
        app.canvas_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0)));
        app.view_mut().unwrap().zoom = 1.0;
        (app, items)
    }

    fn issue(app: &mut DesignApp, ctx: &egui::Context, item: u64, kind: &str) -> Issue {
        // This official test path executes the REAL check_document inline once per state.
        // No injected issues, invented worker result or claim about background-thread completion.
        crate::preflight_worker::issues(app, ctx).unwrap().iter().find(|issue| issue.item == Some(item) && issue.kind == kind).unwrap().clone()
    }

    fn name(app: &DesignApp, issue: &Issue) -> String {
        let text = format!("{}  {}", if issue.severity == "error" { "⛔" } else { "⚠" }, issue.message);
        match (issue.page.map(|p| app.session.page_label(p)), issue.item) {
            (Some(page), Some(item)) => format!("{text} · page {page} · item {item}"),
            (Some(page), None) => format!("{text} · page {page}"),
            (None, Some(item)) => format!("{text} · item {item}"),
            (None, None) => text,
        }
    }

    fn harness(mut app: DesignApp) -> Harness<'static, DesignApp> {
        let ctx = egui::Context::default();
        app.install_framework(&ctx);
        let mut ready = false;
        let mut h = Harness::builder().with_context(ctx).with_size(vec2(640.0, 700.0)).build_ui_state(
            move |ui, app: &mut DesignApp| {
                if !ready {
                    crate::theme::install_fonts(ui.ctx(), &app.ui.language);
                    crate::theme::apply(ui.ctx(), &crate::theme::default_tokens());
                    ready = true;
                    return;
                }
                let _ =
                    craft_ui_widgets::runtime::inspect::record(ui, egui::Id::NULL.with("preflight_issue_test_region"), |ui| preflight_panel(app, ui));
            },
            app,
        );
        h.input_mut().max_texture_side = Some(8192);
        idle(&mut h, 3);
        h
    }

    fn frame(h: &mut Harness<'_, DesignApp>, event: Option<Event>) {
        let mut raw = std::mem::take(h.input_mut());
        if let Some(event) = event {
            raw.events.push(event);
        }
        let ctx = h.ctx.clone();
        h.state_mut().raw_input_hook(&ctx, &mut raw);
        *h.input_mut() = raw;
        h.step();
    }
    fn idle(h: &mut Harness<'_, DesignApp>, count: usize) {
        for _ in 0..count {
            frame(h, None);
        }
    }
    fn pointer(h: &mut Harness<'_, DesignApp>, pos: egui::Pos2, pressed: bool) {
        frame(h, Some(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }));
    }
    fn click(h: &mut Harness<'_, DesignApp>, label: &str) {
        let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, label).rect().center();
        frame(h, Some(Event::PointerMoved(pos)));
        pointer(h, pos, true);
        pointer(h, pos, false);
        idle(h, 3);
    }
    fn key_event(h: &mut Harness<'_, DesignApp>, key: Key, pressed: bool) {
        frame(h, Some(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }));
    }
    fn key(h: &mut Harness<'_, DesignApp>, key: Key) {
        key_event(h, key, true);
        key_event(h, key, false);
        idle(h, 3);
    }
    fn tab_to(h: &mut Harness<'_, DesignApp>, label: &str) {
        let count = h.query_all_by_role(egui::accesskit::Role::Button).count();
        for _ in 0..count + 1 {
            if h.get_by_role_and_label(egui::accesskit::Role::Button, label).is_focused() {
                return;
            }
            key(h, Key::Tab);
        }
        assert!(h.get_by_role_and_label(egui::accesskit::Role::Button, label).is_focused(), "natural Tab reaches the exact real issue row");
    }
    fn sdk_row(h: &Harness<'_, DesignApp>, label: &str) {
        let record = craft_ui_widgets::runtime::inspect::recorded(&h.ctx, egui::Id::NULL.with("preflight_issue_test_region")).unwrap();
        let matches: Vec<_> = record
            .elements
            .iter()
            .filter(|element| element.component == "Button" && element.facts.as_ref().and_then(|facts| facts.name.as_deref()) == Some(label))
            .collect();
        assert_eq!(matches.len(), 1, "the complete actual issue name resolves to one real SDK Button");
        assert!(!matches[0].facts.as_ref().unwrap().disabled);
        assert_eq!(h.get_all_by_role_and_label(egui::accesskit::Role::Button, label).count(), 1);
    }

    fn assert_navigation(h: &Harness<'_, DesignApp>, item: u64, page: usize, before: &[QuietDoc], journal_len: usize) {
        let app = h.state();
        let st = app.session.active().unwrap();
        assert_eq!(st.selection.items, vec![ItemId(item)]);
        assert_eq!(crate::canvas::current_page(app), Some(page));
        assert_eq!(app.session.journal.len(), journal_len + 1, "exactly one real selection command");
        assert_eq!(app.session.journal.last(), Some(&("selection.set".to_owned(), json!({"ids": [item]}))));
        assert_quiet(app, before, Some(st.uid));
    }

    #[test]
    fn ui_preflight_sdk_pointer_targets_duplicate_messages_on_distinct_pages_without_editing() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let a = issue(&mut app, &ctx, items[0], "overset");
        let b = issue(&mut app, &ctx, items[1], "overset");
        assert_eq!(a.message, b.message, "fixture exercises duplicate real messages");
        assert_eq!((a.page, b.page), (Some(0), Some(1)));
        let names = [name(&app, &a), name(&app, &b)];
        assert_ne!(names[0], names[1]);
        let mut h = harness(app);
        let before = quiet(h.state());
        for (at, page) in [(1, 1), (0, 0)] {
            assert_eq!(h.get_all_by_role_and_label(egui::accesskit::Role::Button, &names[at]).count(), 1);
            sdk_row(&h, &names[at]);
            let journal = h.state().session.journal.len();
            click(&mut h, &names[at]);
            assert_navigation(&h, items[at], page, &before, journal);
            let after = h.state().session.journal.clone();
            idle(&mut h, 3);
            assert_eq!(h.state().session.journal, after, "idle never repeats navigation");
        }
    }

    #[test]
    fn ui_preflight_sdk_natural_tab_enter_and_space_target_actual_error_and_warning() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let error = issue(&mut app, &ctx, items[1], "overset");
        let warning = issue(&mut app, &ctx, items[2], "emptyText");
        assert_eq!((error.severity, warning.severity), ("error", "warning"));
        let targets = [(name(&app, &error), items[1], 1, Key::Enter), (name(&app, &warning), items[2], 2, Key::Space)];
        let mut h = harness(app);
        let before = quiet(h.state());
        for (label, item, page, activate) in targets {
            sdk_row(&h, &label);
            let journal = h.state().session.journal.clone();
            let selection = h.state().session.active().unwrap().selection.clone();
            tab_to(&mut h, &label);
            assert_eq!(h.state().session.journal, journal, "Tab is navigation only, not activation");
            assert_eq!(h.state().session.active().unwrap().selection, selection);
            let focused = h.get_by_role_and_label(egui::accesskit::Role::Button, &label).accesskit_node().id();
            let actual_focus: Vec<_> = h.query_all_by(|n| n.is_focused()).map(|n| n.accesskit_node().id()).collect();
            assert_eq!(actual_focus, vec![focused], "one actual AX-focused issue stop before activation");
            key(&mut h, activate);
            assert_navigation(&h, item, page, &before, journal.len());
        }
    }

    #[test]
    fn ui_preflight_status_counts_and_no_document_remain_real() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let found = crate::preflight_worker::issues(&mut app, &ctx).unwrap();
        let errors = found.iter().filter(|i| i.severity == "error").count();
        let status = format!(
            "{}, {}",
            crate::i18n::count_label(&app.ui.language, "errors", errors),
            crate::i18n::count_label(&app.ui.language, "warnings", found.len() - errors)
        );
        assert!(errors >= 2 && found.len() - errors >= 1);
        let warning = issue(&mut app, &ctx, items[2], "emptyText");
        let label = name(&app, &warning);
        let mut h = harness(app);
        assert!(h.query_by_label(&status).is_some());
        let before = quiet(h.state());
        let journal = h.state().session.journal.len();
        click(&mut h, &label);
        assert_navigation(&h, items[2], 2, &before, journal);
        h.state_mut().run("file.new", json!({"title": "Clean Preflight"})).unwrap();
        idle(&mut h, 3);
        assert!(h.query_by_label("No errors").is_some());
        assert_eq!(h.query_all_by_role(egui::accesskit::Role::Button).count(), 0);
        while !h.state().session.documents().is_empty() {
            h.state_mut().session.execute("file.close", &json!({"force": true})).unwrap();
        }
        let journal = h.state().session.journal.clone();
        idle(&mut h, 3);
        assert!(h.query_by_label("No errors").is_some());
        assert_eq!(h.query_all_by_role(egui::accesskit::Role::Button).count(), 0);
        assert_eq!(h.state().session.journal, journal);
    }

    #[test]
    fn ui_preflight_held_pointer_cannot_follow_switched_replaced_or_closed_document_and_recovers() {
        for change in ["switch", "replace", "close"] {
            let (mut app, items) = fixture();
            let ctx = egui::Context::default();
            let target = issue(&mut app, &ctx, items[1], "overset");
            let label = name(&app, &target);
            let mut h = harness(app);
            let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, &label).rect().center();
            frame(&mut h, Some(Event::PointerMoved(pos)));
            pointer(&mut h, pos, true);
            let old_uid = h.state().session.active().unwrap().uid;
            let old_epoch = h.state().session.active().unwrap().identity_epoch;
            if change == "switch" {
                // The new document repeats the REAL item IDs/message/page: uid, not a row index,
                // distinguishes its actions from the old press.
                let doc = h.state().session.active().unwrap().doc.as_ref().clone();
                h.state_mut().run("file.new", json!({})).unwrap();
                let current = h.state_mut().session.active_mut().unwrap();
                current.doc = Arc::new(doc);
                current.bump_revision();
            } else if change == "replace" {
                let doc = h.state().session.active().unwrap().doc.as_ref().clone();
                let mut replacement = designcraft_engine::DocState::new(doc, None);
                replacement.uid = old_uid;
                assert_ne!(replacement.identity_epoch, old_epoch);
                *h.state_mut().session.active_mut().unwrap() = replacement;
            } else {
                h.state_mut().session.execute("file.close", &json!({"force": true})).unwrap();
            }
            frame(&mut h, None);
            let before = quiet(h.state());
            let journal = h.state().session.journal.clone();
            pointer(&mut h, pos, false);
            idle(&mut h, 3);
            assert_eq!(h.state().session.journal, journal, "old release cannot navigate a new incarnation or absent document: {change}");
            assert_quiet(h.state(), &before, None);
            if change == "close" {
                continue;
            }
            let current = issue(h.state_mut(), &ctx, items[1], "overset");
            let fresh = name(h.state(), &current);
            let journal = h.state().session.journal.len();
            click(&mut h, &fresh);
            assert_navigation(&h, items[1], 1, &before, journal);
        }
    }

    #[test]
    fn ui_preflight_held_enter_cannot_follow_document_switch_and_fresh_keyboard_recovers() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let target = issue(&mut app, &ctx, items[0], "overset");
        let label = name(&app, &target);
        let mut h = harness(app);
        tab_to(&mut h, &label);
        key_event(&mut h, Key::Enter, true);
        let doc = h.state().session.active().unwrap().doc.as_ref().clone();
        h.state_mut().run("file.new", json!({})).unwrap();
        let current = h.state_mut().session.active_mut().unwrap();
        current.doc = Arc::new(doc);
        current.bump_revision();
        frame(&mut h, None);
        let before = quiet(h.state());
        let journal = h.state().session.journal.clone();
        key_event(&mut h, Key::Enter, false);
        idle(&mut h, 3);
        assert_eq!(h.state().session.journal, journal, "held Enter cannot retarget the new document");
        assert_quiet(h.state(), &before, None);
        tab_to(&mut h, &label);
        let journal = h.state().session.journal.len();
        key(&mut h, Key::Enter);
        assert_navigation(&h, items[0], 0, &before, journal);
    }

    #[test]
    fn ui_preflight_held_pointer_drops_removed_issue_then_fresh_target_recovers() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let old = issue(&mut app, &ctx, items[1], "overset");
        let old_label = name(&app, &old);
        let mut h = harness(app);
        let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, &old_label).rect().center();
        frame(&mut h, Some(Event::PointerMoved(pos)));
        pointer(&mut h, pos, true);
        h.state_mut().run("selection.set", json!({"ids": [items[1]]})).unwrap();
        h.state_mut().run("edit.clear", json!({})).unwrap();
        frame(&mut h, None);
        assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, &old_label).is_none());
        let before = quiet(h.state());
        let journal = h.state().session.journal.clone();
        pointer(&mut h, pos, false);
        idle(&mut h, 3);
        assert_eq!(h.state().session.journal, journal, "the old press cannot follow the row now occupying that position");
        assert_quiet(h.state(), &before, None);
        let fresh = issue(h.state_mut(), &ctx, items[0], "overset");
        let fresh_label = name(h.state(), &fresh);
        let journal = h.state().session.journal.len();
        click(&mut h, &fresh_label);
        assert_navigation(&h, items[0], 0, &before, journal);
    }

    #[test]
    fn ui_preflight_whole_app_parent_opens_real_panel_and_navigates_exact_issue() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let target = issue(&mut app, &ctx, items[1], "overset");
        let label = name(&app, &target);
        let mut h = crate::test_window::open(app, vec2(1300.0, 850.0));
        let ctx = h.ctx.clone();
        h.state_mut().app.install_framework(&ctx);
        h.state_mut().app.run("window.panel", json!({"panel": "preflight"})).unwrap();
        fn step(h: &mut Harness<'_, crate::test_window::Window>, event: Option<Event>) {
            let mut raw = std::mem::take(h.input_mut());
            if let Some(event) = event {
                raw.events.push(event);
            }
            let ctx = h.ctx.clone();
            h.state_mut().app.raw_input_hook(&ctx, &mut raw);
            *h.input_mut() = raw;
            h.step();
        }
        for _ in 0..3 {
            step(&mut h, None);
        }
        assert_eq!(h.get_all_by_role_and_label(egui::accesskit::Role::Button, &label).count(), 1);
        let before = quiet(&h.state().app);
        let journal = h.state().app.session.journal.len();
        let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, &label).rect().center();
        step(&mut h, Some(Event::PointerMoved(pos)));
        for pressed in [true, false] {
            step(&mut h, Some(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }));
        }
        for _ in 0..3 {
            step(&mut h, None);
        }
        let app = &h.state().app;
        assert_eq!(app.session.active().unwrap().selection.items, vec![ItemId(items[1])]);
        assert_eq!(crate::canvas::current_page(app), Some(1));
        assert_eq!(app.session.journal.len(), journal + 1);
        assert_eq!(app.session.journal.last(), Some(&("selection.set".to_owned(), json!({"ids": [items[1]]}))));
        assert_quiet(app, &before, Some(app.session.active().unwrap().uid));
        let journal = app.session.journal.clone();
        for _ in 0..3 {
            step(&mut h, None);
        }
        assert_eq!(h.state().app.session.journal, journal);
    }
}
// PREFLIGHT_TESTS_END
