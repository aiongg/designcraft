use craft_psd::descriptor::{Descriptor, UnicodeString, VersionedDescriptor};
use craft_psd::metadata::{MetadataItem, write_shmd};
use craft_psd::{GroupSpec, ImageResource, LayerSpec, PixelData, PsdBuilder, TaggedBlock};
use designcraft_doc::{Item, ItemId};

use super::*;
use crate::Session;
use crate::cmd::file::base64_encode;
use crate::cmd::pdflayers::tests::two_layer_pdf;

/// The comps that [`psd`] gives a file which has any.
pub(crate) const COMPS: [&str; 3] = ["Web", "Print", "Web"];

/// A layer for [`psd`].
#[derive(Clone, Copy)]
pub(crate) struct Made {
    pub name: &'static str,
    pub visible: bool,
    /// With a shadow, which isn't drawn.
    pub shadow: bool,
    /// Whether each of [`COMPS`] shows it.
    pub comps: Option<[bool; 3]>,
}

impl Made {
    pub(crate) fn new(name: &'static str) -> Self {
        Self { name, visible: true, shadow: false, comps: None }
    }

    /// The layer, eight pixels square in a colour of `shade`.
    fn spec(self, shade: u8) -> LayerSpec {
        use craft_psd::descriptor::Value;
        let mut extra_blocks = Vec::new();
        if self.shadow {
            let shadow = Value::Descriptor(Descriptor::new("null").with("enab", Value::Boolean(true)));
            let mut data = 0u32.to_be_bytes().to_vec();
            data.extend(VersionedDescriptor::new(Descriptor::new("null").with("DrSh", shadow)).to_bytes());
            extra_blocks.push(TaggedBlock::new(*b"lfx2", data));
        }
        if let Some(comps) = self.comps {
            let setting = |(id, shown): (i32, bool)| {
                let list = Value::List(vec![Value::Integer(id)]);
                Value::Descriptor(Descriptor::new("null").with("enab", Value::Boolean(shown)).with("compList", list))
            };
            let settings = (1..).zip(comps).map(setting).collect();
            let settings = VersionedDescriptor::new(Descriptor::new("null").with("layerSettings", Value::List(settings))).to_bytes();
            extra_blocks.push(TaggedBlock::new(*b"shmd", write_shmd(&[MetadataItem::new(*b"cmls", settings)])));
        }
        let pixels = PixelData::Rgba8([shade, 90, 160, 255].repeat(64));
        LayerSpec { visible: self.visible, extra_blocks, ..LayerSpec::new(self.name, 0, 0, 8, 8, pixels) }
    }
}

/// A PSD of `layers`, the top one first, with [`COMPS`] when a layer says what they show.
pub(crate) fn psd(layers: &[Made]) -> Vec<u8> {
    use craft_psd::descriptor::Value;
    let mut b = PsdBuilder::new(8, 8);
    if layers.iter().any(|layer| layer.comps.is_some()) {
        let comp = |(id, name): (i32, &str)| {
            let comp = Descriptor::new("Comp").with("Nm  ", Value::Text(UnicodeString::new_nul(name)));
            Value::Descriptor(comp.with("compID", Value::Integer(id)).with("capturedInfo", Value::Integer(1)))
        };
        let list = Descriptor::new("CompList").with("list", Value::List((1..).zip(COMPS).map(comp).collect()));
        b = b.resource(ImageResource::new(1065, VersionedDescriptor::new(list).to_bytes()));
    }
    for (layer, shade) in layers.iter().rev().zip((0..=250).step_by(20)) {
        b.push_layer(layer.spec(shade));
    }
    b.to_bytes().unwrap()
}

/// Notes (hidden), Shadow, Logo and Background, with comps that show other layers than the file does.
pub(crate) fn poster() -> Vec<u8> {
    psd(&[
        Made { visible: false, comps: Some([true, false, false]), ..Made::new("Notes") },
        Made { shadow: true, comps: Some([false, true, false]), ..Made::new("Shadow") },
        Made { comps: Some([true, false, false]), ..Made::new("Logo") },
        Made { comps: Some([true, true, false]), ..Made::new("Background") },
    ])
}

