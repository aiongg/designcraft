//! What `file.bookletPlan` says about the draft: asked once for each change, after a pause in the typing, and read by the whole
//! dialog.

use designcraft_engine::EngineError;
use designcraft_engine::cmd::booklet_range_refusal;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::{DOCUMENT_CHANGED, PrintSettings, Sources, document, named_preset, names, params, print_settings, prints, settings_of, setup};
use crate::DesignApp;
use crate::dialogs::{Dialog, print_dialog::plain, typed_page_numbering};
use crate::i18n::tr;

/// How long the draft stays as it is before it is planned, in seconds.
const PAUSE: f64 = 0.15;

/// How much a conflict matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(from = "String")]
pub(super) enum Level {
    Error,
    Warning,
    /// Also a level this dialog doesn't know.
    Info,
}

impl From<String> for Level {
    fn from(id: String) -> Self {
        match id.as_str() {
            "error" => Level::Error,
            "warning" => Level::Warning,
            _ => Level::Info,
        }
    }
}

/// Something the user should know about the booklet, or that stops it. The text stands for itself: a code this dialog doesn't
/// know shows like the others.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub(super) struct Conflict {
    pub(super) level: Level,
    pub(super) code: String,
    pub(super) message: String,
}

/// An `[x, y, width, height]` in points from the sheet's top left corner.
pub(super) type Area = [f64; 4];

/// One imposition.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Part {
    /// Which of those asked for it is, from 1.
    pub(super) part: usize,
    pub(super) pages: Vec<usize>,
    pub(super) signatures: usize,
    pub(super) sheets: Option<usize>,
    pub(super) page_size: [f64; 2],
    pub(super) trim: [f64; 2],
    /// Top, bottom, left and right, on the sheet.
    pub(super) margins: [f64; 4],
    pub(super) trim_box: Area,
    pub(super) bleed_box: Area,
    pub(super) margin_box: Area,
    pub(super) sheet_size: [f64; 2],
    pub(super) scale: f64,
    pub(super) blank_pages_left_out: usize,
    pub(super) blank_sheets_left_out: usize,
}

/// One printer spread.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub(super) struct Spread {
    pub(super) part: Option<usize>,
    /// The signature in its part and the sheet in the signature, from 0.
    pub(super) signature: usize,
    pub(super) sheet: Option<usize>,
    pub(super) face: Option<String>,
    /// The page of each cell, by its position from 1; `None` for a blank one.
    pub(super) cells: Vec<Option<usize>>,
    pub(super) rects: Vec<Area>,
    pub(super) visible: Vec<Option<Area>>,
    pub(super) overflow: Vec<Area>,
}

/// The answer of `file.bookletPlan`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Plan {
    pub(super) parts: Vec<Part>,
    pub(super) spreads: Vec<Spread>,
    pub(super) conflicts: Vec<Conflict>,
    pub(super) skipped_hidden: usize,
}

impl Plan {
    /// The part of the printer spread `spread`.
    pub(super) fn part_of(&self, spread: &Spread) -> Option<&Part> {
        self.parts.iter().find(|part| Some(part.part) == spread.part)
    }

    /// The margins used, before the spread is scaled to the paper (top, bottom, left, right): the widest of each side.
    pub(super) fn margins(&self) -> [f64; 4] {
        let mut widest = [0.0f64; 4];
        for part in self.parts.iter().filter(|part| part.scale > 0.0) {
            for (side, margin) in widest.iter_mut().zip(part.margins) {
                *side = side.max(margin / part.scale);
            }
        }
        widest
    }
}

/// What a plan is asked for with.
#[derive(Clone, Debug, PartialEq)]
struct Query {
    /// The document and its revision.
    doc: (u64, u64, u64),
    params: Value,
    /// The parameters of the job, when the booklet is to be printed.
    job: Option<Value>,
    /// The print settings: a preset may change under its name.
    settings: PrintSettings,
}

/// What the draft stands for now.
#[derive(Clone, Debug, PartialEq)]
enum Wanted {
    /// Another document is active, or none.
    Nothing,
    /// Fields that can't be read, each with the reason.
    Invalid(Vec<(String, String)>),
    Plan(Box<Query>),
}

/// A plan that was made.
#[derive(Debug)]
pub(super) struct Planned {
    pub(super) plan: Plan,
    /// The print settings it was made with.
    pub(super) settings: PrintSettings,
}

/// What came out of what was wanted last.
#[derive(Debug, Default)]
struct Answer {
    /// Fields at fault, with the reasons, besides those the draft itself shows.
    fields: Vec<(String, String)>,
    /// A refusal that is about no field.
    refusal: Option<String>,
    /// Why the booklet can be exported but not printed.
    no_job: Option<String>,
    /// There is a plan.
    planned: bool,
}

