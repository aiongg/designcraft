//! The import options of a file that takes the place of a placed graphic's own. They open on what the graphic has, and
//! what isn't changed here goes on as Relink without options has it.

use super::super::{Dialog, placements, relink_forms};
use super::{Facts, JOB, OPENED, Preview, Source, chosen, image, import_param, job, keep, layers, note_opened, place_dialog, read_again};
use crate::DesignApp;
use crate::app::file_dialogs::with_path;
use crate::i18n::tr;
use designcraft_doc::{Asset, AssetId, Document, Item, ItemId};
use serde_json::{Map, Value, json};

/// The draft field with the graphic: `{asset}` or `{item}` as `links.relink` takes them, and its `findOthers`.
pub(super) const GRAPHIC: &str = "relink";

/// A placed graphic as it is before the relink.
struct Old<'a> {
    asset: &'a Asset,
    /// The items that show it and are to be relinked.
    items: Vec<&'a Item>,
}

impl<'a> Old<'a> {
    fn of(doc: &'a Document, graphic: &Value) -> Option<Self> {
        let id = |key: &str| graphic.get(key).and_then(Value::as_u64);
        if let Some(item) = id("item") {
            let item = doc.item(ItemId(item))?;
            return Some(Self { asset: doc.assets.get(&item.graphic()?.asset)?, items: vec![item] });
        }
        let asset = doc.assets.get(&AssetId(id("asset")?))?;
        let shows = |item: &&Item| item.graphic().is_some_and(|graphic| graphic.asset == asset.id);
        Some(Self { asset, items: doc.placed_items().into_iter().filter(shows).collect() })
    }

    /// What `of` tells of every item; `None` when they differ, and without any.
    fn agreed<T: PartialEq>(&self, of: impl Fn(&'a Item) -> T) -> Option<T> {
        let mut told = self.items.iter().copied().map(of);
        let first = told.next()?;
        told.all(|other| other == first).then_some(first)
    }

    /// The draft fields that say of the file `info` describes what this graphic has. A file of another type is read as
    /// one just placed, which the dialog's defaults are for.
    fn choices(&self, info: &Value) -> Map<String, Value> {
        let mut fields = Map::new();
        if mime(info) != Some(self.asset.mime.as_str()) {
            return fields;
        }
        let options = self.asset.import_options();
        if self.asset.mime == "application/pdf" {
            if info["pages"].as_u64().is_some_and(|pages| u64::from(self.asset.page) < pages) {
                fields.insert("page".into(), json!(u64::from(self.asset.page).saturating_add(1).to_string()));
            }
            fields.insert("crop".into(), json!(self.asset.pdf_crop.name()));
            fields.insert("transparent".into(), json!(options.pdf_transparent));
        } else {
            let clip = self.agreed(|item| item.graphic().and_then(|graphic| graphic.clip.as_deref())).flatten();
            image::add_choices(info, clip, options, &mut fields);
        }
        layers::add_choices(info, self.agreed(Item::own_layers).flatten(), options.update_layers, &mut fields);
        fields
    }
}

/// The type an asset has that is read from the file `info` describes; `None` for a file no graphic is relinked to with
/// options.
fn mime(info: &Value) -> Option<&'static str> {
    Some(match info["format"].as_str()? {
        "pdf" | "ai" => "application/pdf",
        "psd" => "image/vnd.adobe.photoshop",
        "tiff" => "image/tiff",
        "jpeg" => "image/jpeg",
        "png" => "image/png",
        _ => return None,
    })
}

/// The dialog for relinking `graphic` of the active document to `source`; `None` when there is nothing to choose, or no
/// such graphic or file, which relinking says.
fn dialog(app: &mut DesignApp, graphic: &Value, source: &Source) -> Option<Dialog> {
    let info = app.session.execute("import.inspect", &source.params()).ok()?;
    fresh(app, app.session.active()?.uid, graphic, source, info)
}

