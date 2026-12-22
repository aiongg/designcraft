//! Printing in parts for a printer short of memory: `pagesPerJob` and the job-size warning.

use std::ops::RangeInclusive;

#[cfg(not(target_arch = "wasm32"))]
use designcraft_doc::Document;
use serde_json::Value;

use super::{bitmap, build_job, color::ColorMode};
use crate::Result;
use crate::cmd::bad;

/// `pagesPerJob`'s range.
pub const PAGES_PER_JOB: RangeInclusive<usize> = 1..=999;

/// A job larger than this gets a warning.
#[cfg(not(target_arch = "wasm32"))]
const LARGE_JOB: usize = 64 << 20;

/// The most pages one job may hold, `None` for no limit.
pub(crate) fn pages_per_job(id: &str, p: &Value) -> Result<Option<usize>> {
    match p.get("pagesPerJob") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .or_else(|| v.as_f64().filter(|n| n.fract() == 0.0 && *n >= 0.0).map(|n| n as u64))
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| PAGES_PER_JOB.contains(n))
            .map(Some)
            .ok_or_else(|| bad(id, format!("`pagesPerJob` is a whole number from {} to {}", PAGES_PER_JOB.start(), PAGES_PER_JOB.end()))),
    }
}

/// Refuses page groups with copies that must come out as whole sets.
pub(crate) fn check_copies(id: &str, per_job: Option<usize>, job: &craft_print::Job) -> Result<()> {
    if per_job.is_some() && job.copies > 1 && job.collate {
        return Err(bad(id, "`pagesPerJob` can't be combined with several collated copies; the sets would interleave"));
    }
    Ok(())
}

/// Refuses the bitmap and page-group settings in `p` that `file.print` would refuse, also for its
/// copies and colours, for the Print dialog.
pub fn check_print_parts(p: &Value) -> Result<()> {
    const ID: &str = "file.print";
    if bitmap::resolution(ID, p)?.is_some() {
        bitmap::check_mode(ID, ColorMode::resolve(ID, p)?)?;
    }
    check_copies(ID, pages_per_job(ID, p)?, &build_job(ID, p, String::new(), None)?)
}

/// The pages of `pages` (0-based, in print order) on each sheet: one, or with `spreads` those of
/// one spread, which prints once, where the first of them comes.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn sheets(d: &Document, pages: &[usize], spreads: bool) -> Vec<Vec<usize>> {
    if !spreads {
        return pages.iter().map(|&page| vec![page]).collect();
    }
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut at = std::collections::HashMap::new();
    for &page in pages {
        let sheet = *at.entry(d.page_loc(page).map(|(spread, _)| spread)).or_insert(out.len());
        match out.get_mut(sheet) {
            Some(on_it) => on_it.push(page),
            None => out.push(vec![page]),
        }
    }
    out
}

/// The jobs that print `pages` with at most `per_job` pages each, in print order, titled after
/// `title` and the pages they hold; a spread stays whole, also when it alone has more pages. One
/// job, as given, when all fit.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn split(
    d: &Document,
    title: String,
    pages: Option<Vec<usize>>,
    per_job: Option<usize>,
    spreads: bool,
) -> Vec<(String, Option<Vec<usize>>)> {
    let Some(limit) = per_job else { return vec![(title, pages)] };
    let all = pages.clone().unwrap_or_else(|| (0..d.page_count()).collect());
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for sheet in sheets(d, &all, spreads) {
        match groups.last_mut() {
            Some(group) if group.len() + sheet.len() <= limit => group.extend(sheet),
            _ => groups.push(sheet),
        }
    }
    if groups.len() < 2 {
        return vec![(title, pages)];
    }
    let name = |page: Option<&usize>| page.map(|&page| d.page_name(page)).unwrap_or_default();
    groups
        .into_iter()
        .map(|group| {
            let range = match group.len() {
                1 => format!("page {}", name(group.first())),
                _ => format!("pages {} to {}", name(group.first()), name(group.last())),
            };
            (format!("{title} ({range})"), Some(group))
        })
        .collect()
}

/// How many characters of a job's title the Windows queue shows.
#[cfg(not(target_arch = "wasm32"))]
const SHOWN_TITLE: usize = 100;

