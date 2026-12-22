//! Object › Effects (and the Effects panel's fx button): InDesign's Effects dialog. Transparency
//! and every effect in one window: the list on the left (a checkbox turns an effect on, a click on
//! its name shows its settings and turns it on), the settings on the right in the document's
//! units, Preview on the page while it is open, and OK as one undo step (`object.effects`). Settings For
//! chooses the level shown (Object, Stroke, Fill, Text or Graphic); the draft keeps every level, and OK
//! applies the levels that changed in that one step.

use designcraft_doc::Level;
pub(crate) use designcraft_doc::wrap_angle;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::Dialog;

/// The dialog's id.
pub const ID: &str = "effects";
/// The params a previewing dialog shows on the page. Its interaction is open while it is set, until
/// a gesture replaces it: the field stays set then, so the update that finds the gesture over can
/// turn Preview off.
const PREVIEWED: &str = "_previewed";
/// The uid of the document the dialog opened on: its `ids` are that document's objects.
const DOC: &str = "_doc";
/// The status line while a document other than the dialog's is active.
const OTHER_DOCUMENT: &str =
    "The objects the dialog opened on are in another document. Switch back to that document to preview or apply the effects.";
/// The status line once the dialog's document is closed.
pub(crate) const DOCUMENT_CLOSED: &str = "The document the dialog opened on is closed.";
/// The dialog's objects as they were when it opened: `[identity_epoch, hash of the objects]`.
/// File › Revert keeps the uid and replaces the document, and Undo puts back the id counter, so
/// after either a stored id can name another object.
const DOC_STATE: &str = "_docState";
/// The status line once the dialog's document was reverted or changed after the dialog opened.
const DOCUMENT_CHANGED: &str = "The document changed after the dialog opened. Cancel and open the dialog again.";

/// The dialog's pages: (key in `Effects` JSON, label). Transparency is the object's own.
pub const PAGES: [(&str, &str); 10] = [
    ("transparency", "Transparency"),
    ("dropShadow", "Drop Shadow"),
    ("innerShadow", "Inner Shadow"),
    ("outerGlow", "Outer Glow"),
    ("innerGlow", "Inner Glow"),
    ("bevel", "Bevel and Emboss"),
    ("satin", "Satin"),
    ("feather", "Basic Feather"),
    ("directionalFeather", "Directional Feather"),
    ("gradientFeather", "Gradient Feather"),
];

/// The effects a level has, as their pages in the dialog's order.
pub fn applied_pages(e: &designcraft_doc::Effects) -> Vec<&'static str> {
    let on = [
        ("dropShadow", e.drop_shadow.on),
        ("innerShadow", e.inner_shadow.on),
        ("outerGlow", e.outer_glow.on),
        ("innerGlow", e.inner_glow.on),
        ("bevel", e.bevel.on),
        ("satin", e.satin.on),
        ("feather", e.feather > 0.0),
        ("directionalFeather", e.directional_feather.on),
        ("gradientFeather", e.gradient_feather.on),
    ];
    on.iter().filter(|p| p.1).map(|p| p.0).collect()
}

/// The first effect a level has, in the dialog's order: the page a level row of the Effects panel
/// opens on (Enter or a double click). None without effects.
pub fn first_page(e: &designcraft_doc::Effects) -> Option<&'static str> {
    applied_pages(e).first().copied()
}

/// The pages whose effects run along the edge of a closed shape.
const EDGE_PAGES: [&str; 4] = ["innerShadow", "innerGlow", "bevel", "satin"];
/// The note those pages show while no object the dialog edits is one.
const CLOSED_SHAPE_NOTE: &str = "This effect needs a closed shape.";

/// Whether every object the dialog edits is an open path, on which the effects of [`EDGE_PAGES`] draw nothing.
fn all_open_paths(app: &DesignApp, d: &Dialog) -> bool {
    let Some(st) = form::dialog_doc(app, d) else { return false };
    let ids = d.fields.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64);
    let mut items = ids.filter_map(|id| st.doc.item(designcraft_doc::ItemId(id))).peekable();
    items.peek().is_some() && items.all(|it| !it.is_group() && !it.path.is_closed())
}

/// A level's name: a group's object level is its Group.
pub(crate) fn level_label(level: Level, group: bool) -> &'static str {
    if group && level == Level::Object { "Group" } else { level.label() }
}

/// A level's caption in the Effects panel's rows ("Fill:").
pub(crate) fn level_caption(level: Level, group: bool) -> &'static str {
    match level {
        Level::Object if group => "Group:",
        Level::Object => "Object:",
        Level::Stroke => "Stroke:",
        Level::Fill => "Fill:",
        Level::Text => "Text:",
        Level::Graphic => "Graphic:",
    }
}