/// Two layers can share a name while the PDF shows only one of them: hiding or showing both is a choice of its own, and
/// leaving both alone is none.
#[test]
fn layers_of_one_name_change_together_in_a_pdf() {
    let layer = |name: &str, visible| FileLayer { key: name.into(), name: name.into(), depth: 0, visible };
    let layers = vec![layer("Notes", true), layer("Notes", false), layer("Art", true)];
    let file = FileLayers { layers, problem: None, source: Source::Other, comps: OnceCell::new() };
    let after = |current: Option<&[String]>, name: &str, shown| {
        let changes = LayerChanges { by_name: BTreeMap::from([(name.to_string(), shown)]), ..LayerChanges::default() };
        file.hidden_after(&file.shown(current), &changes)
    };
    let both = vec!["Notes".to_string()];
    assert_eq!(after(None, "Notes", false), Some(both.clone()));
    assert_eq!(after(None, "Notes", true), Some(Vec::new()));
    assert_eq!(after(None, "Art", true), None, "as the file has it");
    assert_eq!(after(Some(both.as_slice()), "Notes", true), Some(Vec::new()));
}

/// A row names one layer by its key, or all of a name; a layer can be called what another one's key is.
#[test]
fn a_row_changes_the_layers_it_names() {
    let mut b = PsdBuilder::new(8, 8);
    b.push_layer(Made::new("Logo#2").spec(10));
    b.begin_group(GroupSpec::new("Art"));
    b.push_layer(Made::new("Logo").spec(60));
    b.end_group().unwrap();
    b.push_layer(Made::new("").spec(80));
    b.push_layer(Made::new("Logo").spec(110));
    b.push_layer(Made::new("Logo").spec(160));
    let file = Rc::new(FileLayers::read(&Arc::new(b.to_bytes().unwrap())));
    let listed: Vec<(&str, usize)> = file.layers().iter().map(|layer| (layer.name.as_str(), layer.depth)).collect();
    assert_eq!(listed, [("Logo", 0), ("Logo", 0), ("", 0), ("Art", 0), ("Logo", 1), ("Logo#2", 0)]);

    let hides = |rows: Value| {
        let choice = LayerChoice { comp: None, changes: Some(LayerChanges::parse(&rows, "test")?) };
        choice.for_file(&file, "test").map(|choice| choice.hidden(None))
    };
    let named = json!({"name": "Logo", "visible": false});
    for (rows, hidden) in [
        (json!([named]), vec!["Logo", "Logo#2", "Art/Logo"]),
        (json!([{"key": "Logo", "visible": false}]), vec!["Logo"]),
        (json!([{"key": "Logo#2", "visible": false}]), vec!["Logo#2"]),
        (json!([{"name": "Logo#2", "visible": false}]), vec!["Logo\\#2"]),
        (json!([{"name": "Logo", "key": "Art/Logo", "visible": false}]), vec!["Art/Logo"]),
        (json!([{"key": "Logo", "visible": true}, named]), vec!["Logo#2", "Art/Logo"]),
        (json!([named, {"name": "Logo", "visible": true}]), vec!["Logo", "Logo#2", "Art/Logo"]),
        (json!([{"name": "", "visible": false}]), vec![""]),
    ] {
        let hidden: Vec<String> = hidden.into_iter().map(str::to_string).collect();
        assert_eq!(hides(rows.clone()).unwrap(), Some(hidden), "{rows}");
    }
    assert_eq!(hides(json!([{"name": "Logo", "visible": true}])).unwrap(), None, "as the file shows them");
    for (rows, reason) in [
        (json!([{"name": "Map", "visible": false}]), "no layer named \"Map\""),
        (json!([{"key": "Logo#4", "visible": false}]), "no layer with the key \"Logo#4\""),
        (json!([{"visible": false}]), "needs a name or a key"),
        (json!([{"key": 2, "visible": false}]), "needs a name or a key"),
        (json!([{"name": "Logo", "visible": false, "depth": 0}]), "no `depth`"),
    ] {
        let e = hides(rows.clone()).unwrap_err().to_string();
        assert!(e.contains(reason), "{rows}: {e}");
    }
    let only = |entry: &str| file.hiding_only(&[entry.to_string()], "test").unwrap().unwrap();
    assert_eq!((only("Logo"), only("Art/Logo")), (vec!["Logo".to_string()], vec!["Art/Logo".to_string()]), "a key before a name");
}

