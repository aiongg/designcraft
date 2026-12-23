//! The Links panel's Link Info: what is known about the selected link, under the list.

use craft_ui_widgets::buttons::IconButton;
use craft_ui_widgets::contract::{Props as _, Scroll, Show as _, ShowContainer as _, Sizing, TooltipSpec};
use craft_ui_widgets::display::{Divider, Elide, Picture, PictureSize, Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::{ThumbAspect, ThumbPoints, ThumbSize};
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::env::Env;
use craft_ui_widgets::style::TypeRole;
use craft_ui_widgets::table::{MetadataGroup, MetadataRow, MetadataTable};
use egui::{Rect, pos2};
use serde_json::Value;

use super::columns::{self, Column};
use super::menu::CHOOSE;
use super::pass::Listed;
use super::rows::{LOW_PPI, LinkStatus, Use, content_groups, pair, ppi_text, size_text, text, time_text, uses_of};
use super::{LinkKey, eps, proxy_thumb};
use crate::DesignApp;
use crate::i18n::{tr, tr_context};
use crate::list_select::{DocKey, ListSelection};

/// The most of the panel's height the section takes.
const SHARE: f32 = 0.45;
/// The edge of the thumbnail, in points.
const THUMB: u16 = 96;
/// The height a panel is taken to have while nothing bounds it: a flyout measures its body so.
const UNBOUNDED_ROOM: f32 = 480.0;
/// The most pages a group lists by name.
const SHOWN_PAGES: usize = 6;
/// What stands for a value the file doesn't give, or that isn't known yet.
const NO_VALUE: &str = "—";

/// The rows before and after the one Link Info shows, in the list as it is shown.
pub(super) type Beside = [Option<LinkKey>; 2];

/// The height of the panel whose whole body `ui` is.
pub(super) fn panel_room(ui: &egui::Ui) -> f32 {
    let room = ui.available_height();
    if room.is_finite() && room < 4000.0 { room.max(0.0) } else { UNBOUNDED_ROOM }
}

/// Whether anything shown needs what the graphics' bytes say (`links.list` with `details`).
pub(super) fn details_wanted(app: &DesignApp) -> bool {
    let doc = app.session.active().map(|st| (st.uid, st.identity_epoch));
    if app.ui.links_info_shown && !app.ui.lists.links.keys_of(doc).is_empty() {
        return true;
    }
    let hidden = columns::layout(app.ui.links_columns.as_ref()).hidden;
    [Column::ColorSpace, Column::ActualPpi].iter().any(|column| !hidden.contains(&column.key()))
}

/// The selected row the panel tells about: the lead, or the row picked last when the lead isn't selected.
pub(crate) fn lead_link(app: &mut DesignApp, doc: DocKey) -> Option<LinkKey> {
    lead_of(app.ui.lists.links.of(doc))
}

pub(super) fn lead_of(picked: &ListSelection<LinkKey>) -> Option<LinkKey> {
    picked.lead().filter(|key| picked.contains(key)).or_else(|| picked.keys().last()).copied()
}

/// The section for the rows `picked` in the list `listed`, in a panel `room` points high; `beside` are the rows around the
/// one it shows. Nothing while Link Information is off. Returns the row a pressed arrow goes to.
pub(super) fn section(
    app: &DesignApp,
    ui: &mut egui::Ui,
    listed: &Listed,
    picked: &ListSelection<LinkKey>,
    beside: Option<Beside>,
    room: f32,
    lang: &str,
) -> Option<LinkKey> {
    if !app.ui.links_info_shown {
        return None;
    }
    let top = ui.cursor().top();
    Divider::horizontal().id_salt("links_info_rule").show(ui);
    let title = tr(lang, "Link Info").to_owned();
    let pressed = heading(ui, &title, listed, beside, lang);
    let shown = lead_of(picked).and_then(|key| Some((key, listed.model.find(key)?.asset, listed.model.value(key)?)));
    let Some((key, asset, value)) = shown else {
        let hint = tr(lang, "Select a link to see its details.").to_owned();
        Text::new(hint).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
        return pressed;
    };
    let fields = groups(value, key, lang);
    // Decoded in a measuring run too, once for both: whether it can be decides the layout.
    let thumb =
        asset.filter(|_| app.ui.links_thumb_info).and_then(|asset| proxy_thumb(ui.ctx(), listed.doc.0, &listed.document, asset.0, f32::from(THUMB)));
    let left = (room * SHARE - (ui.cursor().top() - top)).max(1.0);
    // Each row has a scroll position of its own, so another row's details start at the top.
    Stack::new().id_salt(("links_info", listed.doc, key)).fill_width().scroll(Scroll::vertical()).room_height(left).show(ui, |ui, _| {
        if let Some(texture) = &thumb {
            let (id, size) = (texture.id(), texture.size_vec2());
            Picture::painter("", ThumbAspect::SQUARE, move |cx, slot| {
                let at = ThumbAspect::of_size(size.x, size.y).fit_in(slot);
                cx.picture(id, at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), 0.0);
            })
            .extent(PictureSize::Thumb(ThumbSize::Custom(ThumbPoints::new(THUMB))))
            .id_salt("links_info_thumb")
            .show(ui);
        }
        let _ = MetadataTable::new(title.clone(), &fields).show(ui);
    });
    pressed
}