/// Tells the jobs apart when a queue would show two with the same title, as when two sections both start at page 1 or a
/// long title pushes the pages out of view: every title then ends in its job's number, within what the queue shows.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn tell_apart(jobs: &mut [(String, Option<Vec<usize>>)]) {
    let shown = |title: &str| title.chars().take(SHOWN_TITLE).collect::<String>();
    let distinct = jobs.iter().map(|(title, _)| shown(title)).collect::<std::collections::HashSet<_>>().len();
    if distinct == jobs.len() {
        return;
    }
    let count = jobs.len();
    for (i, (title, _)) in jobs.iter_mut().enumerate() {
        let number = format!(" - job {} of {count}", i + 1);
        let kept: String = title.chars().take(SHOWN_TITLE.saturating_sub(number.len())).collect();
        *title = kept.trim_end().to_owned() + &number;
    }
}

/// The warning for the largest job of a print, `bytes` long and one of `jobs`.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn size_warning(bytes: usize, jobs: usize) -> Option<String> {
    let job = if jobs > 1 { "The largest job" } else { "This job" };
    (bytes > LARGE_JOB).then(|| {
        format!(
            "{job} is {} MB. If the printer stops or leaves out graphics, print fewer pages at a time, lower Output Resolution or set Send Data to Optimized Subsampling.",
            bytes >> 20
        )
    })
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests {
    use super::*;
    use designcraft_doc::build::NewDocument;

    /// The Windows queue shows 100 characters of a title: the job's number is among them, whatever the title's length and
    /// alphabet, and titles that differ within them stay.
    #[test]
    fn jobs_are_told_apart_within_what_a_queue_shows() {
        for length in [0, 10, 80, 99, 100, 101, 400] {
            let title = "é".repeat(length);
            let mut jobs: Vec<_> = (1..=12).map(|page| (format!("{title} (page {page})"), None)).collect();
            let before = jobs.clone();
            tell_apart(&mut jobs);
            let shown: std::collections::HashSet<String> = jobs.iter().map(|(title, _)| title.chars().take(100).collect()).collect();
            assert_eq!(shown.len(), jobs.len(), "{length}: {jobs:?}");
            assert!(length > 80 || jobs == before, "{length}");
        }
    }

    /// Every order and group size against a separate statement of what a split is.
    #[test]
    fn groups_hold_every_sheet_once_in_print_order() {
        for facing_pages in [false, true] {
            let d = Document::new(&NewDocument { pages: 11, facing_pages, ..Default::default() });
            let forward: Vec<usize> = (0..11).collect();
            for pages in [forward.clone(), forward.iter().rev().copied().collect(), vec![4, 1, 9, 2], vec![7]] {
                for spreads in [false, true] {
                    for limit in 1..=12 {
                        let jobs = split(&d, "T".into(), Some(pages.clone()), Some(limit), spreads);
                        let sent: Vec<usize> = jobs.iter().flat_map(|(_, group)| group.clone().unwrap()).collect();
                        let context = format!("{pages:?} spreads {spreads} limit {limit}: {jobs:?}");
                        if spreads {
                            // A spread is on one sheet, so in one job, and all pages are sent.
                            let (mut sorted, mut want) = (sent.clone(), pages.clone());
                            sorted.sort_unstable();
                            want.sort_unstable();
                            assert_eq!(sorted, want, "{context}");
                            for spread in 0..d.spreads.len() {
                                let holding = jobs.iter().filter(|(_, group)| group.iter().flatten().any(|&p| d.page_loc(p).unwrap().0 == spread));
                                assert!(holding.count() <= 1, "{context}");
                            }
                        } else {
                            assert_eq!(sent, pages, "{context}");
                            assert!(jobs.iter().all(|(_, group)| group.as_ref().unwrap().len() <= limit), "{context}");
                            assert_eq!(jobs.len(), pages.len().div_ceil(limit), "{context}");
                        }
                        let titles: std::collections::HashSet<_> = jobs.iter().map(|(title, _)| title).collect();
                        assert_eq!(titles.len(), jobs.len(), "each job can be told apart: {context}");
                    }
                }
            }
        }
    }
}