/// The plan of the open draft.
#[derive(Debug, Default)]
pub(super) struct State {
    stored: Option<((u64, u64, u64), print_settings::Stored)>,
    /// The preset named last, as it is kept and as a booklet can use it.
    preset: Option<(Map<String, Value>, print_settings::Stored)>,
    /// What the answer is for.
    settled: Option<Wanted>,
    answer: Answer,
    /// What the draft changed to, and when, in egui's time.
    waiting: Option<(Wanted, f64)>,
    planned: Option<Planned>,
    #[cfg(test)]
    pub(super) made: u64,
}

impl State {
    /// The plan of the last draft that could be planned.
    pub(super) fn planned(&self) -> Option<&Planned> {
        self.planned.as_ref()
    }

    /// Whether the plan is that of the draft as it was settled last, not of an earlier one.
    pub(super) fn is_current(&self) -> bool {
        self.answer.planned
    }

    /// The fields the last answer found fault with, and the refusal that is about none.
    pub(super) fn faults(&self) -> (&[(String, String)], Option<&str>) {
        (&self.answer.fields, self.answer.refusal.as_deref())
    }

    /// The errors and then the warnings of the plan and of the dialog itself.
    pub(super) fn conflicts(&self) -> Vec<Conflict> {
        self.said().into_iter().filter(|conflict| conflict.level != Level::Info).collect()
    }

    /// What is worth knowing about the booklet and no conflict.
    pub(super) fn notes(&self) -> Vec<Conflict> {
        self.said().into_iter().filter(|conflict| conflict.level == Level::Info).collect()
    }

    fn said(&self) -> Vec<Conflict> {
        let Some(planned) = &self.planned else { return Vec::new() };
        let own = planned.settings.notes.iter().map(|(level, message)| Conflict { level: *level, code: String::new(), message: message.clone() });
        let job = self.answer.no_job.iter().map(|why| Conflict { level: Level::Warning, code: String::new(), message: why.clone() });
        let mut conflicts: Vec<Conflict> = planned.plan.conflicts.iter().cloned().chain(own).chain(job).collect();
        conflicts.sort_by_key(|conflict| conflict.level);
        conflicts
    }

    fn errors(&self) -> Vec<Conflict> {
        self.conflicts().into_iter().filter(|conflict| conflict.level == Level::Error).collect()
    }

    /// How many problems of the Summary stop the booklet.
    pub(super) fn error_count(&self) -> usize {
        self.errors().len()
    }

    /// The document's stored print settings.
    fn stored(&mut self, app: &mut DesignApp) -> print_settings::Stored {
        let Some(key) = revision(app) else { return print_settings::Stored::default() };
        if let Some((of, stored)) = &self.stored
            && *of == key
        {
            return stored.clone();
        }
        let stored = print_settings::stored(app);
        self.stored = Some((key, stored.clone()));
        stored
    }

    /// The print settings the draft asks for.
    pub(super) fn print_settings(&mut self, app: &mut DesignApp, d: &Dialog) -> PrintSettings {
        let document = self.stored(app);
        let preset = named_preset(app, d).map(|preset| match &self.preset {
            Some((kept, usable)) if *kept == preset => usable.clone(),
            _ => {
                let usable = print_settings::of_preset(app, &preset);
                self.preset = Some((preset, usable.clone()));
                usable
            }
        });
        settings_of(app, d, &Sources { document, preset })
    }

    fn wanted(&mut self, app: &mut DesignApp, d: &Dialog) -> Wanted {
        if document(app, d).is_none() {
            return Wanted::Nothing;
        }
        let Some(doc) = revision(app) else { return Wanted::Nothing };
        let faults = setup::errors(&app.ui.language, d);
        if !faults.is_empty() {
            return Wanted::Invalid(faults);
        }
        let settings = self.print_settings(app, d);
        let job = prints(d).then(|| params(app, d, &settings, true));
        Wanted::Plan(Box::new(Query { doc, params: params(app, d, &settings, false), job, settings }))
    }

    /// Plans the draft when it changed and has stayed as it is for [`PAUSE`]; the first one at once. Returns whether there is a
    /// new answer. Called once a pass, at egui's time `now`; gives how long to wait when it is too early.
    pub(super) fn follow(&mut self, app: &mut DesignApp, d: &Dialog, now: f64) -> (bool, Option<f64>) {
        let wanted = self.wanted(app, d);
        if self.settled.as_ref() == Some(&wanted) {
            self.waiting = None;
            return (false, None);
        }
        let since = match &self.waiting {
            Some((waiting, since)) if *waiting == wanted => *since,
            _ => now,
        };
        let left = since + PAUSE - now;
        if left > 0.0 && self.settled.is_some() {
            self.waiting = Some((wanted, since));
            return (false, Some(left));
        }
        self.settle(app, d, wanted);
        (true, None)
    }