/// The heading `title` with an arrow to the previous and one to the next link at its end. Returns the row a pressed arrow
/// goes to.
fn heading(ui: &mut egui::Ui, title: &str, listed: &Listed, beside: Option<Beside>, lang: &str) -> Option<LinkKey> {
    let [previous, next] = beside.unwrap_or_default();
    let rtl = Env::of(ui).view().direction().is_rtl();
    let arrows = [("Previous Link", previous, "This is the first link", rtl), ("Next Link", next, "This is the last link", !rtl)];
    // Not a row of egui's: that shows taller than the framework measures it, which cuts off the panel's last line.
    let shown = Row::new().id_salt("links-info-heading").fill_width().show(ui, |ui, _| {
        // It takes the room left, so the arrows stay at the heading's end.
        Stack::new().id_salt("links-info-title").fill_width().show(ui, |ui, _| {
            Text::new(title.to_owned()).role(TypeRole::BodyStrong).elide(Elide::End).sizing(Sizing::FillWidth).show(ui);
        });
        let mut pressed = None;
        for (label, to, at_end, points_right) in arrows {
            let label = tr(lang, label).to_owned();
            let reason = to.is_none().then(|| tr(lang, if beside.is_none() { CHOOSE } else { at_end }).to_owned());
            let tip = reason.iter().fold(label.clone(), |tip, text| format!("{tip}\n{text}"));
            // The same button for every row, so it keeps the keyboard focus from one link to the next.
            let mut button = IconButton::new(IconSpec::svg(crate::icons::id(if points_right { "next" } else { "prev" })))
                .id_salt(("links-info-arrow", listed.doc, at_end))
                .size(craft_theme::ControlSize::Sm)
                .label(label)
                .tooltip(TooltipSpec::new(tip.clone()).disabled_text(tip))
                .enabled(to.is_some());
            if let Some(reason) = reason {
                button = button.description(reason);
            }
            if button.show(ui).clicked() {
                pressed = to;
            }
        }
        pressed
    });
    shown.inner.flatten()
}

/// "50 %"; one decimal where it has one.
fn percent(scale: f64) -> String {
    format!("{} %", (scale * 1000.0).round() / 10.0)
}

/// "50 %", or "50 % × 100 %" when the two directions differ.
fn scale_text((x, y): (f64, f64)) -> String {
    let (x, y) = (percent(x), percent(y));
    if x == y { x } else { format!("{x} × {y}") }
}

/// The one text of all `values`, or `range` of the lowest and the highest number in them when their texts differ.
fn over_uses(values: &[(f64, f64)], one: impl Fn((f64, f64)) -> String, range: impl Fn(f64, f64) -> String) -> Option<String> {
    let first = one(*values.first()?);
    if values.iter().all(|value| one(*value) == first) {
        return Some(first);
    }
    let low = values.iter().map(|(x, y)| x.min(*y)).fold(f64::INFINITY, f64::min);
    let high = values.iter().map(|(x, y)| x.max(*y)).fold(f64::NEG_INFINITY, f64::max);
    Some(range(low, high))
}

