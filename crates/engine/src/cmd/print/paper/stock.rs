//! Which paper a job's sheets are, what of it the printer can print on, and how the printer is told.

use designcraft_pdf::sheets::{Paper, Tile};
use serde_json::Value;

use super::super::layout::{self, PrintPaper};
use super::{PaperKey, SheetKeys};
use crate::Result;
use crate::cmd::{bad, str_param};

/// Unprintable edges in points: left, top, right, bottom.
type Margins = [f64; 4];

/// Whether the job's printer may be asked about its papers, which may take a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::cmd::print) enum Ask {
    Printer,
    Nobody,
}

/// The paper of a job.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stock {
    pub(super) paper: Paper,
    /// What to call it.
    pub(super) name: Option<String>,
    /// `None`: not known.
    pub(super) margins: Option<Margins>,
    /// The printer's key for it, to send with the job.
    pub(super) media: Option<String>,
    /// The printer prints on this paper, by its key or by the size of the sheets; else on its own, whatever that is.
    pub(super) told: bool,
}

/// What the printer of a job makes of a paper size.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Answer {
    /// It prints on that paper. It doesn't when it can't be told: the queue has no name, or doesn't say what it has.
    pub(super) told: bool,
    /// Its key for the paper; none when it takes the paper from the size of the sheets.
    pub(super) key: Option<String>,
    /// The edges of the paper it can't print on, when it says.
    pub(super) margins: Option<Margins>,
}

impl Stock {
    /// The paper `keys` name for the job `p`, `None` when it is the printer's own and nobody may ask for its size. The
    /// answer about a custom paper comes from [`tell`](Self::tell), once its size is known.
    pub(super) fn find(id: &str, p: &Value, keys: &SheetKeys, ask: Ask, backend: Option<craft_print::Backend>) -> Result<Option<Self>> {
        match &keys.paper {
            PaperKey::Printer => Self::of_printer(id, p, keys, ask),
            PaperKey::Named(size) => {
                let area = [size.width, size.height];
                let mut stock = Stock { paper: Paper::Size(area), name: Some(size.name.to_owned()), margins: None, media: None, told: true };
                if ask == Ask::Printer {
                    stock.tell(answer(id, p, size.name, area, backend)?);
                }
                if let Some(given) = given_margins(id, p, area)? {
                    stock.margins = Some(given);
                }
                Ok(Some(stock))
            }
            PaperKey::Custom(custom) => {
                let margins = layout::given_margins(id, p)?;
                Ok(Some(Stock { paper: Paper::Custom(custom.clone()), name: Some("Custom".to_owned()), margins, media: None, told: true }))
            }
        }
    }

    fn of_printer(id: &str, p: &Value, keys: &SheetKeys, ask: Ask) -> Result<Option<Self>> {
        let named = str_param(p, "printer").is_some_and(|name| !name.trim().is_empty());
        if ask == Ask::Nobody && named && p.get("paperSize").is_none_or(Value::is_null) {
            return Ok(None);
        }
        if let Some(PrintPaper { width, height, label, margins }) = layout::paper(id, p)? {
            return Ok(Some(Stock { paper: Paper::Size([width, height]), name: label, margins, media: None, told: true }));
        }
        // On paper of the page's own size there would be nothing to tile.
        if keys.tile != Tile::Off {
            return Err(bad(id, "`tile` needs a paper size: name one in `paper`, or a printer that says which paper it has"));
        }
        // The size of the sheets is a guess, so the printer still fits them on its paper.
        Ok(Some(Stock { paper: Paper::Page, name: None, margins: None, media: None, told: false }))
    }

    /// Takes the printer's answer about the paper.
    pub(super) fn tell(&mut self, answer: Answer) {
        self.told = answer.told;
        self.media = answer.key;
        self.margins = self.margins.or(answer.margins);
    }
}

/// The margins `p` gives for a paper of `size`, refused when they leave nothing of it.
fn given_margins(id: &str, p: &Value, [width, height]: [f64; 2]) -> Result<Option<Margins>> {
    let margins = layout::given_margins(id, p)?;
    if margins.is_some() && (PrintPaper { width, height, label: None, margins }).printable().is_none() {
        return Err(bad(id, layout::NO_PRINTABLE));
    }
    Ok(margins)
}

/// What the printer of the job `p` makes of the paper `name` of `size` points. A paper it doesn't have, and a `media` of
/// another size, are refused.
#[cfg(unix)]
pub(super) fn answer(id: &str, p: &Value, name: &str, size: [f64; 2], backend: Option<craft_print::Backend>) -> Result<Answer> {
    let printer = str_param(p, "printer").filter(|name| !name.trim().is_empty());
    let (Some(printer), Some(craft_print::Backend::Cups)) = (printer, backend) else { return Ok(Answer::default()) };
    let catalog = craft_print::cups::media_catalog(printer);
    let Some(key) = offered(id, &catalog, name, size, str_param(p, "media"))? else { return Ok(Answer::default()) };
    let known = catalog.sizes.iter().find(|size| size.key == key);
    let margins = known.and_then(|size| craft_print::cups::paper_margins(printer, &key, size.width, size.height));
    Ok(Answer { told: true, key: Some(key), margins: margins.map(|[left, bottom, right, top]| [left, top, right, bottom]) })
}

/// On Windows craft-print picks the printer's paper of the size the first sheet has, and refuses a job for which it has
/// none.
#[cfg(not(unix))]
pub(super) fn answer(_: &str, _: &Value, _: &str, _: [f64; 2], backend: Option<craft_print::Backend>) -> Result<Answer> {
    Ok(Answer { told: backend.is_some(), ..Answer::default() })
}

/// The key under which the queue with `catalog` has the paper `name` of `size` points, or `media` when the job gives it;
/// `None` when the queue lists nothing.
#[cfg(unix)]
pub(super) fn offered(
    id: &str,
    catalog: &craft_print::cups::MediaCatalog,
    name: &str,
    size: [f64; 2],
    media: Option<&str>,
) -> Result<Option<String>> {
    let same = |paper: &&craft_print::cups::MediaSize| {
        let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
        (near(paper.width, size[0]) && near(paper.height, size[1])) || (near(paper.width, size[1]) && near(paper.height, size[0]))
    };
    if let Some(media) = media {
        let paper = catalog.sizes.iter().find(|paper| paper.key == media);
        let paper = paper.ok_or_else(|| bad(id, "`media`: the selected printer does not advertise this paper"))?;
        return if same(&paper) { Ok(Some(media.to_owned())) } else { Err(bad(id, "`media` and `paper` name different sizes")) };
    }
    // A queue that lists nothing has been unreachable or keeps it to itself.
    if catalog.sizes.is_empty() && catalog.custom_ranges.is_empty() {
        return Ok(None);
    }
    // Several forms may share a size (borderless, small, envelope feed): the one with the paper's own name is the plain one.
    let plain = |text: &str| text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    let named = catalog.sizes.iter().filter(same).find(|paper| [&paper.key, &paper.label].iter().any(|text| plain(text) == plain(name)));
    let key = named.or_else(|| catalog.sizes.iter().find(same)).map(|paper| paper.key.clone());
    let [width, height] = size;
    let custom = || catalog.custom_media(width, height).or_else(|| catalog.custom_media(height, width));
    key.or_else(custom).map(Some).ok_or_else(|| bad(id, format!("`paper`: the printer does not offer {name}")))
}
