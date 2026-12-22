//! Window › Utilities › Background Tasks: the background exports, newest first, with their progress and what can be done with them.

use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Sizing};
use craft_ui_widgets::display::{Progress, Shade, Text};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::list::{List, ListRow};
use designcraft_engine::cmd::{JobInfo, JobState};
use serde_json::json;

use crate::DesignApp;
use crate::export_jobs::{forget, fraction, listed, progress_text};
use crate::list_select::{self, NameSelect};

/// The jobs as the list's source.
struct Jobs(Vec<JobInfo>);

impl craft_behavior::DisplayOrder<u64> for Jobs {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn key(&self, at: usize) -> u64 {
        self.0.get(at).map_or(0, |j| j.id)
    }
    fn index_of(&self, key: &u64) -> Option<usize> {
        self.0.iter().position(|j| j.id == *key)
    }
    fn text(&self, at: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.0.get(at).map(|j| std::borrow::Cow::Borrowed(j.title.as_str()))
    }
}

impl craft_behavior::ItemSource<u64> for Jobs {}

/// What the footer's buttons may do with the `picked` jobs.
#[derive(Debug, PartialEq)]
struct Allowed {
    cancel: bool,
    /// One exported file to show or open.
    file: Option<u64>,
    dismiss: bool,
    details: Option<u64>,
}

impl Allowed {
    fn of(picked: &[&JobInfo]) -> Allowed {
        let one = match picked {
            [one] => Some(*one),
            _ => None,
        };
        let cancellable = |j: &&JobInfo| matches!(j.state, JobState::Queued | JobState::Running) && !j.cancelling;
        Allowed {
            cancel: !picked.is_empty() && picked.iter().all(cancellable),
            file: one.filter(|j| j.state == JobState::Done).map(|j| j.id),
            dismiss: !picked.is_empty() && picked.iter().all(|j| j.state.finished()),
            details: one.filter(|j| j.state.finished()).map(|j| j.id),
        }
    }
}

/// A finished job's line: size, time and warnings, or why it failed.
fn summary(lang: &str, job: &JobInfo) -> Option<String> {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    match job.state {
        JobState::Failed => job.error.clone(),
        JobState::Done => {
            let mut parts = Vec::new();
            if let Some(bytes) = job.bytes {
                parts.push(size(bytes));
            }
            if let (Some(a), Some(b)) = (job.started_at, job.finished_at) {
                parts.push(tr("{n} s").replace("{n}", &format!("{:.0}", (b - a).max(0.0).ceil())));
            }
            match job.warnings.len() {
                0 => {}
                1 => parts.push(tr("1 warning")),
                n => parts.push(tr("{n} warnings").replace("{n}", &n.to_string())),
            }
            Some(parts.join(" · "))
        }
        _ => None,
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / f64::from(1 << 20)),
        n if n >= 1 << 10 => format!("{:.0} KB", n as f64 / 1024.0),
        n => format!("{n} B"),
    }
}

pub fn show(app: &mut DesignApp, ui: &mut egui::Ui) {
    let lang = app.ui.language.clone();
    let tr = |s: &str| crate::i18n::tr(&lang, s).to_owned();
    let jobs = Jobs(listed(app));
    if jobs.0.is_empty() {
        Text::new(tr("No exports have run.")).shade(Shade::Muted).show(ui);
        return;
    }
    let selection = &mut app.exports.selection;
    selection.items.retain(|id| jobs.0.iter().any(|j| j.id == *id));
    list_select::multi(List::<u64>::new(tr("Background Tasks")), &NameSelect::default())
        .id_salt("background_tasks")
        .natural_height(true)
        .sizing(Sizing::FillWidth)
        .header(false)
        .selection(Bind::bound(selection))
        .show_items(ui, &jobs, &mut |key, icx| {
            let Some(job) = jobs.0.iter().find(|j| j.id == *key) else { return ListRow::spacer() };
            let state = progress_text(&lang, job);
            // The state is part of the row's name: it is never told by the bar or a colour alone.
            let row = ListRow::new(job.title.clone()).trailing_named(state.clone(), state.clone()).state(icx.row.clone());
            match summary(&lang, job) {
                Some(line) => row.below(Text::new(line).shade(Shade::Muted), |_| {}),
                None if job.state.finished() => row,
                None => row.below(Progress::new(fraction(job)).label(format!("{}: {state}", job.title)), |_| {}),
            }
        });
    let picked: Vec<&JobInfo> = jobs.0.iter().filter(|j| app.exports.selection.items.contains(&j.id)).collect();
    let ids: Vec<u64> = picked.iter().map(|j| j.id).collect();
    let can = Allowed::of(&picked);
    let opener = app.services.open_path.is_some();
    let finished: Vec<u64> = jobs.0.iter().filter(|j| j.state.finished()).map(|j| j.id).collect();
    Row::new().id_salt("background_tasks_actions").wrap(true).show(ui, |ui, _| {
        let mut button =
            |label: &str, enabled: bool| Button::new(tr(label)).id_salt(("background_tasks", label.to_owned())).enabled(enabled).show(ui).clicked();
        if button("Cancel", can.cancel) {
            for id in &ids {
                if let Err(e) = app.run("file.export.cancel", json!({"id": id})) {
                    app.status(e);
                }
            }
        }
        for (label, open) in [("Reveal in Folder", false), ("Open", true)] {
            if button(label, can.file.is_some() && opener)
                && let Err(e) = app.run("app.exportReveal", json!({"id": can.file, "open": open}))
            {
                app.status(e);
            }
        }
        if button("Show Details", can.details.is_some()) {
            let _ = app.run("app.exportDetails", json!({"id": can.details}));
        }
        if button("Dismiss", can.dismiss) {
            forget(app, &ids);
        }
        if button("Dismiss All Finished", !finished.is_empty()) {
            forget(app, &finished);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cancel and Dismiss act on the whole selection, so one job that can't be cancelled or dismissed disables them.
    #[test]
    fn the_buttons_follow_every_selected_job() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.html").to_string_lossy().into_owned();
        app.run("file.export", json!({"format": "html", "path": path, "background": true})).unwrap();
        app.session.wait_for_exports();
        let done = listed(&app).remove(0);
        let with = |state: JobState| JobInfo { state, ..done.clone() };
        let (queued, saving, failed) = (with(JobState::Queued), with(JobState::Saving), with(JobState::Failed));
        assert!(Allowed::of(&[&queued, &with(JobState::Running)]).cancel);
        assert!(!Allowed::of(&[&queued, &saving]).cancel, "one is saving");
        assert!(!Allowed::of(&[&queued, &done]).cancel, "one is finished");
        assert!(!Allowed::of(&[&queued, &done]).dismiss);
        assert!(Allowed::of(&[&failed, &done]).dismiss);
        assert_eq!((Allowed::of(&[&done]).file, Allowed::of(&[&failed]).file), (Some(done.id), None));
        assert_eq!(Allowed::of(&[]), Allowed { cancel: false, file: None, dismiss: false, details: None });
    }
}