/// [`dialog`] for the file `info` describes and the document `target`, whichever is active.
pub(super) fn fresh(app: &DesignApp, target: u64, graphic: &Value, source: &Source, info: Value) -> Option<Dialog> {
    if info["options"] != true || mime(&info).is_none() {
        return None;
    }
    let document = app.session.documents().iter().find(|document| document.uid == target)?;
    let graphics = placements::graphics(document, graphic);
    let choices = Old::of(&document.doc, graphic)?.choices(&info);
    let mut d = place_dialog(&app.ui.place_options, source, info, Some(target));
    d.fields.extend(choices);
    note_opened(&mut d);
    d.fields.insert(GRAPHIC.into(), graphic.clone());
    d.fields.insert(placements::GRAPHICS.into(), graphics);
    Some(d)
}

/// Gives `d` its preview of `source`, which holds the file until OK.
fn hold(app: &mut DesignApp, d: &mut Dialog, source: Source) {
    let job = app.imports.next_job();
    d.fields.insert(JOB.into(), json!(job));
    app.import_preview = Some(Preview::new(job, Some(source)));
}

/// Asks for the import options of `source`, chosen as the new file of `graphic` (`{asset}` or `{item}`), when File › Place
/// Options › Show Import Options is on and the file has some. `false`: nothing is asked, and the caller relinks.
pub(crate) fn ask_relink(app: &mut DesignApp, graphic: &Value, source: &Source) -> bool {
    if !app.ui.place_options.show_import_options {
        return false;
    }
    let Some(mut d) = dialog(app, graphic, source) else { return false };
    if app.ui.dialog.is_some() {
        let message = tr(&app.ui.language, "{name}: import cancelled while a dialog is open; choose the file again");
        app.status_announced(message.replace("{name}", &source.name()));
        return true;
    }
    hold(app, &mut d, source.clone());
    app.ui.dialog = Some(d);
    true
}

/// The dialog a script opened over `fields`, which name the graphic and the `path` of its new file.
pub(super) fn scripted(app: &mut DesignApp, fields: &Map<String, Value>) -> Option<Dialog> {
    let source = Source::Path(fields.get("path")?.as_str()?.to_string());
    let mut d = dialog(app, fields.get(GRAPHIC)?, &source)?;
    let own = ["info", "target", placements::GRAPHICS, OPENED, JOB];
    d.fields.extend(fields.iter().filter(|(key, _)| !own.contains(&key.as_str())).map(|(key, value)| (key.clone(), value.clone())));
    hold(app, &mut d, source);
    Some(d)
}

