//! Lightweight persistent thread pool for parallel horizontal-band rasterization and batch renders.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

// Wrapper allowing a borrowed fat pointer to cross threads strictly within `for_each_sync`.
#[derive(Clone, Copy)]
struct ScopedFnPtr(*const (dyn Fn(usize) + Sync));

// SAFETY: `for_each_sync` keeps the referent alive until `remaining == 0`, and the pointee is `Sync`.
unsafe impl Send for ScopedFnPtr {}
// SAFETY: Pointee is `Sync` and invoked only via shared reference `&`.
unsafe impl Sync for ScopedFnPtr {}

struct Shared {
    state: Mutex<PoolInner>,
    work_cv: Condvar,
    done_cv: Condvar,
}

struct PoolInner {
    generation: u64,
    active_tasks: usize,
    next_index: usize,
    remaining: usize,
    shutdown: bool,
    task: Option<ScopedFnPtr>,
}

struct CompletionGuard<'a> {
    shared: &'a Shared,
}

impl Drop for CompletionGuard<'_> {
    fn drop(&mut self) {
        let mut inner = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        inner.remaining = inner.remaining.saturating_sub(1);
        if inner.remaining == 0 {
            inner.task = None;
            self.shared.done_cv.notify_one();
        }
    }
}

struct WaitGuard<'a> {
    shared: &'a Shared,
}

impl Drop for WaitGuard<'_> {
    fn drop(&mut self) {
        let mut inner = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        while inner.remaining > 0 {
            inner = self
                .shared
                .done_cv
                .wait(inner)
                .unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Persistent worker pool reusing `lanes - 1` helper OS threads alongside the caller thread.
pub(crate) struct BandPool {
    shared: Arc<Shared>,
    helpers: Vec<JoinHandle<()>>,
    lanes: usize,
}

impl std::fmt::Debug for BandPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BandPool")
            .field("lanes", &self.lanes)
            .finish()
    }
}

impl BandPool {
    /// Creates a pool sized to `available_parallelism().clamp(1, max_lanes)`.
    pub(crate) fn new(max_lanes: usize) -> Self {
        let detected = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let lanes = detected.clamp(1, max_lanes.max(1));
        let shared = Arc::new(Shared {
            state: Mutex::new(PoolInner {
                generation: 0,
                active_tasks: 0,
                next_index: 0,
                remaining: 0,
                shutdown: false,
                task: None,
            }),
            work_cv: Condvar::new(),
            done_cv: Condvar::new(),
        });

        let mut helpers = Vec::with_capacity(lanes.saturating_sub(1));
        for i in 0..lanes.saturating_sub(1) {
            let shared = Arc::clone(&shared);
            let spawned = thread::Builder::new()
                .name(format!("sr-render-pool-{i}"))
                .stack_size(512 * 1024)
                .spawn(move || worker_loop(shared));
            if let Ok(handle) = spawned {
                helpers.push(handle);
            }
        }
        let actual_lanes = 1 + helpers.len();
        Self {
            shared,
            helpers,
            lanes: actual_lanes,
        }
    }

    #[inline]
    pub(crate) fn lanes(&self) -> usize {
        self.lanes
    }

    /// Runs `f(0..count)` across up to `self.lanes()` threads (including the calling thread),
    /// blocking until every index finishes.
    pub(crate) fn for_each_sync<F>(&self, count: usize, f: F)
    where
        F: Fn(usize) + Sync,
    {
        if count <= 1 || self.lanes <= 1 {
            for idx in 0..count {
                f(idx);
            }
            return;
        }

        let dyn_ref: &(dyn Fn(usize) + Sync) = &f;
        let ptr: *const (dyn Fn(usize) + Sync) = dyn_ref;
        // Erase only the borrow lifetime; `for_each_sync` waits for `remaining == 0` before returning.
        let static_ptr = ScopedFnPtr(unsafe {
            std::mem::transmute::<
                *const (dyn Fn(usize) + Sync),
                *const (dyn Fn(usize) + Sync + 'static),
            >(ptr)
        });

        {
            let mut inner = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            debug_assert_eq!(inner.remaining, 0);
            inner.generation = inner.generation.wrapping_add(1);
            inner.active_tasks = count;
            inner.next_index = 0;
            inner.remaining = count;
            inner.task = Some(static_ptr);
            self.shared.work_cv.notify_all();
        }

        // Guarantee all workers finish before `f`'s borrow expires, even if the caller unwinds.
        let _wait_guard = WaitGuard {
            shared: &self.shared,
        };

        // Caller participates on its own thread to utilize every core without extra wake latency.
        loop {
            let idx = {
                let mut inner = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                if inner.next_index >= inner.active_tasks {
                    break;
                }
                let idx = inner.next_index;
                inner.next_index += 1;
                idx
            };
            {
                let _guard = CompletionGuard {
                    shared: &self.shared,
                };
                f(idx);
            }
        }
    }
}

impl Drop for BandPool {
    fn drop(&mut self) {
        {
            let mut inner = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            inner.shutdown = true;
            self.shared.work_cv.notify_all();
        }
        for handle in self.helpers.drain(..) {
            let _ = handle.join();
        }
    }
}

fn worker_loop(shared: Arc<Shared>) {
    let mut seen_gen = 0u64;
    loop {
        let (idx, task, my_gen) = {
            let mut inner = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if inner.shutdown {
                    return;
                }
                if inner.generation != seen_gen && inner.next_index < inner.active_tasks {
                    break;
                }
                inner = shared
                    .work_cv
                    .wait(inner)
                    .unwrap_or_else(|e| e.into_inner());
            }
            let idx = inner.next_index;
            inner.next_index += 1;
            let my_gen = inner.generation;
            let task = inner.task.expect("active generation must carry task");
            if inner.next_index >= inner.active_tasks {
                seen_gen = my_gen;
            }
            (idx, task, my_gen)
        };

        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = CompletionGuard { shared: &shared };
            // SAFETY: `for_each_sync` blocks until `remaining == 0`, so `task.0` stays valid.
            unsafe { (*task.0)(idx) };
        }));

        // Ensure we don't re-enter the same generation if we were the thread that decremented
        // remaining to 0 before hitting `next_index >= active_tasks`.
        let inner = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if inner.generation == my_gen && inner.next_index >= inner.active_tasks {
            seen_gen = my_gen;
        }
    }
}
