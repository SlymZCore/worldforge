//! How to abandon a world that takes long, when another one is wanted already.

use std::cell::RefCell;
use std::panic::resume_unwind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Abandons the world that a pipeline is making, from any thread.
#[derive(Clone, Default)]
pub struct Stopper(Arc<AtomicBool>);

/// What `WorldPipeline::generate` unwinds with once told to stop. The pipeline can be used again: each stage is only
/// kept once complete.
pub struct Stopped;

thread_local!(static CURRENT: RefCell<Stopper> = RefCell::default());

impl Stopper {
    /// Any world that is not told to stop from now on goes to its end.
    pub fn reset(&self) {
        self.0.store(false, Ordering::SeqCst);
    }

    pub fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// From now on, `check` listens to it on this thread.
    pub(crate) fn listen(&self) {
        CURRENT.set(self.clone());
    }
}

/// To call now & then where work is long, on the thread that makes the world.
pub(crate) fn check() {
    if CURRENT.with_borrow(|s| s.0.load(Ordering::Relaxed)) {
        resume_unwind(Box::new(Stopped));
    }
}