/// A small file can ask for gigabytes of keys: its comps are refused, and the rest of what it holds is still listed.
#[test]
fn a_list_of_comps_repeats_no_more_keys_than_fit() {
    use craft_psd::descriptor::Value as Field;
    let listed = |comps: i32| {
        let comp = |id| {
            let comp = Descriptor::new("Comp").with("Nm  ", Field::Text(UnicodeString::new_nul("Comp")));
            Field::Descriptor(comp.with("compID", Field::Integer(id)).with("capturedInfo", Field::Integer(1)))
        };
        let list = Descriptor::new("CompList").with("list", Field::List((1..=comps).map(comp).collect()));
        let mut b = PsdBuilder::new(8, 8).resource(ImageResource::new(1065, VersionedDescriptor::new(list).to_bytes()));
        for _ in 0..80 {
            b.begin_group(GroupSpec::new("g".repeat(250)));
        }
        for _ in 0..10 {
            b.push_layer(LayerSpec { visible: false, ..LayerSpec::new("a", 0, 0, 0, 0, PixelData::Rgba8(Vec::new())) });
        }
        for _ in 0..80 {
            b.end_group().unwrap();
        }
        let bytes = b.to_bytes().unwrap();
        assert!(bytes.len() < 1 << 20);
        Session::new().execute("import.inspect", &json!({"base64": base64_encode(&bytes), "name": "deep.psd"})).unwrap()
    };
    let few = listed(2);
    assert_eq!(few["comps"][1]["hidden"].as_array().map(Vec::len), Some(10));
    let many = listed(200);
    assert_eq!((&many["comps"], &many["warnings"]), (&json!([]), &json!([NO_COMPS_READ])));
    assert_eq!((many["layers"].as_array().map(Vec::len), &many["pages"]), (Some(90), &json!(1)));
}

fn place(s: &mut Session, bytes: &[u8], name: &str) -> u64 {
    s.execute("file.place", &json!({"base64": base64_encode(bytes), "name": name, "x": 0, "y": 0})).unwrap()["id"].as_u64().unwrap()
}

