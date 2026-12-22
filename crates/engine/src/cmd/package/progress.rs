//! How far a package is, and the way to stop it from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use super::guard::InUse;
use crate::cmd::book::preflight::{self, Checked};
use crate::{EngineError, Result, Session};

/// The error of a package that was cancelled.
pub const CANCELLED: &str = "Packaging cancelled. Nothing was created.";

/// What a package is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    /// Looking through the document.
    #[default]
    Preparing,
    /// The check before output, of document `at` of `of`, from 1.
    Preflight {
        at: usize,
        of: usize,
    },
    Document,
    /// Copying the linked file `at` of `of`, from 1.
    Links {
        at: usize,
        of: usize,
    },
    Fonts {
        at: usize,
        of: usize,
    },
    Idml,
    Pdf,
    Report,
    /// Moving the package into place, which is not stopped any more.
    Placing,
}

/// How often a package that waits for an answer looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(50);

/// What the package's thread wants to know of the session, which is on another one.
#[derive(Debug, Default)]
enum Asked {
    /// Nobody answers: the session waits for the package, so nothing in it changes.
    #[default]
    Nobody,
    NotYet,
    Waiting,
    Answered(InUse),
}

/// Shared between the thread that packages, or looks through the documents, and the one that shows it.
#[derive(Debug, Default)]
pub struct Progress {
    pub(super) cancel: AtomicBool,
    /// The document of a book it is on, and what it does there.
    at: Mutex<(Option<String>, Step)>,
    /// What is in use by the time a folder is replaced.
    in_use: Mutex<Asked>,
    answered: Condvar,
    /// The book's preflight that the check before output is, and its results the session has not got yet.
    check: Mutex<(Option<u64>, Vec<Checked>)>,
}

impl Progress {
    /// For a package made on another thread than its session's, where [`Progress::exchange`] is then
    /// called again and again until the package has ended.
    pub fn watched() -> Self {
        Progress { in_use: Mutex::new(Asked::NotYet), ..Progress::default() }
    }

    /// The results [`Progress::exchange`] takes are of the book's preflight `run`.
    pub(super) fn checks_for(&self, run: Option<u64>) {
        self.check.lock().unwrap_or_else(PoisonError::into_inner).0 = run;
    }

    pub(super) fn checked(&self, checked: Checked) {
        self.check.lock().unwrap_or_else(PoisonError::into_inner).1.push(checked);
    }

    /// Ends the exchange once the package has ended, however it did.
    pub fn end(&self, s: &mut Session) {
        self.exchange(s);
        if let Some(run) = self.check.lock().unwrap_or_else(PoisonError::into_inner).0.take() {
            preflight::finish(s, run);
        }
    }

    /// Gives `s` what the check before output found, and tells the package what is open in `s` by now,
    /// when it waits for that.
    pub fn exchange(&self, s: &mut Session) {
        let mut check = self.check.lock().unwrap_or_else(PoisonError::into_inner);
        let (run, results) = (check.0, std::mem::take(&mut check.1));
        drop(check);
        if let Some(run) = run {
            for checked in results {
                preflight::store(s, run, checked);
            }
        }
        let mut asked = self.in_use.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*asked, Asked::Waiting) {
            *asked = Asked::Answered(InUse::of(s));
            self.answered.notify_all();
        }
    }

    /// What is in use in the session by now; `None` when that is what it was when the package began.
    pub(super) fn in_use(&self) -> Result<Option<InUse>> {
        let mut asked = self.in_use.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*asked, Asked::Nobody) {
            return Ok(None);
        }
        *asked = Asked::Waiting;
        loop {
            self.go_on()?;
            asked = self.answered.wait_timeout(asked, LOOK).unwrap_or_else(PoisonError::into_inner).0;
            if let Asked::Answered(found) = &*asked {
                return Ok(Some(found.clone()));
            }
        }
    }

    /// Ends the package at its next file or step. It leaves nothing.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    pub fn at(&self) -> (Option<String>, Step) {
        self.at.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(super) fn document(&self, name: Option<String>) {
        self.at.lock().unwrap_or_else(PoisonError::into_inner).0 = name;
    }

    /// Goes on to `step`, unless the package was cancelled.
    pub(super) fn step(&self, step: Step) -> Result<()> {
        self.go_on()?;
        self.at.lock().unwrap_or_else(PoisonError::into_inner).1 = step;
        Ok(())
    }

    pub(super) fn go_on(&self) -> Result<()> {
        if self.cancelled() { Err(EngineError::Other(CANCELLED.into())) } else { Ok(()) }
    }
}