/// The dialog's OK: relinks the graphic in the document it was opened for, in one step. The dialog stays with the reason
/// when that fails, and nothing has changed then.
pub(super) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    let held = app.import_preview.as_ref().filter(|preview| preview.job == job(&d)).and_then(Preview::source).cloned();
    let source = held.unwrap_or_else(|| Source::Path(d.s("path")));
    if let Err(e) = read_again(app, &mut d, &source) {
        return keep(app, d, e);
    }
    let facts = Facts::of(&d);
    if let Some(problem) = chosen(&d, &facts).err().or_else(|| image::problem(&d)) {
        return keep(app, d, problem.text("en"));
    }
    if let Err(e) = placements::activate(app, &d) {
        return keep(app, d, e);
    }
    let mut params = d.fields.get(GRAPHIC).cloned().unwrap_or_default();
    params["import"] = import_param(&d, &facts);
    let relinked = match &source {
        Source::Path(path) => app.run("links.relink", with_path(&params, "path", path.clone())),
        Source::Bytes { .. } => {
            params["files"] = json!([source.params()]);
            app.run("links.relinkFiles", params)
        }
    };
    let done = match relinked {
        Ok(done) => done,
        Err(e) => return keep(app, d, e),
    };
    app.import_preview = None;
    match source {
        Source::Path(_) => relink_forms::relink_status(app, &done),
        Source::Bytes { .. } => app.relinked_files_status(&done),
    }
    // What the file lacked for the choices.
    let warnings: Vec<&str> = done["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if !warnings.is_empty() {
        let said: Vec<&str> = warnings.iter().map(|warning| tr(&app.ui.language, warning)).collect();
        let status = format!("{}. {}", app.ui.status, said.join(" "));
        app.status_announced(status);
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::super::super::{cancel, confirm as ok, table_layout_kit as kit};
    use super::super::option_tests::{layered_pdf, tiff};
    use super::*;
    use crate::browser_import_tests::pdf;
    use designcraft_doc::{ClippingKind, PdfCrop};
    use designcraft_engine::cmd::base64_encode;

    /// A document with one graphic, read from `bytes` with `import`, the switch on, and the graphic's item.
    fn placed(name: &str, bytes: &[u8], import: Value) -> (DesignApp, ItemId) {
        let mut app = kit::app(1, false);
        let placed = app.run("file.place", json!({"name": name, "base64": base64_encode(bytes), "x": 0, "y": 0, "import": import})).unwrap();
        app.ui.place_options.show_import_options = true;
        (app, ItemId(placed["id"].as_u64().unwrap()))
    }

    fn item(app: &DesignApp, id: ItemId) -> &Item {
        app.session.doc().unwrap().doc.item(id).unwrap()
    }

    fn asset(app: &DesignApp, id: ItemId) -> &Asset {
        &app.session.doc().unwrap().doc.assets[&item(app, id).graphic().unwrap().asset]
    }

    fn draft(app: &mut DesignApp) -> &mut Dialog {
        app.ui.dialog.as_mut().expect("the dialog is open")
    }

    fn bytes(name: &str, bytes: Vec<u8>) -> Source {
        Source::Bytes { name: name.into(), bytes: std::sync::Arc::new(bytes) }
    }

    /// A layer that the new file hides opens hidden, as the relink leaves it, unless it was chosen to show or nobody knows
    /// which were.
    #[test]
    fn a_layer_the_new_file_hides_opens_hidden() {
        let layer = |name: &str, visible: bool| json!({"name": name, "depth": 0, "visible": visible});
        let info = json!({"layers": [layer("Draft", false), layer("Sketch", false), layer("Logo", true), layer("Art", true)]});
        for (shown, opens) in [(Some(vec!["Sketch".to_string()]), [false, true, false, true]), (None, [true, true, false, true])] {
            let mut fields = Map::new();
            let own = designcraft_doc::OwnLayers { hidden: vec!["Logo".into()], shown };
            layers::add_choices(&info, Some(own), designcraft_doc::UpdateLayers::Keep, &mut fields);
            let rows: Vec<bool> = fields["layers"].as_array().unwrap().iter().map(|row| row["visible"] == true).collect();
            assert_eq!(rows, opens);
        }
    }

    /// The dialog opens on the page, crop and paper the graphic has, or on page 1 when the file lacks the page. OK relinks
    /// in one step; Cancel, and OK after the graphic or the file changed, relink nothing. With the switch off nothing is
    /// asked.
    #[test]
    fn a_relink_opens_on_what_the_graphic_has() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new.pdf");
        std::fs::write(&path, pdf()).unwrap();
        let source = Source::Path(path.to_string_lossy().into_owned());
        let (mut app, id) = placed("old.pdf", &pdf(), json!({"pages": 3, "crop": "media", "transparentBackground": false}));
        let graphic = json!({"asset": asset(&app, id).id.0});
        let steps = |app: &DesignApp| app.session.doc().unwrap().history.undo.len();
        let before = steps(&app);

        assert!(ask_relink(&mut app, &graphic, &bytes("one.pdf", layered_pdf(&[("Art", true)]))));
        assert_eq!(draft(&mut app).s("page"), "1");
        cancel(&mut app);
        assert!(ask_relink(&mut app, &graphic, &source));
        let d = draft(&mut app);
        assert_eq!((d.s("page").as_str(), d.s("crop").as_str(), d.b("transparent")), ("3", "media", false));
        cancel(&mut app);
        assert_eq!((asset(&app, id).name.as_str(), steps(&app)), ("old.pdf", before));

        assert!(ask_relink(&mut app, &graphic, &source));
        draft(&mut app).fields.insert("page".into(), json!("2"));
        ok(&mut app).unwrap();
        let relinked = asset(&app, id);
        assert_eq!((relinked.name.as_str(), relinked.page, relinked.pdf_crop), ("new.pdf", 1, PdfCrop::Media));
        assert!(relinked.opaque_paper());
        assert_eq!(steps(&app), before + 1);

        assert!(ask_relink(&mut app, &graphic, &source));
        let other = json!([{"name": "other.pdf", "base64": base64_encode(&[pdf(), b"\n".to_vec()].concat())}]);
        app.run("links.relinkFiles", json!({"asset": graphic["asset"], "files": other})).unwrap();
        draft(&mut app).fields.insert("page".into(), json!("1"));
        assert!(ok(&mut app).is_err());
        assert_eq!((draft(&mut app).s("page").as_str(), asset(&app, id).name.as_str()), ("1", "other.pdf"), "the dialog stays");
        cancel(&mut app);
        app.run("edit.undo", json!({})).unwrap();

        // The file is saved again, shorter, while its options are open: OK waits for a look at the new file.
        assert!(ask_relink(&mut app, &graphic, &source));
        std::fs::write(&path, layered_pdf(&[("Art", true)])).unwrap();
        draft(&mut app).fields.insert("page".into(), json!("1"));
        assert!(ok(&mut app).is_err());
        assert_eq!((Facts::of(draft(&mut app)).pages, asset(&app, id).page), (1, 1));
        ok(&mut app).unwrap();
        assert_eq!(asset(&app, id).page, 0);

        // The browser hands over bytes, which outlast a refused OK.
        assert!(ask_relink(&mut app, &graphic, &bytes("handed.pdf", pdf())));
        draft(&mut app).fields.insert("page".into(), json!("9"));
        assert!(ok(&mut app).is_err());
        draft(&mut app).fields.insert("page".into(), json!("3"));
        ok(&mut app).unwrap();
        assert_eq!((asset(&app, id).name.as_str(), asset(&app, id).page), ("handed.pdf", 2));

        app.ui.place_options.show_import_options = false;
        assert!(!ask_relink(&mut app, &graphic, &source));
        assert!(app.ui.dialog.is_none());
    }

    /// A file saved again while its options are open is looked at for the graphic of the dialog's own document, also when
    /// another document is active at OK.
    #[test]
    fn a_changed_file_is_read_for_the_document_the_dialog_was_opened_for() {
        let (mut app, id) =
            placed("old.pdf", &layered_pdf(&[("Text", true), ("Photo", true)]), json!({"layers": [{"name": "Photo", "visible": false}]}));
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new.pdf");
        std::fs::write(&path, layered_pdf(&[("Photo", true), ("Map", true)])).unwrap();
        let graphic = json!({"asset": asset(&app, id).id.0});
        assert!(ask_relink(&mut app, &graphic, &Source::Path(path.to_string_lossy().into_owned())));
        std::fs::write(&path, layered_pdf(&[("Notes", true), ("Photo", true), ("Map", true)])).unwrap();
        app.run("file.new", json!({})).unwrap();
        assert!(ok(&mut app).is_err());
        let rows = draft(&mut app).fields["layers"].as_array().unwrap().iter();
        let shown: Vec<_> = rows.map(|row| (row["name"].as_str().unwrap().to_string(), row["visible"] == true)).collect();
        assert_eq!(shown, [("Notes".to_string(), true), ("Photo".to_string(), false), ("Map".to_string(), true)]);
        ok(&mut app).unwrap();
        assert_eq!((app.session.active_index(), item(&app, id).pdf_hidden_layers.as_slice()), (Some(0), &["Photo".to_string()][..]));
        assert_eq!(asset(&app, id).name, "new.pdf");
    }

    /// Layers and a clip left alone stay as the graphic has them; a layer shown again goes back to what the file shows. A
    /// clip made from the file's path is made from the new file's, one the dialog can't show stays, and Apply Saved Clipping
    /// Path turned off ends it.
    #[test]
    fn a_relink_changes_only_the_layers_and_the_clip_that_were_changed() {
        let (mut app, id) =
            placed("old.pdf", &layered_pdf(&[("Text", true), ("Photo", true)]), json!({"layers": [{"name": "Photo", "visible": false}]}));
        let graphic = json!({"item": id.0});
        let new = |name: &str| bytes(name, layered_pdf(&[("Photo", true), ("Map", true)]));
        let import = |app: &mut DesignApp| {
            let d = draft(app);
            import_param(d, &Facts::of(d))
        };
        let other = json!({"asset": asset(&app, id).id.0});
        assert!(ask_relink(&mut app, &graphic, &new("a.pdf")));
        assert_eq!(draft(&mut app).fields["layers"][0]["visible"], false);
        assert!(import(&mut app).get("layers").is_none());
        cancel(&mut app);
        assert!(ask_relink(&mut app, &other, &new("a.pdf")));
        ok(&mut app).unwrap();
        assert_eq!(item(&app, id).pdf_hidden_layers, ["Photo"]);
        // Saved again with Map off: what the graphic hides, the change made here and what the file shows now come together.
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("again.pdf");
        std::fs::write(&path, layered_pdf(&[("Photo", true), ("Map", true), ("Notes", true)])).unwrap();
        assert!(ask_relink(&mut app, &other, &Source::Path(path.to_string_lossy().into_owned())));
        draft(&mut app).fields["layers"][2]["visible"] = json!(false);
        std::fs::write(&path, layered_pdf(&[("Photo", true), ("Map", false), ("Notes", true)])).unwrap();
        assert!(ok(&mut app).is_err());
        let shown = draft(&mut app).fields["layers"].as_array().unwrap().iter().map(|row| row["visible"] == true).collect::<Vec<_>>();
        assert_eq!(shown, [false, true, false], "the graphic shows every layer but Photo");
        assert_eq!(import(&mut app)["layers"], json!([{"key": "Notes", "visible": false}]));
        ok(&mut app).unwrap();
        assert_eq!(item(&app, id).pdf_hidden_layers, ["Photo", "Notes"]);
        // The type of the file can change too: the dialog then has what placing that file would.
        assert!(ask_relink(&mut app, &other, &Source::Path(path.to_string_lossy().into_owned())));
        std::fs::write(&path, tiff(true)).unwrap();
        assert!(ok(&mut app).is_err());
        assert!(draft(&mut app).b("clip") && import(&mut app).get("crop").is_none());
        cancel(&mut app);

        assert!(ask_relink(&mut app, &other, &new("b.pdf")));
        draft(&mut app).fields["layers"][0]["visible"] = json!(true);
        ok(&mut app).unwrap();
        assert!(!item(&app, id).has_pdf_layer_override());

        let (mut app, id) = placed("old.tif", &tiff(true), json!({"clip": {"savedPath": 0}}));
        let graphic = json!({"asset": asset(&app, id).id.0});
        let kind = |app: &DesignApp| item(app, id).graphic().unwrap().clip.as_ref().map(|clip| clip.kind);
        // The new file marks no path: the dialog has nothing to show for the clip.
        assert!(ask_relink(&mut app, &graphic, &bytes("a.tif", tiff(false))));
        assert!(!draft(&mut app).b("clip"));
        ok(&mut app).unwrap();
        assert_eq!(kind(&app), Some(ClippingKind::PhotoshopPath));
        assert!(ask_relink(&mut app, &graphic, &bytes("b.tif", tiff(true))));
        assert!(draft(&mut app).b("clip"));
        assert_eq!(import(&mut app)["clip"], json!({"savedPath": 0}));
        draft(&mut app).fields.insert("clip".into(), json!(false));
        ok(&mut app).unwrap();
        assert_eq!(kind(&app), None);
    }
}
