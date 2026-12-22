//! Colour settings of one thread. A background export runs in the settings it was started with
//! ([`Context::run`]) while the window changes the process-wide ones, and its own document
//! switches don't reach the window. Threads don't inherit a context: code that starts threads
//! which convert colours hands them [`current_context`].

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{Cms, CmykSpace, ColorSettings, DocProfiles, GENERATION, for_document, generation, working};

/// The working settings, the active context and the number caches know it by ([`generation`]).
#[derive(Clone)]
pub struct Context {
    pub(super) active: Arc<Cms>,
    pub(super) working: ColorSettings,
    pub(super) generation: u64,
}

/// What every colour conversion asks first, kept out of the `RefCell`.
#[derive(Clone, Copy)]
pub(super) struct Fast {
    pub rgb_is_srgb: bool,
    pub cmyk_is_device: bool,
}

thread_local! {
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
    static FAST: Cell<Option<Fast>> = const { Cell::new(None) };
}

/// Numbers for settings the process never had, apart from those [`GENERATION`] counts up to.
fn own_generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1 << 63);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn set(context: Option<Context>) -> Option<Context> {
    FAST.with(|f| {
        f.set(context.as_ref().map(|c| Fast { rgb_is_srgb: c.active.rgb_is_srgb(), cmyk_is_device: matches!(c.active.cmyk, CmykSpace::Device) }));
    });
    CONTEXT.with(|c| c.replace(context))
}

pub(super) fn fast() -> Option<Fast> {
    FAST.with(Cell::get)
}

pub(super) fn with<T>(f: impl FnOnce(&Context) -> T) -> Option<T> {
    CONTEXT.with(|c| c.borrow().as_ref().map(f))
}

/// Gives this thread's context `cms`; without a context, `cms` comes back for the process.
pub(super) fn replace_active(cms: Cms) -> Option<Cms> {
    let Some(mut context) = CONTEXT.with(|c| c.borrow().clone()) else { return Some(cms) };
    if context.active.settings != cms.settings {
        context.generation = own_generation();
    }
    context.active = Arc::new(cms);
    set(Some(context));
    None
}

/// Whether this thread has a context, which now works in `settings`.
pub(super) fn replace_working(settings: &ColorSettings) -> bool {
    CONTEXT.with(|c| c.borrow_mut().as_mut().map(|c| c.working = settings.clone()).is_some())
}

/// Puts the context it replaced back when dropped, also when the closure panics.
struct Restore(Option<Context>);

impl Drop for Restore {
    fn drop(&mut self) {
        set(self.0.take());
    }
}

impl Context {
    /// The settings in force on this thread, for a document tagged `profiles`.
    pub fn for_document(profiles: &DocProfiles) -> Context {
        let (active, now) = (for_document(profiles), super::active());
        // The same settings are the same number, so the caches of the window serve both.
        let generation = if active.settings == now.settings { generation() } else { own_generation() };
        Context { active, working: working(), generation }
    }

    /// Runs `f` with these settings in force on this thread.
    pub fn run<T>(&self, f: impl FnOnce() -> T) -> T {
        let _restore = Restore(set(Some(self.clone())));
        f()
    }
}

/// This thread's context, to run its threads in; `None` when it uses the process-wide settings,
/// as they do then.
pub fn current_context() -> Option<Context> {
    with(Clone::clone)
}

/// Whether this thread's settings are not the process-wide ones now: a cache that keeps one
/// colour state keeps another for such threads, so neither side empties the other's.
pub fn apart() -> bool {
    with(|c| c.generation).is_some_and(|g| g != GENERATION.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;
    use crate::cms::{ADOBE_RGB, DEVICE_CMYK, active_settings};

    /// Only contexts are changed here: the process-wide settings are shared with other tests.
    #[test]
    fn a_context_keeps_its_settings_to_its_own_thread() {
        let settings = ColorSettings { rgb: ADOBE_RGB.into(), cmyk: DEVICE_CMYK.into(), ..Default::default() }.conversion_only();
        let context = Context { active: Arc::new(Cms::new(&settings).unwrap()), working: settings.clone(), generation: own_generation() };
        let cyan = Color::Cmyk { c: 1.0, m: 0.0, y: 0.0, k: 0.0 };
        let green = Color::Rgb { r: 0.0, g: 1.0, b: 0.2 };
        let outside = (cyan.to_rgb(), green.to_rgb());
        context.run(|| {
            assert_eq!(active_settings(), settings);
            assert_ne!(cyan.to_rgb(), outside.0, "the CMYK shortcut follows the context");
            assert_ne!(green.to_rgb(), outside.1, "the sRGB shortcut follows the context");
            let elsewhere = std::thread::scope(|s| s.spawn(|| (cyan.to_rgb(), green.to_rgb())).join().unwrap());
            assert_eq!(elsewhere, outside, "other threads keep the process's settings");
            // Changing the active settings changes the context alone, and gives caches a new number.
            let before = generation();
            super::super::set_active(&ColorSettings::default()).unwrap();
            assert_ne!(generation(), before);
            assert_eq!(cyan.to_rgb(), outside.0);
        });
        assert!(current_context().is_none());
        assert_eq!((cyan.to_rgb(), green.to_rgb()), outside);
    }
}
