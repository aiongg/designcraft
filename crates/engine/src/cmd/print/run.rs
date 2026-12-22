//! `file.print`: the PDF of each job, then its submission to the spooler.

use designcraft_doc::Document;
use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use serde_json::json;

#[cfg(not(target_arch = "wasm32"))]
use super::grayscale;
use super::{PageOrder, build_job, color};
use crate::cmd::{bad, export, export_batch};
use crate::{Result, Session};

pub(super) fn print(s: &mut Session, p: &Value) -> Result<Value> {
    #[cfg(target_arch = "wasm32")]
    {
        let p = &export::effective_params(s, "file.print", designcraft_doc::OutputKind::Print, p)?;
        let p = &color::ColorPlan::parse("file.print", p)?.apply(p);
        let page_count = s.doc()?.doc.page_count();
        let opts = export::options(p, page_count)?;
        let order = PageOrder::parse("file.print", p, opts.spreads)?;
        order.apply(opts.pages.as_deref(), page_count)?;
        let _ = build_job("file.print", p, String::new(), craft_print::backend())?;
        Err(bad("file.print", "printing isn't available on the web: export a PDF and print it"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    print_with(s, p, craft_print::submit)
}

#[cfg(windows)]
impl Session {
    /// Attaches settings returned by the native dialog to the next `file.print` command.
    /// The command consumes the settings on every result and uses them only for the chosen queue.
    /// The host clears the staging slot if it does not dispatch the command.
    pub fn stage_print_driver_settings(&mut self, settings: Option<craft_print::DriverSettings>) {
        if let Some(active) = self.active_mut() {
            active.staged_print_driver_settings.0 = settings;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn print_with(
    s: &mut Session,
    p: &Value,
    submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>,
) -> Result<Value> {
    print_with_backend(s, p, craft_print::backend(), submit)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn print_with_backend(
    s: &mut Session,
    p: &Value,
    backend: Option<craft_print::Backend>,
    mut submit: impl FnMut(&[u8], &craft_print::Job) -> std::result::Result<String, craft_print::Error>,
) -> Result<Value> {
    #[cfg(windows)]
    let driver_settings = s.active_mut().and_then(|active| active.staged_print_driver_settings.0.take());
    // After the staged settings are taken, so a refused `preset` consumes them too.
    let p = &export::effective_params(s, "file.print", designcraft_doc::OutputKind::Print, p)?;
    let colors = color::ColorPlan::parse("file.print", p)?;
    let p = &colors.apply(p);
    let d = &s.doc()?.doc;
    let page_count = d.page_count();
    let opts = export::options(p, page_count)?;
    let order = PageOrder::parse("file.print", p, opts.spreads)?;
    let base_job = build_job("file.print", p, d.title.clone(), backend)?;
    #[cfg(unix)]
    if let Some((_, requested)) = base_job.options.iter().find(|(key, _)| key == "media")
        && let Some(printer) = &base_job.printer
        && !craft_print::cups::media_catalog(printer).sizes.iter().any(|paper| paper.key == *requested)
    {
        return Err(bad("file.print", "the selected printer does not advertise this paper"));
    }
    #[cfg(windows)]
    let base_job = {
        let driver_settings = driver_settings.filter(|settings| base_job.printer.as_deref() == Some(settings.printer()));
        craft_print::Job { driver_settings, ..base_job }
    };
    let jobs = jobs(d, p)?;
    let dry = p.get("dryRun").and_then(Value::as_bool).unwrap_or(false);
    let mut out = Value::Null;
    let (mut total_pages, mut total_bytes) = (0usize, 0usize);
    let (mut titles, mut warnings) = (Vec::new(), colors.warnings());
    // Every job's PDF first, so a failing one sends nothing.
    let mut ready = Vec::new();
    for (title, pages) in jobs {
        let base_pages = pages.as_deref().or(opts.pages.as_deref());
        let resolved_pages = order.apply(base_pages, page_count)?;
        let mut job = craft_print::Job { title: title.clone(), ..base_job.clone() };
        // The PDF that Export PDF writes with these settings, on the job's pages, in the job's colours.
        let mut params = p.clone();
        if let (Some(pages), Some(o)) = (&resolved_pages, params.as_object_mut()) {
            o.insert("pages".into(), json!(pages.iter().map(|p| p.saturating_add(1)).collect::<Vec<_>>()));
        }
        let mut pdf = colors.export(s, &params)?;
        if job.grayscale && !dry {
            pdf.bytes = grayscale::convert(&pdf.bytes, &title).map_err(|error| bad("file.print", error.to_string()))?;
            // The pages are neutral now: the driver's grayscale request must not make the job refuse.
            job.grey_pages = true;
        }
        let command = craft_print::command_preview(&job).map_err(|e| bad("file.print", e.to_string()))?;
        total_pages += pdf.pages;
        total_bytes += pdf.bytes.len();
        for w in pdf.warnings {
            if !warnings.contains(&w) {
                warnings.push(w);
            }
        }
        out = json!({"printer": job.printer, "copies": job.copies, "command": command});
        titles.push(title);
        ready.push((pdf.bytes, job));
    }
    let mut submissions = Vec::new();
    if !dry {
        for (pdf, job) in &ready {
            match submit(pdf, job) {
                Ok(receipt) => submissions.push(json!({"title": job.title, "receipt": receipt})),
                Err(error) if submissions.is_empty() => return Err(bad("file.print", error.to_string())),
                Err(error) => {
                    return Err(bad(
                        "file.print",
                        format!("The spooler acknowledged {} of {} jobs before an error: {error}", submissions.len(), ready.len()),
                    ));
                }
            }
        }
    }
    out["pages"] = json!(total_pages);
    out["bytes"] = json!(total_bytes);
    out["warnings"] = json!(warnings);
    out["jobs"] = json!(titles);
    out["submissions"] = json!(submissions);
    out["colour"] = colors.describe(&s.doc()?.doc, &opts);
    Ok(out)
}

/// The jobs `p` asks for: each one's title and its 0-based pages (`None`: the pages `p` names). `layouts` prints their
/// pages, in one job or a job each.
pub(super) fn jobs(d: &Document, p: &Value) -> Result<Vec<(String, Option<Vec<usize>>)>> {
    Ok(match p.get("layouts") {
        None | Some(Value::Null) => vec![(d.title.clone(), None)],
        Some(v) => {
            let names: Vec<String> = serde_json::from_value(v.clone()).map_err(|_| bad("file.print", "`layouts` is a list of layout names"))?;
            let groups = export_batch::layout_pages("file.print", d, &names)?;
            if p.get("separateJobs").and_then(Value::as_bool).unwrap_or(false) {
                groups.into_iter().map(|(name, pages)| (format!("{} - {name}", d.title), Some(pages))).collect()
            } else {
                vec![(d.title.clone(), Some(groups.into_iter().flat_map(|(_, p)| p).collect()))]
            }
        }
    })
}