fn item(s: &Session, id: u64) -> &Item {
    s.doc().unwrap().doc.item(ItemId(id)).unwrap()
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// The layers of a placed PSD are listed with its comps, hidden, shown as a comp has them and put back, each in one undo
/// step; what can't be drawn exactly is said only while the choice differs from the file.
#[test]
fn the_layers_of_a_placed_psd_are_chosen() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let id = place(&mut s, &poster(), "poster.psd");
    let list = |s: &mut Session| s.execute("object.graphicLayers", &json!({"ids": [id]})).unwrap();
    let shown = |s: &mut Session| -> Vec<bool> {
        let r = list(s);
        r["layers"].as_array().unwrap().iter().map(|layer| layer["visible"].as_bool().unwrap()).collect()
    };
    let first = list(&mut s);
    let named = |rows: &str| first[rows].as_array().unwrap().iter().map(|row| row["name"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!((named("layers"), named("comps")), (vec!["Notes", "Shadow", "Logo", "Background"], COMPS.to_vec()));
    assert_eq!(first["comps"][1]["hidden"], json!(["Notes", "Logo"]));
    assert_eq!((shown(&mut s), first["approximate"].clone(), first["approximated"].clone()), (vec![false, true, true, true], json!(false), json!(0)));

    let before = steps(&s);
    let r = s.execute("object.layerOptions", &json!({"ids": [id], "layers": [{"name": "Logo", "visible": false}]})).unwrap();
    assert_eq!(r, json!({"ids": [id], "approximate": true, "approximated": 1}));
    assert_eq!((shown(&mut s), steps(&s)), (vec![false, true, false, true], before + 1));
    assert_eq!(list(&mut s)["approximated"], 1);
    s.execute("object.layerOptions", &json!({"ids": [id], "comp": "Web"})).unwrap();
    assert_eq!((shown(&mut s), steps(&s)), (vec![true, false, true, true], before + 2), "the first comp of that name");
    let changed = json!({"ids": [id], "comp": "Print", "layers": [{"name": "Notes", "visible": true}]});
    s.execute("object.layerOptions", &changed).unwrap();
    assert_eq!(shown(&mut s), [true, true, false, true], "a comp, and a layer changed in it");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(shown(&mut s), [true, false, true, true]);

    // What the file shows is no choice, whichever way it is asked for.
    let as_saved = json!([{"name": "Notes", "visible": false}, {"name": "Shadow", "visible": true}]);
    for mut params in [json!({"layers": as_saved}), json!({"hidden": ["Notes"]}), json!({"hidden": []})] {
        params["ids"] = json!([id]);
        let r = s.execute("object.layerOptions", &params).unwrap();
        assert_eq!((r["approximate"].clone(), item(&s, id).has_pdf_layer_override()), (json!(false), false), "{params}");
        s.execute("object.layerOptions", &json!({"ids": [id], "comp": "Web"})).unwrap();
        assert!(item(&s, id).has_pdf_layer_override());
    }
}

/// One call changes placed PDFs and PSDs, each by the layers and comps it has, or, refused for one of them, none.
#[test]
fn a_mixed_selection_changes_together_or_not_at_all() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let flat = designcraft_images::png_from_rgba(8, 8, [30, 90, 180, 255].repeat(64)).unwrap();
    let (pdf, png) = (place(&mut s, &two_layer_pdf(), "a.pdf"), place(&mut s, &flat, "a.png"));
    let mut lab = craft_psd::PsdFile::from_bytes(&poster()).unwrap();
    lab.header.color_mode = craft_psd::ColorMode::Lab;
    let (psd, lab) = (place(&mut s, &poster(), "a.psd"), place(&mut s, &lab.to_bytes().unwrap(), "lab.psd"));
    let hidden = |s: &Session| [pdf, psd, lab, png].map(|id| item(s, id).pdf_hidden_layers.clone());
    let run = |s: &mut Session, ids: Value, mut params: Value| {
        params["ids"] = ids;
        s.execute("object.layerOptions", &params)
    };

    let before = (hidden(&s), steps(&s));
    let hide = |name: &str| json!({"layers": [{"name": name, "visible": false}]});
    for (ids, params, reason) in [
        (json!([png]), hide("Logo"), "this graphic has no layers"),
        (json!([png]), json!({"comp": "Web"}), "this graphic has no layers"),
        (json!([pdf, psd]), hide("Map"), "no selected graphic has a layer named \"Map\""),
        (json!([pdf, psd]), json!({"comp": "Winter"}), "no selected graphic has a layer comp named \"Winter\""),
        (json!([pdf]), json!({"comp": "Web"}), "no selected graphic has a layer comp named \"Web\""),
        (json!([psd, lab]), hide("Logo"), LayerProblem::Unsupported.text()),
        (json!([psd, lab]), json!({"hidden": ["Logo"]}), LayerProblem::Unsupported.text()),
        (json!([psd]), json!({"comp": "Web", "hidden": ["Logo"]}), "give either"),
    ] {
        let e = run(&mut s, ids.clone(), params.clone()).unwrap_err().to_string();
        assert!(e.contains(reason), "{ids} {params}: {e}");
        assert_eq!((hidden(&s), steps(&s)), before, "{ids} {params}");
    }
    let listed = s.execute("object.graphicLayers", &json!({"ids": [png, lab]})).unwrap();
    assert_eq!((listed["id"].clone(), listed["layers"].as_array().unwrap().len()), (json!(lab), 4));
    assert_eq!(listed["problem"], LayerProblem::Unsupported.text());

    // The header alone: a PSD whose layers can't be read is described only when no other graphic has layers.
    let cut = place(&mut s, &poster()[..30], "cut.psd");
    let r = s.execute("object.graphicLayers", &json!({"ids": [png, cut]})).unwrap();
    let problem = r["problem"].as_str().unwrap().to_string();
    assert_eq!(r, json!({"id": cut, "layers": [], "comps": [], "approximate": false, "approximated": 0, "problem": problem}));
    assert_eq!(s.execute("object.graphicLayers", &json!({"ids": [cut, psd]})).unwrap()["id"], json!(psd));
    assert!(s.execute("object.graphicLayers", &json!({"ids": [png]})).unwrap_err().to_string().contains(NO_LAYERS));
    assert!(run(&mut s, json!([cut]), hide("Logo")).unwrap_err().to_string().contains(&problem));

    let before = (hidden(&s), steps(&s));
    let rows = json!({"layers": [{"name": "Red", "visible": false}, {"name": "Logo", "visible": false}]});
    let r = run(&mut s, json!([png, pdf, psd]), rows).unwrap();
    let keys = |keys: &[&str]| keys.iter().map(|key| key.to_string()).collect::<Vec<_>>();
    assert_eq!((r["ids"].clone(), steps(&s)), (json!([pdf, psd]), before.1 + 1));
    assert_eq!(hidden(&s), [keys(&["Red"]), keys(&["Notes", "Logo"]), keys(&[]), keys(&[])]);
    run(&mut s, json!([pdf, psd]), json!({"hidden": ["Blue", "Shadow"]})).unwrap();
    assert_eq!(hidden(&s), [keys(&["Blue", "Shadow"]), keys(&["Shadow"]), keys(&[]), keys(&[])]);
}

/// The older form gives one list to every graphic. A PSD that has none of the entries, or no layers at all, is left as it
/// is, and `useDefaults` resets it. A list that no graphic has a layer of is refused.
#[test]
fn one_list_of_hidden_layers_changes_only_the_psds_it_names() {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let mut flat = PsdBuilder::new(8, 8);
    flat.composite(PixelData::Rgba8([30, 90, 180, 255].repeat(64)));
    let pdf = place(&mut s, &two_layer_pdf(), "a.pdf");
    let (flat, psd) = (place(&mut s, &flat.to_bytes().unwrap(), "flat.psd"), place(&mut s, &poster(), "a.psd"));
    let choice = |it: &Item| it.has_pdf_layer_override().then(|| it.pdf_hidden_layers.clone());
    let chosen = |s: &Session| [pdf, flat, psd].map(|id| choice(item(s, id)));
    let run = |s: &mut Session, mut params: Value| {
        params["ids"] = json!([pdf, flat, psd]);
        s.execute("object.layerOptions", &params)
    };
    let red = Some(vec!["Red".to_string()]);
    assert_eq!(run(&mut s, json!({"hidden": ["Red"]})).unwrap()["ids"], json!([pdf]));
    assert_eq!(chosen(&s), [red.clone(), None, None]);
    s.execute("object.layerOptions", &json!({"ids": [psd], "hidden": ["Logo"]})).unwrap();
    let logo = Some(vec!["Logo".to_string()]);
    run(&mut s, json!({"hidden": ["Red"]})).unwrap();
    assert_eq!(chosen(&s), [red, None, logo], "a choice of its own stays");
    let e = s.execute("object.layerOptions", &json!({"ids": [flat, psd], "hidden": ["Red"]})).unwrap_err().to_string();
    assert!(e.contains("no selected graphic has a layer named \"Red\""), "{e}");
    run(&mut s, json!({"hidden": [], "useDefaults": false})).unwrap();
    assert_eq!(chosen(&s), [Some(vec![]), None, Some(vec![])], "every layer shown, where there are any");
    run(&mut s, json!({"useDefaults": true})).unwrap();
    assert_eq!(chosen(&s), [None, None, None]);
}