/// One level's values across the selected objects, as `object.levels` reports them: `None` where they differ.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LevelValues {
    pub(crate) level: Level,
    pub(crate) opacity: Option<f32>,
    pub(crate) blend: Option<designcraft_color::BlendMode>,
    /// The effects turned on (`dropShadow`, …).
    pub(crate) effects: Option<Vec<String>>,
}

impl LevelValues {
    /// Whether some selected object has effects on this level (mixed effects count: one of them has some).
    pub(crate) fn has_effects(&self) -> bool {
        self.effects.as_ref().is_none_or(|e| !e.is_empty())
    }
}

/// The selection's levels: those every selected object has, in panel order, and each level's values.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LevelsInfo {
    pub(crate) available: Vec<Level>,
    pub(crate) levels: Vec<LevelValues>,
}

impl LevelsInfo {
    pub(crate) fn values(&self, level: Level) -> Option<&LevelValues> {
        self.levels.iter().find(|v| v.level == level)
    }
}

/// A blend mode as `object.levels` writes it (`ColorBurn`).
fn blend_of(v: &Value) -> Option<designcraft_color::BlendMode> {
    v.as_str().and_then(designcraft_color::BlendMode::parse)
}

/// The selection's levels, read with the `object.levels` query (the engine resolves a text selection to its frames).
/// None without a document or a selection that has levels.
pub(crate) fn levels_info(app: &mut DesignApp) -> Option<LevelsInfo> {
    let v = app.session.execute("object.levels", &json!({})).ok()?;
    if v["count"].as_u64().unwrap_or(0) == 0 {
        return None;
    }
    let available: Vec<Level> = v["available"].as_array()?.iter().filter_map(|l| l.as_str().and_then(Level::parse)).collect();
    let levels = v["levels"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    Some(LevelValues {
                        level: r["level"].as_str().and_then(Level::parse)?,
                        opacity: r["opacity"].as_f64().map(|o| o as f32),
                        blend: blend_of(&r["blend"]),
                        effects: r["effects"].as_array().map(|e| e.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(LevelsInfo { available, levels })
}

/// The objects the panel and the dialog act on: the selected objects, or with the Type tool the frames showing the
/// caret or the selected text.
pub(crate) fn targets(app: &DesignApp) -> Vec<designcraft_doc::ItemId> {
    designcraft_engine::cmd::text_frame_options_frames(&app.session)
}

/// The current level follows the selection: Text when the Type tool starts a text selection, Graphic when Direct
/// Selection selects a placed graphic, Object when the selection lacks the level. The Effects panel and the Control bar
/// both call it in every pass; the one that sees the change first says it aloud, in a pass that is shown. `group`:
/// the first selected object is a group.
pub(crate) fn follow_level(app: &mut DesignApp, ui: &egui::Ui, info: &LevelsInfo, group: bool) {
    // An announcement waiting for a pass that is shown.
    let waiting = egui::Id::unique("effects-level-announcement");
    if crate::panels::properties::effects_menu::follow(app, &info.available) {
        let level = crate::i18n::tr(&app.ui.language, level_label(app.ui.effects_level, group));
        let said = crate::i18n::tr(&app.ui.language, "Effects level: {level}").replace("{level}", level);
        ui.data_mut(|d| d.insert_temp(waiting, said));
    }
    if !ui.is_sizing_pass()
        && !craft_ui_widgets::runtime::measure::active(ui.ctx())
        && let Some(said) = ui.data_mut(|d| d.remove_temp::<String>(waiting))
    {
        craft_ui_widgets::contract::announce(ui.ctx(), said, craft_ui_widgets::contract::Politeness::Polite);
    }
}

/// What the fx menu of the Effects panel and of the Control bar shows for one level.
pub(crate) struct FxMenu {
    /// The effects turned on there, as their pages.
    pub(crate) applied: Vec<&'static str>,
    /// Every effect: its page and its name.
    pub(crate) effects: Vec<(&'static str, String)>,
    /// The button's accessible name: "Effects" and the names of the effects turned on.
    pub(crate) name: String,
}

impl FxMenu {
    /// The menu for `level` as `first`, the first selected object, has it: the dialog a row opens starts from that object.
    pub(crate) fn of(lang: &str, first: Option<&designcraft_doc::Item>, level: Level) -> FxMenu {
        let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
        let applied = first.and_then(|it| it.transparency(level)).map(|t| applied_pages(&t.effects)).unwrap_or_default();
        let effects: Vec<(&'static str, String)> = PAGES.iter().skip(1).map(|(page, label)| (*page, tr(label))).collect();
        let on = effects.iter().filter(|(page, _)| applied.contains(page)).map(|(_, name)| name.clone());
        let name = std::iter::once(tr("Effects")).chain(on).collect::<Vec<_>>().join(", ");
        FxMenu { applied, effects, name }
    }
}

/// The page an effect command opens (Object › Effects › Drop Shadow…, its shortcut).
pub fn page_of_command(id: &str) -> Option<&'static str> {
    Some(match id {
        "object.dropShadow" => "dropShadow",
        "object.innerShadow" => "innerShadow",
        "object.outerGlow" => "outerGlow",
        "object.innerGlow" => "innerGlow",
        "object.bevel" => "bevel",
        "object.satin" => "satin",
        "object.feather" => "feather",
        "object.directionalFeather" => "directionalFeather",
        "object.gradientFeather" => "gradientFeather",
        _ => return None,
    })
}

/// The status line when Effects is chosen while the document has an action in progress.
const FINISH_INTERACTION: &str = "Finish the action in progress before you open Effects.";

/// Open the dialog on `page` for the selected objects at the Effects panel's current level, the
/// page's effect turned on (as InDesign does when an effect is chosen from a menu). Nothing
/// selected: a status message. While the document has an action in progress (a gesture, or the
/// preview of a dialog in another document), the dialog does not open, the status line says why
/// and the reason is returned. The preview of the open dialog in this document ends first, as the
/// dialog is replaced.
pub fn open(app: &mut DesignApp, page: &str) -> Result<(), String> {
    // The current level follows the selection here too, for a menu choice made before the panel showed it.
    if let Some(info) = levels_info(app) {
        crate::panels::properties::effects_menu::follow(app, &info.available);
    }
    let level = app.ui.effects_level;
    open_at(app, Some(page), level)
}

/// The UI command `effects.dialog {page?, level?}`: the dialog on `page` (default Transparency) at `level`, or without
/// one at the Effects panel's current level. A level the selection lacks is an error, not another level's settings.
pub(crate) fn command(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let page = p.get("page").and_then(Value::as_str).unwrap_or("transparency");
    let asked = match p.get("level") {
        None | Some(Value::Null) => return open(app, page).map(|()| Value::Null),
        Some(v) => v,
    };
    let Some(level) = asked.as_str().and_then(Level::parse) else {
        return Err(format!("unknown level {asked}: object, stroke, fill, text or graphic"));
    };
    if levels_info(app).is_some_and(|info| !info.available.contains(&level)) {
        let e = crate::i18n::tr(&app.ui.language, "The selection has no {level} level.");
        let e = e.replace("{level}", crate::i18n::tr(&app.ui.language, level.label()));
        app.status(e.clone());
        return Err(e);
    }
    open_at(app, Some(page), level).map(|()| Value::Null)
}

/// Open the dialog as [`open`] does, showing `level` (the first level the selection has when it
/// lacks that one) and `page`, or with `None` that level's first applied effect (a level row of
/// the panel opened), else Transparency.
pub fn open_at(app: &mut DesignApp, page: Option<&str>, level: Level) -> Result<(), String> {
    let Some(st) = app.session.active() else { return Err("no document open".into()) };
    if st.interaction.is_some() && !crate::dialogs::open_dialog_owns_interaction(app) {
        app.status(crate::i18n::tr(&app.ui.language, FINISH_INTERACTION).to_string());
        return Err(FINISH_INTERACTION.into());
    }
    let targets = targets(app);
    if targets.first().and_then(|i| st.doc.item(*i)).is_some() {
        // The object's effects are read as they are, not as the open dialog's preview shows them.
        crate::dialogs::end_open_dialog_preview(app);
    }
    let Some(st) = app.session.active() else { return Err("no document open".into()) };
    let ids: Vec<u64> = targets.iter().map(|i| i.0).collect();
    let Some(it) = targets.first().and_then(|i| st.doc.item(*i)).cloned() else {
        app.status(crate::i18n::tr(&app.ui.language, "Select an object.").to_string());
        return Err("Select an object.".into());
    };
    let (uid, state, content) = (st.uid, doc_state(st, &ids), st.selection.content);
    let (isolate, knockout) = (it.isolate, it.knockout);
    let available: Vec<Level> =
        levels_info(app).map(|info| info.available).filter(|a| !a.is_empty()).unwrap_or_else(|| it.levels_available(content).to_vec());
    let level = if available.contains(&level) { level } else { available.first().copied().unwrap_or_default() };
    // Every level the selection has, as the first object has it; the one shown is also the dialog's `fx`, `opacity`
    // and `blend`, which its pages edit.
    let levels: serde_json::Map<String, Value> = available
        .iter()
        .map(|l| {
            let t = it.transparency(*l).unwrap_or_default();
            (l.id().to_owned(), json!({"opacity": t.opacity, "blend": t.blend.label(), "fx": effects_json(&t.effects)}))
        })
        .collect();
    let asked = page.is_some();
    let page = match page {
        Some(page) => PAGES.iter().find(|p| p.0 == page).map_or("transparency", |p| p.0),
        None => it.transparency(level).and_then(|t| first_page(&t.effects)).unwrap_or("transparency"),
    };
    let shown = levels.get(level.id()).cloned().unwrap_or(Value::Null);
    let fields = json!({"ids": ids, "levels": levels, "level": level.id(), "group": it.is_group(), "fx": shown["fx"],
        "opacity": shown["opacity"], "blend": shown["blend"], "preview": true, "page": page, "isolate": isolate, "knockout": knockout});
    let mut d = Dialog::new(ID, fields);
    d.fields.insert(DOC.into(), json!(uid));
    d.fields.insert(DOC_STATE.into(), state);
    d.fields.insert(OPENED.into(), Value::Object(levels));
    if let Some(fx) = d.fields.get_mut("fx") {
        turn_on(fx, page);
    }
    // A page the caller asked for turns its effect on for every object; the page shown by
    // default is one the first object already has on, which the others keep as they are.
    if asked {
        mark_switched(&mut d, page);
    }
    crate::dialogs::replace_dialog(app, d);
    Ok(())
}

/// Every level as the dialog opened on it, to tell which ones the draft changed.
const OPENED: &str = "_opened";

/// The settings the user edited, each as its level and its path in that level's draft:
/// `["fill", "fx", "dropShadow", "size"]`, `["object", "opacity"]`, `["text", "blend"]`, or a group's
/// own option, `["object", "isolate"]`. The
/// dialog opens on the first object's values, so an edit that ends on the value that object has
/// leaves the draft equal to what it opened with; [`params`] still sends each edited setting, for
/// the other objects of the selection.
const EDITED: &str = "_edited";

/// Records that the user edited `path` (`["fx", "dropShadow", "size"]`, `["opacity"]`) on the
/// shown level. Only a draft with opened values keeps the record; one without them (Object Style
/// Options' shape) is sent whole.
fn mark_edited(d: &mut Dialog, path: &[&str]) {
    if path.is_empty() || !d.fields.contains_key(OPENED) {
        return;
    }
    let level = d.fields.get("level").and_then(Value::as_str).unwrap_or("object").to_owned();
    let key: Value = std::iter::once(level.as_str()).chain(path.iter().copied()).map(Value::from).collect();
    if let Some(all) = d.fields.entry(EDITED).or_insert_with(|| json!([])).as_array_mut()
        && !all.contains(&key)
    {
        all.push(key);
    }
}

/// A group's own options in the draft, which `object.effects` takes by the same names.
const GROUP_OPTIONS: [&str; 2] = ["isolate", "knockout"];

/// Whether the shown level takes the group options: a group's object level, which is the only one it has.
fn takes_group_options(d: &Dialog) -> bool {
    d.fields.get("group").and_then(Value::as_bool).unwrap_or(false) && d.fields.get("level").and_then(Value::as_str) == Some(Level::Object.id())
}

/// Records the user's switch of `page`'s effect on or off on the shown level (by its box, by
/// choosing it, or by opening the dialog on it): an edit of its `on`, or of Basic Feather's width.
fn mark_switched(d: &mut Dialog, page: &str) {
    match page {
        "transparency" => {}
        "feather" => mark_edited(d, &["fx", "feather"]),
        _ => mark_edited(d, &["fx", page, "on"]),
    }
}

/// The draft of every level, the shown one as its pages have it (`fx`, `opacity`, `blend`). A
/// draft without levels (Object Style Options' shape) is the object level alone.
fn draft_levels(d: &Dialog) -> serde_json::Map<String, Value> {
    let mut levels = d.fields.get("levels").and_then(Value::as_object).cloned().unwrap_or_default();
    let shown = d.fields.get("level").and_then(Value::as_str).unwrap_or("object").to_owned();
    let field = |k: &str| d.fields.get(k).cloned().unwrap_or(Value::Null);
    levels.insert(shown, json!({"opacity": field("opacity"), "blend": field("blend"), "fx": field("fx")}));
    levels
}

/// Shows the level `to` of the draft: the shown one keeps its edits in `levels`, and `to` becomes
/// the `fx`, `opacity` and `blend` the pages edit.
fn show_level(d: &mut Dialog, to: &str) {
    let mut levels = draft_levels(d);
    let Some(next) = levels.get(to).cloned() else { return };
    form::stops::forget(d);
    for k in ["fx", "opacity", "blend"] {
        d.fields.insert(k.into(), next[k].clone());
    }
    levels.remove(to);
    let mut kept = d.fields.get("levels").and_then(Value::as_object).cloned().unwrap_or_default();
    kept.extend(levels);
    d.fields.insert("levels".into(), Value::Object(kept));
    d.fields.insert("level".into(), json!(to));
}

/// Every effect's settings, those still at their defaults included (the document leaves them out).
pub(crate) fn effects_json(e: &designcraft_doc::Effects) -> Value {
    use designcraft_doc::{Bevel, DirectionalFeather, DropShadow, FeatherOptions, GradientFeather, InnerGlow, InnerShadow, OuterGlow, Satin};
    let mut fx = serde_json::to_value(e).unwrap_or_else(|_| json!({}));
    let defaults = [
        ("dropShadow", serde_json::to_value(DropShadow::default())),
        ("innerShadow", serde_json::to_value(InnerShadow::default())),
        ("outerGlow", serde_json::to_value(OuterGlow::default())),
        ("innerGlow", serde_json::to_value(InnerGlow::default())),
        ("bevel", serde_json::to_value(Bevel::default())),
        ("satin", serde_json::to_value(Satin::default())),
        ("directionalFeather", serde_json::to_value(DirectionalFeather::default())),
        ("gradientFeather", serde_json::to_value(GradientFeather::default())),
        ("featherOptions", serde_json::to_value(FeatherOptions::default())),
    ];
    for (k, v) in defaults {
        if !fx[k].is_object()
            && let Ok(v) = v
        {
            fx[k] = v;
        }
    }
    // The document leaves these out at values that are not zero, so a control can't show them as unset.
    let b = &e.bevel;
    fx["bevel"]["altitude"] = json!(b.altitude);
    fx["bevel"]["technique"] = json!(b.technique);
    fx["bevel"]["highlightMode"] = json!(b.highlight_mode);
    fx["bevel"]["shadowMode"] = json!(b.shadow_mode);
    fx
}

/// Whether the four widths of a directional feather change together (its Lock box), for each level by its id. Only the
/// dialog knows it: a level is locked at first when its widths are equal.
const LOCKED: &str = "_locked";

/// Whether the shown level's directional feather widths are locked together.
fn widths_locked(d: &mut Dialog) -> bool {
    let level = d.fields.get("level").and_then(Value::as_str).unwrap_or("object").to_owned();
    let widths = &d.fields.get("fx").unwrap_or(&Value::Null)["directionalFeather"]["widths"];
    let equal = (1..4).all(|side| widths[side].as_f64() == widths[0].as_f64());
    let all = d.fields.entry(LOCKED).or_insert_with(|| json!({}));
    if !all[&level].is_boolean() {
        all[&level] = json!(equal);
    }
    all[&level] == json!(true)
}

/// Locks the shown level's directional feather widths together, or lets each change alone.
fn lock_widths(d: &mut Dialog, on: bool) {
    let level = d.fields.get("level").and_then(Value::as_str).unwrap_or("object").to_owned();
    d.fields.entry(LOCKED).or_insert_with(|| json!({}))[&level] = json!(on);
}

/// Turn the effect of `page` on, as choosing it does (Basic Feather: its default width; Directional Feather: that on
/// every side when it has no width).
pub(crate) fn turn_on(fx: &mut Value, page: &str) {
    match page {
        "transparency" => {}
        "feather" => {
            if fx["feather"].as_f64().unwrap_or(0.0) <= 0.0 {
                fx["feather"] = json!(9.0);
            }
        }
        _ => {
            if fx[page].is_object() {
                fx[page]["on"] = json!(true);
            }
            if page == "directionalFeather" && (0..4).all(|side| fx[page]["widths"][side].as_f64().unwrap_or(0.0) <= 0.0) {
                fx[page]["widths"] = json!([9.0, 9.0, 9.0, 9.0]);
            }
        }
    }
}

pub(crate) fn is_on(fx: &Value, page: &str) -> bool {
    match page {
        "transparency" => true,
        "feather" => fx["feather"].as_f64().unwrap_or(0.0) > 0.0,
        _ => fx[page]["on"].as_bool().unwrap_or(false),
    }
}

/// Turns the effect of `page` on (as choosing it does) or off: Basic Feather off is no width.
pub(crate) fn switch(fx: &mut Value, page: &str, on: bool) {
    if on {
        turn_on(fx, page);
    } else if page == "feather" {
        fx["feather"] = json!(0.0);
    } else {
        fx[page]["on"] = json!(false);
    }
}

/// The `object.effects` params the dialog stands for: the levels whose draft differs from how the
/// dialog opened on them or that the user edited, each with only the effect settings, opacity and
/// blend mode that differ or were edited. The dialog opens on the first object's values, so a
/// setting the user left alone stays as each object has it, and one the user edited is set on
/// every object, also where it ended on the first object's value. A level the dialog has no opened
/// values for gets all three. A changed global light is sent while an effect in the draft uses it. Isolate Blending and Knockout Group are sent once the user edited them.
pub fn params(d: &Dialog) -> Value {
    let opened = d.fields.get(OPENED).and_then(Value::as_object);
    let edited: Vec<Vec<&str>> = d
        .fields
        .get(EDITED)
        .and_then(Value::as_array)
        .map(|all| all.iter().filter_map(Value::as_array).map(|path| path.iter().filter_map(Value::as_str).collect()).collect())
        .unwrap_or_default();
    let drafts = draft_levels(d);
    // The global light belongs to the document: it is sent only while an effect that is on in the draft uses it.
    let lit = |pages: &[&str]| drafts.values().any(|v| pages.iter().any(|page| is_on(&v["fx"], page) && v["fx"][*page]["globalLight"] == true));
    let light = [(GLOBAL_LIGHT, lit(&["dropShadow", "innerShadow", "bevel"])), (GLOBAL_ALTITUDE, lit(&["bevel"]))];
    let levels: serde_json::Map<String, Value> = drafts
        .into_iter()
        .filter_map(|(k, v)| {
            let Some(was) = opened.and_then(|o| o.get(&k)) else {
                let p = json!({"effects": v["fx"].clone(), "opacity": v["opacity"].as_f64().unwrap_or(1.0), "blend": v["blend"].as_str().unwrap_or("Normal")});
                return Some((k, p));
            };
            let diff = changed_fields(&v, was).unwrap_or(Value::Null);
            let mut p = serde_json::Map::new();
            for (from, to) in [("fx", "effects"), ("opacity", "opacity"), ("blend", "blend")] {
                if let Some(x) = diff.get(from) {
                    p.insert(to.into(), x.clone());
                }
            }
            // A setting the user edited is sent as the draft has it, even when that is the first object's value.
            for path in &edited {
                let Some((level, path)) = path.split_first() else { continue };
                let Some((field, inner)) = path.split_first() else { continue };
                let to = match *field {
                    "fx" => "effects",
                    "opacity" | "blend" => *field,
                    _ => continue,
                };
                if *level != k {
                    continue;
                }
                let now = inner.iter().fold(&v[*field], |at, key| &at[*key]);
                if now.is_null() {
                    continue;
                }
                let mut at = p.entry(to).or_insert(Value::Null);
                for key in inner {
                    if !at.is_object() {
                        *at = json!({});
                    }
                    at = &mut at[*key];
                }
                *at = now.clone();
            }
            (!p.is_empty()).then_some((k, Value::Object(p)))
        })
        .collect();
    let mut p = json!({"ids": d.fields.get("ids").cloned().unwrap_or(json!([])), "levels": levels});
    for (key, used) in light {
        if used && let Some(v) = d.fields.get(key).and_then(Value::as_f64) {
            p[key] = json!(v);
        }
    }
    for option in GROUP_OPTIONS {
        if edited.iter().any(|path| *path == [Level::Object.id(), option])
            && let Some(on) = d.fields.get(option).and_then(Value::as_bool)
        {
            p[option] = json!(on);
        }
    }
    p
}

/// The fields of `now` that differ from `was`, objects compared field by field; None when nothing
/// differs.
fn changed_fields(now: &Value, was: &Value) -> Option<Value> {
    match (now, was) {
        (Value::Object(n), Value::Object(w)) => {
            let diff: serde_json::Map<String, Value> =
                n.iter().filter_map(|(k, v)| changed_fields(v, w.get(k).unwrap_or(&Value::Null)).map(|x| (k.clone(), x))).collect();
            (!diff.is_empty()).then_some(Value::Object(diff))
        }
        _ => (now != was).then(|| now.clone()),
    }
}

/// Whether `params` change anything: a level, the global light or a group option.
fn changes(p: &Value) -> bool {
    p["levels"].as_object().is_some_and(|l| !l.is_empty())
        || [GLOBAL_LIGHT, GLOBAL_ALTITUDE].iter().chain(&GROUP_OPTIONS).any(|key| p.get(*key).is_some())
}

/// The global light angle as changed in the dialog (an Angle field with Use Global Light on).
const GLOBAL_LIGHT: &str = "globalLight";
/// The global light's height as changed in the dialog (an Altitude field with Use Global Light on).
const GLOBAL_ALTITUDE: &str = "globalAltitude";

/// The document state and the objects a dialog's ids name (see [`DOC_STATE`]), read from the
/// document without a preview or gesture on top. A selection change leaves it as it was.
fn doc_state(st: &designcraft_engine::DocState, ids: &[u64]) -> Value {
    use std::hash::{Hash, Hasher};
    let doc = st.interaction.as_ref().map_or(&st.doc, |it| &it.doc);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for id in ids {
        match doc.item(designcraft_doc::ItemId(*id)).map(serde_json::to_string) {
            Some(Ok(s)) => s.hash(&mut h),
            // A missing object, or one that cannot be written, never matches.
            _ => return Value::Null,
        }
    }
    json!([st.identity_epoch, h.finish()])
}

/// The ids the dialog applies its effects to.
fn ids(d: &Dialog) -> Vec<u64> {
    d.fields.get("ids").and_then(Value::as_array).map_or_else(Vec::new, |a| a.iter().filter_map(Value::as_u64).collect())
}

/// The document state `[identity_epoch, revision]` (without a preview on top) at which the
/// dialog's objects last matched [`DOC_STATE`]: a redraw at the same state does not compare them
/// again.
const DOC_CHECKED: &str = "_docChecked";

fn revision_key(st: &designcraft_engine::DocState) -> Value {
    json!([st.identity_epoch, st.interaction.as_ref().map_or(st.revision, |it| it.revision)])
}

/// Why the dialog's objects cannot be reached: another document is active, the dialog's document
/// is closed, or it was reverted or its objects changed since the dialog opened. None while the
/// dialog's document is active with its objects as they were.
fn other_document(app: &DesignApp, d: &Dialog) -> Option<&'static str> {
    let uid = d.fields.get(DOC).and_then(Value::as_u64)?;
    if let Some(st) = app.session.active().filter(|st| st.uid == uid) {
        if d.fields.get(DOC_CHECKED) == Some(&revision_key(st)) {
            return None;
        }
        let now = doc_state(st, &ids(d));
        return (now.is_null() || d.fields.get(DOC_STATE) != Some(&now)).then_some(DOCUMENT_CHANGED);
    }
    Some(if app.session.documents().iter().any(|st| st.uid == uid) { OTHER_DOCUMENT } else { DOCUMENT_CLOSED })
}

/// Apply: the preview goes and the settings are made once, as one undo step. While another
/// document is active, the dialog's document is closed, or it was reverted or its objects changed
/// since the dialog opened, the dialog stays open with the reason on the status line and nothing
/// changes.
pub fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    if let Some(e) = other_document(app, d) {
        let mut d = d.clone();
        d.fields.insert("status".into(), json!(e));
        app.ui.dialog = Some(d);
        return Err(e.into());
    }
    if d.fields.contains_key(PREVIEWED) {
        // The preview goes from the document it is shown in.
        crate::dialogs::end_dialog_preview(app, &mut d.clone());
    }
    let p = params(&form::stops::settled(d));
    // OK with nothing changed closes the dialog without an undo step.
    if !changes(&p) {
        return Ok(Value::Null);
    }
    app.run("object.effects", p)
}

/// Preview on: the effects show on the page (redone when a value changes); off: they go. The
/// dialog records the document and interaction its preview is in, so Undo and Redo end it first.
/// While a document other than the dialog's is active, the dialog's document is closed, or it was
/// reverted or its objects changed since the dialog opened, nothing is previewed and the status
/// line says why.
fn preview(app: &mut DesignApp, d: &mut Dialog) {
    let elsewhere = other_document(app, d);
    if elsewhere.is_none() {
        if let Some(st) = app.session.active() {
            d.fields.insert(DOC_CHECKED.into(), revision_key(st));
        }
        if matches!(d.fields.get("status").and_then(Value::as_str), Some(OTHER_DOCUMENT | DOCUMENT_CHANGED)) {
            d.fields.remove("status");
        }
    }
    let shown = d.fields.get(PREVIEWED).cloned();
    if !d.fields.get("preview").and_then(Value::as_bool).unwrap_or(false) {
        if shown.is_some() || d.fields.contains_key(crate::dialogs::PREVIEW_DOC) {
            crate::dialogs::end_dialog_preview(app, d);
            d.fields.remove("status");
        }
        crate::dialogs::clear_preview_replaced(d);
        if let Some(e) = elsewhere {
            d.fields.insert("status".into(), json!(e));
        }
        return;
    }
    if elsewhere == Some(DOCUMENT_CLOSED) {
        // The helper drops a preview the closed document took with it; the closed document's
        // reason stays on the status line, also while another document has an action in progress.
        crate::dialogs::preview_in_other_document(app, d);
        d.fields.insert("status".into(), json!(DOCUMENT_CLOSED));
        return;
    }
    if crate::dialogs::preview_in_other_document(app, d) {
        return;
    }
    // The ids are the dialog's document's: the preview is not shown in another one.
    if let Some(e) = elsewhere {
        d.fields.insert("status".into(), json!(e));
        return;
    }
    let p = params(&form::stops::settled(d));
    if shown.as_ref() == Some(&p) {
        return;
    }
    if shown.is_none() {
        if let Err(e) = app.session.begin_interaction("Effects") {
            d.fields.insert("status".into(), json!(e.to_string()));
            return;
        }
        crate::dialogs::record_preview_owner(app, d);
    }
    match app.session.preview("object.effects", p.clone()) {
        Ok(()) => d.fields.remove("status"),
        Err(e) => d.fields.insert("status".into(), json!(e.to_string())),
    };
    d.fields.insert(PREVIEWED.into(), p);
}

/// A number of `fx` at `path` (`["dropShadow", "distance"]`).
fn num(d: &Dialog, path: &[&str]) -> f64 {
    let mut v = d.fields.get("fx").unwrap_or(&Value::Null);
    for k in path {
        v = &v[*k];
    }
    v.as_f64().unwrap_or(0.0)
}

/// The user's edit of `fx` at `path` (`["dropShadow", "size"]`): writes `value` there and records
/// the edit for [`params`]. Only the user's edits come through here.
fn set(d: &mut Dialog, path: &[&str], value: Value) {
    let Some((last, parents)) = path.split_last() else { return };
    let Some(mut v) = d.fields.get_mut("fx") else { return };
    for k in parents {
        if !v[*k].is_object() {
            v[*k] = json!({});
        }
        v = &mut v[*k];
    }
    v[*last] = value;
    let edited: Vec<&str> = std::iter::once("fx").chain(path.iter().copied()).collect();
    mark_edited(d, &edited);
}

/// One line per applied level, as in InDesign's summary: "OBJECT: Normal 100%; Drop Shadow",
/// "FILL: Multiply 40%; (no effects)". The first level (Object, or a placed graphic's Graphic)
/// always has its line; the others have one when they aren't Normal 100 % without effects.
fn summary(lang: &str, d: &Dialog) -> String {
    let group = d.fields.get("group").and_then(Value::as_bool).unwrap_or(false);
    let levels = draft_levels(d);
    let mut lines = Vec::new();
    for level in Level::ALL {
        let Some(v) = levels.get(level.id()) else { continue };
        let blend = v["blend"].as_str().unwrap_or("Normal");
        let opacity = v["opacity"].as_f64().unwrap_or(1.0);
        let on: Vec<String> = PAGES.iter().skip(1).filter(|p| is_on(&v["fx"], p.0)).map(|p| crate::i18n::tr(lang, p.1).to_string()).collect();
        if !lines.is_empty() && on.is_empty() && blend == "Normal" && opacity >= 1.0 - 5e-4 {
            continue;
        }
        let effects = if on.is_empty() { crate::i18n::tr(lang, "(no effects)").to_string() } else { on.join(", ") };
        let name = crate::i18n::tr(lang, level_label(level, group)).to_uppercase();
        lines.push(format!("{name}: {} {:.0}%; {effects}", crate::i18n::tr(lang, blend), opacity * 100.0));
    }
    lines.join("\n")
}

/// The Effects dialog's form under the framework's dialog host.
pub(crate) const FORM: crate::dialogs::framework::Form = crate::dialogs::framework::Form::new(form::show).width(720.0);

pub(crate) mod caution;
pub(crate) mod form;

#[cfg(test)]
mod tests;

#[cfg(not(target_arch = "wasm32"))]
#[cfg(test)]
mod successor_tests;