/// "3, 5, 7": each page of `uses` once, in page order; past [`SHOWN_PAGES`], how many more.
fn pages_text(uses: &[Use]) -> String {
    let mut pages: Vec<&str> = Vec::new();
    for used in uses {
        if !pages.contains(&used.page.as_str()) {
            pages.push(&used.page);
        }
    }
    let shown = pages.iter().take(SHOWN_PAGES).copied().collect::<Vec<_>>().join(", ");
    if pages.len() > SHOWN_PAGES { format!("{shown} +{}", pages.len() - SHOWN_PAGES) } else { shown }
}

/// The format in words (an i18n key), for the short name `links.list` gives.
fn type_words(short: &str) -> Option<&'static str> {
    Some(match short {
        "PNG" => "PNG image",
        "JPEG" => "JPEG image",
        "TIFF" => "TIFF image",
        "GIF" => "GIF image",
        "BMP" => "BMP image",
        "WebP" => "WebP image",
        "HEIC" => "HEIC image",
        "PSD" => "PSD image",
        "SVG" => "SVG image",
        "EPS" => "EPS image",
        "PDF" => "PDF document",
        _ => return None,
    })
}

/// What Link Info shows for the row `key`, made from its `links.list` value `value`: the link's own fields first, without a
/// title. The Image values of a group are its
/// graphic's, its scale and effective resolution the range over its placements.
pub(crate) fn groups(value: &Value, key: LinkKey, lang: &str) -> Vec<MetadataGroup> {
    if !key.names_file() {
        return content_groups(value, key, lang);
    }
    let status = LinkStatus::of(value);
    let row = |name: &str, value: Option<String>| {
        let value = value.filter(|value| !value.is_empty()).unwrap_or_else(|| NO_VALUE.to_owned());
        MetadataRow::new(tr_context(lang, name, "links"), value)
    };
    let group = |title: &str, rows: Vec<MetadataRow>| MetadataGroup::new(tr(lang, title), rows);
    let file = text(&value["name"]);
    let words = Some(tr(lang, status.words()).to_owned());
    // An embedded graphic may keep the path it can be unembedded to; it follows no file while it is embedded.
    let path = (status != LinkStatus::Embedded).then(|| text(&value["path"]));
    let size = value["bytes"].as_u64().map(size_text);
    let modified = value["modifiedAt"].as_i64().map(time_text);
    if matches!(key, LinkKey::Story(_) | LinkKey::PageStory(..)) {
        let rows = vec![row("Name", Some(file)), row("Status", words), row("Path", path), row("Size", size), row("Last Modified", modified)];
        return vec![MetadataGroup::new("", rows)];
    }

    let mut uses = uses_of(value, lang);
    if let LinkKey::Item(item) = key {
        uses.retain(|used| used.id == Some(item));
    }
    let short = text(&value["type"]);
    let kind = type_words(&short).map_or_else(|| tr(lang, "{type} file").replace("{type}", &short), |words| tr(lang, words).to_owned());
    let named = match uses.as_slice() {
        [only] if !only.name.is_empty() && only.name != file => Some(only.name.clone()),
        _ => None,
    };
    let mut link = Vec::new();
    // An object with a name of its own shows under it: its file has a line too.
    if let Some(name) = named {
        link.push(row("Name", Some(name)));
        link.push(row("File", Some(file)));
    } else {
        link.push(row("Name", Some(file)));
    }
    link.extend([
        row("Status", words),
        row("Path", path),
        row("Type", (!short.is_empty()).then_some(kind)),
        row("Size", size),
        row("Created", value["createdAt"].as_i64().map(time_text)),
        row("Last Modified", modified),
    ]);
    if !uses.is_empty() && uses.iter().all(|used| used.anchored) {
        link.push(row("Anchored", Some(tr(lang, "Yes").to_owned())));
    }
    if uses.len() > 1 {
        link.push(row("Page", Some(pages_text(&uses))));
    }

    let mut image = Vec::new();
    if let Some(drawn) = eps::drawn(value, lang) {
        image.push(row("Artwork", Some(drawn.text)));
        let fonts = eps::replaced_fonts(value, lang);
        if !fonts.is_empty() {
            image.push(row("Fonts", Some(fonts.join("; "))));
        }
        let warnings = eps::other_warnings(value);
        if !warnings.is_empty() {
            image.push(row("Warnings", Some(warnings.join(" "))));
        }
    }
    if matches!(short.as_str(), "PDF" | "SVG") || eps::is_vector(value) {
        image.push(row("Resolution", Some(tr(lang, "Vector: no resolution").to_owned())));
    } else {
        let pixels = pair(&value["pixels"]).map(|(w, h)| format!("{w} × {h} px"));
        // A file without a profile says so; one not read yet says nothing.
        let profile = match value.get("profile") {
            None => None,
            Some(Value::Null) => Some(tr(lang, "None").to_owned()),
            Some(profile) => Some(text(profile)),
        };
        let ppi = |ppi: (f64, f64)| format!("{} ppi", ppi_text(ppi));
        let effective: Vec<(f64, f64)> = uses.iter().filter_map(|used| used.ppi).collect();
        let mut shown = over_uses(&effective, ppi, |low, high| format!("{low:.0}–{high:.0} ppi"));
        // The table has no tone for a value: the words flag it, as the column's icon does.
        if effective.iter().any(|(x, y)| x.min(*y) < LOW_PPI) {
            shown = shown.map(|text| format!("{text} · {}", tr(lang, "Low resolution")));
        }
        image.extend([
            row("Pixel Size", pixels),
            row("Color Space", Some(text(&value["colorSpace"]))),
            row("Profile", profile),
            row("Actual PPI", pair(&value["actualPpi"]).map(ppi)),
            row("Effective PPI", shown),
        ]);
    }
    let scales: Vec<(f64, f64)> = uses.iter().filter_map(|used| used.scale).collect();
    image.push(row("Scale", over_uses(&scales, scale_text, |low, high| format!("{} – {}", percent(low), percent(high)))));
    if short == "PDF" {
        let crop = value["pdfCrop"].as_str().map(|name| tr(lang, crate::dialogs::graphic_import::crop_label(name)).to_owned());
        image.push(row("PDF Page", value["pdfPage"].as_u64().map(|page| page.to_string())));
        image.push(row("PDF Crop", crop));
    }
    let mut groups = vec![MetadataGroup::new("", link), group("Image", image)];

    let recorded = &value["metadata"];
    let keywords: Vec<&str> = recorded["keywords"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let metadata: Vec<MetadataRow> = [
        ("Title", text(&recorded["title"])),
        ("Creator", text(&recorded["creator"])),
        ("Description", text(&recorded["description"])),
        ("Copyright", text(&recorded["copyright"])),
        ("Date Created", text(&recorded["dateCreated"])),
        ("Keywords", keywords.join(", ")),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(name, value)| row(name, Some(value)))
    .collect();
    if !metadata.is_empty() {
        groups.push(group("Metadata", metadata));
    }
    groups
}

#[cfg(test)]
mod tests {
    use designcraft_doc::{AssetId, ItemId, StoryId};
    use serde_json::json;

    use super::*;

    /// The value of field `name` in the groups of `row`, whatever group it is in.
    fn field(groups: &[MetadataGroup], name: &str) -> Option<String> {
        groups.iter().flat_map(|group| &group.rows).find(|row| row.name == name).map(|row| row.value.clone())
    }

    #[test]
    fn each_kind_of_row_shows_its_own_values_and_a_dash_for_what_is_not_known() {
        let asset = LinkKey::Asset(AssetId(1));
        let placement = |id: u64, page: &str, index: u64, ppi: f64, scale: f64| json!({"id": id, "name": "", "page": page, "pageIndex": index, "ppi": ppi, "scale": [scale, scale], "anchored": false});
        let bitmap = json!({"asset": 1, "name": "big.jpg", "path": "/job/big.jpg", "status": "ok", "type": "JPEG", "bytes": 980,
            "modifiedAt": 1_700_000_000_000_i64, "createdAt": null, "pixels": [1200, 800], "colorSpace": "RGB", "profile": null,
            "actualPpi": [300, 300], "metadata": {"title": "Harbour", "keywords": ["sea", "dawn"]},
            "uses": [{"id": 11, "name": "Hero", "page": "2", "pageIndex": 1, "ppi": 600.0, "ppiY": 300.0, "scale": [0.5, 1.0], "anchored": true}]});
        let mut group = bitmap.clone();
        group["uses"] = json!([
            placement(21, "7", 6, 144.0, 0.5),
            placement(22, "3", 2, 72.0, 1.0),
            placement(23, "3", 2, 72.0, 1.0),
            placement(24, "8", 7, 72.0, 1.0),
            placement(25, "9", 8, 72.0, 1.0),
            placement(26, "10", 9, 72.0, 1.0),
            placement(27, "11", 10, 72.0, 1.0),
            placement(28, "12", 11, 72.0, 1.0),
        ]);
        let mut missing = bitmap.clone();
        missing["status"] = json!("missing");
        let unread = json!({"asset": 1, "name": "new.tif", "path": "/job/new.tif", "status": "ok", "type": "TIFF", "bytes": null, "modifiedAt": null,
            "pixels": [10, 10], "uses": [placement(11, "1", 0, 72.0, 1.0)]});
        // It keeps the path it can be unembedded to.
        let embedded = json!({"asset": 1, "name": "scan.xyz", "path": "/old/scan.xyz", "status": "embedded", "type": "XYZ", "uses": []});
        let vector = json!({"asset": 1, "name": "v.pdf", "path": "/job/v.pdf", "status": "ok", "type": "PDF", "pdfPage": 4, "pdfCrop": "trim",
            "actualPpi": null, "uses": [{"id": 11, "ppi": null, "scale": [1.0, 1.0]}]});
        let story =
            json!({"story": 5, "name": "text.txt", "path": "/job/text.txt", "status": "modified", "type": "Text", "bytes": 12_000, "uses": []});

        type Expected<'a> = &'a [(&'a str, Option<&'a str>)];
        let cases: [(&str, &Value, LinkKey, Expected<'_>); 8] = [
            (
                "one placement",
                &bitmap,
                asset,
                &[
                    ("Name", Some("Hero")),
                    ("File", Some("big.jpg")),
                    ("Path", Some("/job/big.jpg")),
                    ("Type", Some("JPEG image")),
                    ("Size", Some("980 B")),
                    ("Created", Some("—")),
                    ("Anchored", Some("Yes")),
                    ("Page", None),
                    ("Pixel Size", Some("1200 × 800 px")),
                    ("Profile", Some("None")),
                    ("Actual PPI", Some("300 ppi")),
                    ("Effective PPI", Some("600 × 300 ppi")),
                    ("Scale", Some("50 % × 100 %")),
                    ("PDF Page", None),
                    ("Title", Some("Harbour")),
                    ("Creator", None),
                    ("Keywords", Some("sea, dawn")),
                ],
            ),
            (
                "a group",
                &group,
                asset,
                &[
                    ("Name", Some("big.jpg")),
                    ("File", None),
                    ("Effective PPI", Some("72–144 ppi · Low resolution")),
                    ("Page", Some("3, 7, 8, 9, 10, 11 +1")),
                    ("Anchored", None),
                ],
            ),
            (
                "one of the group",
                &group,
                LinkKey::Item(ItemId(21)),
                &[("Effective PPI", Some("144 ppi · Low resolution")), ("Scale", Some("50 %")), ("Page", None)],
            ),
            ("a missing file", &missing, asset, &[("Status", Some("Missing")), ("Path", Some("/job/big.jpg")), ("Size", Some("980 B"))]),
            (
                "bytes not in memory yet",
                &unread,
                asset,
                &[
                    ("Color Space", Some("—")),
                    ("Profile", Some("—")),
                    ("Actual PPI", Some("—")),
                    ("Size", Some("—")),
                    ("Effective PPI", Some("72 ppi · Low resolution")),
                ],
            ),
            ("embedded", &embedded, asset, &[("Path", Some("—")), ("Type", Some("XYZ file")), ("Scale", Some("—"))]),
            (
                "vector",
                &vector,
                asset,
                &[
                    ("Type", Some("PDF document")),
                    ("Resolution", Some("Vector: no resolution")),
                    ("Actual PPI", None),
                    ("Effective PPI", None),
                    ("PDF Page", Some("4")),
                    ("PDF Crop", Some("Trim")),
                ],
            ),
            (
                "linked text",
                &story,
                LinkKey::Story(StoryId(5)),
                &[("Name", Some("text.txt")), ("Status", Some("Modified")), ("Size", Some("12 KB")), ("Type", None), ("Scale", None)],
            ),
        ];
        for (case, value, key, expected) in cases {
            let shown = groups(value, key, "");
            for (name, wanted) in expected {
                assert_eq!(field(&shown, name).as_deref(), *wanted, "{case}: {name}");
            }
            assert!(shown[0].name.is_empty() && shown[0].rows[0].name == "Name", "{case}: the name comes first, under no title");
        }
    }
}
