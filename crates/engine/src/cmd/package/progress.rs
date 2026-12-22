//! How far a package is, and the way to stop it from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::{EngineError, Result};

/// The error of a package that was cancelled.
pub const CANCELLED: &str = "Packaging cancelled. Nothing was created.";

/// What a package is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    /// Looking through the document.
    #[default]
    Preparing,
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

/// Shared between the thread that packages and the one that shows it.
#[derive(Debug, Default)]
pub struct Progress {
    pub(super) cancel: AtomicBool,
    /// The document of a book it is on, and what it does there.
    at: Mutex<(Option<String>, Step)>,
}

impl Progress {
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
