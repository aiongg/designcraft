//! Work a graphic needs before it draws, other than decoding its pixels: rewriting a placed PDF
//! with layers hidden, drawing a placed PSD from its layers, measuring a Bounding Box crop, finding an image's tone. Each needs the
//! file's bytes, and for a linked file that means reading it. A frame that doesn't wait for
//! images ([`crate::RenderOptions::defer_images`]) never does this work on its own thread: it
//! queues it here ([`later`]), draws a stand-in, and draws again when
//! [`crate::images::generation`] advances.

use std::hash::{DefaultHasher, Hash, Hasher};

/// The outcome of work a graphic needs before it draws.
pub(crate) enum Prepared<T> {
    Ready(T),
    /// Queued ([`later`]); the frame is drawn again when it is done.
    Pending,
    /// It can't be done: the file is unreadable or can't be had.
    Failed,
}

/// Names one piece of work, so a request made each frame while it waits is queued once.
pub(crate) fn job_key(what: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    what.hash(&mut h);
    h.finish()
}

/// What [`later`] did with a job.
pub(crate) enum Queued {
    /// Queued, or already running: the frame counts as waiting for images.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    Yes,
    /// Done: it ran now (no background thread can run it), or it panicked before and isn't run
    /// again. What it made, if anything, is where it records it.
    Ran,
}

/// Run `job` on a background thread, at most once while it is queued or running under `key`.
/// The image generation advances when it is done.
pub(crate) fn later(key: u64, job: impl FnOnce() + Send + 'static) -> Queued {
    background::PREPARE.queue(key, key, Box::new(job))
}

/// [`later`] for the drawing of a picture from its layers, which can take long and all the memory
/// there is: on one thread of its own, so that no other work waits for it. A drawing of the same
/// `source` that hasn't begun is dropped: with the layers of one picture switched one after the
/// other, only the last choice is worth drawing. A frame that still needs the dropped one asks again.
pub(crate) fn draw_later(key: u64, source: u64, job: impl FnOnce() + Send + 'static) -> Queued {
    background::DRAW.queue(key, source, Box::new(job))
}

/// Whether the canvas has a drawing of [`draw_later`] waiting or running.
pub(crate) fn drawing() -> bool {
    background::DRAW.at_work()
}

#[cfg(not(target_arch = "wasm32"))]
mod background {
    use std::collections::VecDeque;
    use std::sync::{Condvar, Mutex, PoisonError};

    use super::Queued;

    type Job = Box<dyn FnOnce() + Send>;

    /// Jobs kept waiting; the oldest are dropped beyond this (asked for again if still in view).
    const MAX_QUEUED: usize = 64;

    /// Jobs remembered as having panicked; the oldest is forgotten beyond this.
    const MAX_PANICKED: usize = 64;

    /// Two threads: the work reads files, which may be slow, so one slow read doesn't hold up the rest.
    pub(super) static PREPARE: Pool = Pool::new("designcraft-prepare", 2);
    pub(super) static DRAW: Pool = Pool::new("designcraft-layers", 1);

    struct Waiting {
        key: u64,
        /// What it is about: a newer job about the same replaces it.
        about: u64,
        job: Job,
    }

    struct Queue {
        jobs: VecDeque<Waiting>,
        busy: Vec<u64>,
        threads: usize,
        /// Jobs that panicked: they record nothing, and run again they would panic every frame.
        panicked: VecDeque<u64>,
    }

    impl Queue {
        fn panicked(&mut self, key: u64) {
            self.panicked.push_back(key);
            while self.panicked.len() > MAX_PANICKED {
                self.panicked.pop_front();
            }
        }
    }

    /// Jobs and the threads that run them, started when they are first needed.
    pub(super) struct Pool {
        name: &'static str,
        threads: usize,
        queue: Mutex<Queue>,
        ready: Condvar,
    }

    impl Pool {
        const fn new(name: &'static str, threads: usize) -> Self {
            let queue = Queue { jobs: VecDeque::new(), busy: Vec::new(), threads: 0, panicked: VecDeque::new() };
            Pool { name, threads, queue: Mutex::new(queue), ready: Condvar::new() }
        }

        fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
            self.queue.lock().unwrap_or_else(PoisonError::into_inner)
        }

        pub(super) fn at_work(&self) -> bool {
            let q = self.lock();
            !(q.jobs.is_empty() && q.busy.is_empty())
        }

        pub(super) fn queue(&'static self, key: u64, about: u64, job: Job) -> Queued {
            let mut q = self.lock();
            if q.panicked.contains(&key) {
                return Queued::Ran;
            }
            if q.busy.contains(&key) || q.jobs.iter().any(|w| w.key == key) {
                crate::images::defer();
                return Queued::Yes;
            }
            if q.threads < self.threads {
                if std::thread::Builder::new().name(self.name.into()).spawn(move || self.run()).is_ok() {
                    q.threads += 1;
                } else if q.threads == 0 {
                    drop(q);
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                        self.lock().panicked(key);
                    }
                    return Queued::Ran;
                }
            }
            q.jobs.retain(|w| w.about != about);
            q.jobs.push_back(Waiting { key, about, job });
            while q.jobs.len() > MAX_QUEUED {
                q.jobs.pop_front();
            }
            self.ready.notify_one();
            crate::images::defer();
            Queued::Yes
        }

        fn next(&self) -> (u64, Job) {
            let mut q = self.lock();
            loop {
                // Newest first: what was just scrolled into view is prepared before what was scrolled past.
                if let Some(Waiting { key, job, .. }) = q.jobs.pop_back() {
                    q.busy.push(key);
                    return (key, job);
                }
                q = self.ready.wait(q).unwrap_or_else(PoisonError::into_inner);
            }
        }

        fn run(&'static self) {
            let _alive = Alive(self);
            loop {
                let (key, job) = self.next();
                let busy = Busy(self, key);
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                    self.lock().panicked(key);
                }
                drop(busy);
                crate::images::advance();
            }
        }
    }

    /// Takes a job off the busy list when dropped, however it ended.
    struct Busy(&'static Pool, u64);

    impl Drop for Busy {
        fn drop(&mut self) {
            self.0.lock().busy.retain(|k| *k != self.1);
        }
    }

    /// Counts its thread out when dropped, so a new one is started for the next job.
    struct Alive(&'static Pool);

    impl Drop for Alive {
        fn drop(&mut self) {
            let mut q = self.0.lock();
            q.threads = q.threads.saturating_sub(1);
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod background {
    use super::Queued;

    /// No threads: run in place.
    pub(super) struct Pool;

    pub(super) static PREPARE: Pool = Pool;
    pub(super) static DRAW: Pool = Pool;

    impl Pool {
        pub(super) fn at_work(&self) -> bool {
            false
        }

        pub(super) fn queue(&self, _: u64, _: u64, job: Box<dyn FnOnce() + Send>) -> Queued {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            Queued::Ran
        }
    }
}