    /// Plans the draft as it is now, unless that was done.
    pub(super) fn bring_up_to_date(&mut self, app: &mut DesignApp, d: &Dialog) {
        let wanted = self.wanted(app, d);
        if self.settled.as_ref() != Some(&wanted) {
            self.settle(app, d, wanted);
        }
    }

    fn settle(&mut self, app: &mut DesignApp, d: &Dialog, wanted: Wanted) {
        self.waiting = None;
        self.answer = Answer::default();
        if let Wanted::Plan(query) = &wanted {
            self.ask(app, d, query);
        }
        self.settled = Some(wanted);
    }

    /// Asks for the plan `query`. When only the job is refused, the plan is that of an export.
    fn ask(&mut self, app: &mut DesignApp, d: &Dialog, query: &Query) {
        let numbering = typed_page_numbering(app);
        if let Some(why) = app.session.active().and_then(|st| booklet_range_refusal(&st.doc, &d.s("pages"), numbering)) {
            self.answer.fields.push(("pages".to_owned(), why));
            return;
        }
        let mut plan = |params: &Value| -> Result<Plan, String> {
            let plan = app.session.execute("file.bookletPlan", params).map_err(|why| match why {
                EngineError::BadParams { msg, .. } => msg,
                why => plain(&why.to_string()).to_owned(),
            })?;
            serde_json::from_value::<Plan>(plan).map_err(|why| why.to_string())
        };
        let made = match query.job.as_ref().map(&mut plan) {
            Some(Ok(made)) => Ok(made),
            refused => {
                let made = plan(&query.params);
                if made.is_ok() {
                    self.answer.no_job = refused.and_then(Result::err);
                }
                made
            }
        };
        // The answer names parameters; the dialog's own names take their place.
        let said = |why: &mut String| *why = names::in_words(app, d, why);
        self.answer.no_job.iter_mut().for_each(said);
        match made {
            Ok(mut plan) => {
                plan.conflicts.iter_mut().for_each(|conflict| said(&mut conflict.message));
                let mut settings = query.settings.clone();
                settings.notes.iter_mut().for_each(|(_, note)| said(note));
                // The gap or the creep is wrong for the other: the plan says by how much.
                if let Some(conflict) = plan.conflicts.iter().find(|conflict| conflict.code == "spaceBelowCreep") {
                    let field = if d.s("type") == "perfectBound" { "spaceBetween" } else { "creep" };
                    self.answer.fields.push((field.to_owned(), conflict.message.clone()));
                }
                #[cfg(test)]
                {
                    self.made += 1;
                }
                self.answer.planned = true;
                self.planned = Some(Planned { plan, settings });
            }
            Err(mut why) => {
                said(&mut why);
                self.answer.refusal = Some(why);
            }
        }
    }

    /// Why the settled draft can't be printed, or exported without `print`.
    pub(super) fn objection(&self, app: &DesignApp, d: &Dialog, print: bool) -> Option<String> {
        let lang = app.ui.language.as_str();
        if document(app, d).is_none() {
            return Some(tr(lang, DOCUMENT_CHANGED).to_owned());
        }
        let wrong = setup::errors(lang, d).into_iter().chain(self.answer.fields.iter().cloned()).next();
        if let Some((_, why)) = wrong {
            return Some(why);
        }
        if let Some(why) = &self.answer.refusal {
            return Some(why.clone());
        }
        let errors = self.errors();
        if let Some(first) = errors.first() {
            return Some(format!("{}: {}", problems(lang, errors.len()), first.message));
        }
        if !print {
            return None;
        }
        setup::job_errors(lang, d).into_iter().next().map(|(_, why)| why).or_else(|| self.answer.no_job.clone())
    }
}

/// "Fix 2 problems listed in the Summary".
pub(super) fn problems(lang: &str, count: usize) -> String {
    let text = if count == 1 { "Fix 1 problem listed in the Summary" } else { "Fix {n} problems listed in the Summary" };
    tr(lang, text).replace("{n}", &count.to_string())
}

/// The active document and its revision.
pub(super) fn revision(app: &DesignApp) -> Option<(u64, u64, u64)> {
    app.session.active().map(|st| (st.uid, st.identity_epoch, st.revision))
}
