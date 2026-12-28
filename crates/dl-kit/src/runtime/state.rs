// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reactive state containers, computed values, batching, observer scoping, and
//! thread-safe UI-thread message dispatch with zero retain cycles.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SubscriptionId(u64);

struct ObserverEntry<T> {
    id: SubscriptionId,
    alive: bool,
    cb: Box<dyn FnMut(&T)>,
}

struct ObservableInner<T> {
    value: T,
    version: u64,
    next_id: u64,
    owner_thread: ThreadId,
    pending_notify: bool,
    observers: Vec<ObserverEntry<T>>,
}

thread_local! {
    static BATCH_DEPTH: Cell<usize> = const { Cell::new(0) };
    static FLUSH_QUEUE: RefCell<Vec<Box<dyn FnOnce()>>> = RefCell::new(Vec::new());
}

/// RAII batch guard that defers observer notifications until the outermost batch exits.
pub struct BatchGuard {
    active: bool,
}

impl BatchGuard {
    pub fn begin() -> Self {
        BATCH_DEPTH.with(|d| d.set(d.get() + 1));
        Self { active: true }
    }
}

impl Drop for BatchGuard {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        let depth = BATCH_DEPTH.with(|d| {
            let next = d.get().saturating_sub(1);
            d.set(next);
            next
        });
        if depth == 0 {
            let pending = FLUSH_QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
            for f in pending {
                f();
            }
        }
    }
}

/// Runs `f` with state notifications coalesced until `f` returns.
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    let _guard = BatchGuard::begin();
    f()
}

/// Automatically unsubscribes on drop so observers cannot leak or create cycles.
pub struct SubscriptionGuard {
    cancel: Option<Box<dyn FnOnce()>>,
}

impl SubscriptionGuard {
    fn new(cancel: impl FnOnce() + 'static) -> Self {
        Self { cancel: Some(Box::new(cancel)) }
    }

    pub fn detach(mut self) {
        self.cancel = None;
    }

    pub fn cancel(&mut self) {
        if let Some(c) = self.cancel.take() {
            c();
        }
    }
}

impl Drop for SubscriptionGuard {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Owns a set of subscriptions for a component or window lifecycle scope.
#[derive(Default)]
pub struct StateScope {
    guards: Vec<SubscriptionGuard>,
}

impl StateScope {
    pub fn new() -> Self {
        Self { guards: Vec::new() }
    }

    pub fn track(&mut self, guard: SubscriptionGuard) {
        self.guards.push(guard);
    }

    pub fn clear(&mut self) {
        self.guards.clear();
    }

    pub fn len(&self) -> usize {
        self.guards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.guards.is_empty()
    }
}

/// Main-thread/UI-thread observable state value with version tracking.
pub struct Observable<T: 'static> {
    inner: Rc<RefCell<ObservableInner<T>>>,
}

impl<T: 'static> Clone for Observable<T> {
    fn clone(&self) -> Self {
        Self { inner: Rc::clone(&self.inner) }
    }
}

impl<T: std::fmt::Debug + 'static> std::fmt::Debug for Observable<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Observable")
            .field("value", &self.inner.borrow().value)
            .field("version", &self.inner.borrow().version)
            .finish()
    }
}

impl<T: 'static> Observable<T> {
    pub fn new(value: T) -> Self {
        Self {
            inner: Rc::new(RefCell::new(ObservableInner {
                value,
                version: 1,
                next_id: 1,
                owner_thread: std::thread::current().id(),
                pending_notify: false,
                observers: Vec::new(),
            })),
        }
    }

    #[inline]
    fn assert_owner_thread(inner: &ObservableInner<T>) {
        debug_assert_eq!(
            std::thread::current().id(),
            inner.owner_thread,
            "Observable mutated or accessed outside its owning UI thread"
        );
    }

    pub fn version(&self) -> u64 {
        let inner = self.inner.borrow();
        Self::assert_owner_thread(&inner);
        inner.version
    }

    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let inner = self.inner.borrow();
        Self::assert_owner_thread(&inner);
        f(&inner.value)
    }

    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }

    /// Replaces the value, bumping version and notifying observers if `changed`.
    pub fn set(&self, value: T)
    where
        T: PartialEq,
    {
        let should_notify = {
            let mut inner = self.inner.borrow_mut();
            Self::assert_owner_thread(&inner);
            if inner.value == value {
                return;
            }
            inner.value = value;
            inner.version = inner.version.wrapping_add(1);
            true
        };
        if should_notify {
            self.schedule_notify();
        }
    }

    /// Unconditionally replaces the value and notifies observers.
    pub fn replace(&self, value: T) {
        {
            let mut inner = self.inner.borrow_mut();
            Self::assert_owner_thread(&inner);
            inner.value = value;
            inner.version = inner.version.wrapping_add(1);
        }
        self.schedule_notify();
    }

    /// Mutates the value in place and notifies observers if `f` returns `true`.
    pub fn update_if(&self, f: impl FnOnce(&mut T) -> bool) -> bool {
        let changed = {
            let mut inner = self.inner.borrow_mut();
            Self::assert_owner_thread(&inner);
            let ch = f(&mut inner.value);
            if ch {
                inner.version = inner.version.wrapping_add(1);
            }
            ch
        };
        if changed {
            self.schedule_notify();
        }
        changed
    }

    pub fn update(&self, f: impl FnOnce(&mut T)) {
        self.update_if(|v| {
            f(v);
            true
        });
    }

    /// Registers an observer callback. Uses a `Weak` handle internally for cancel
    /// so guards never prolong the lifetime of the `Observable` or form cycles.
    pub fn subscribe(&self, cb: impl FnMut(&T) + 'static) -> SubscriptionGuard {
        let id = {
            let mut inner = self.inner.borrow_mut();
            Self::assert_owner_thread(&inner);
            let id = SubscriptionId(inner.next_id);
            inner.next_id += 1;
            inner.observers.push(ObserverEntry { id, alive: true, cb: Box::new(cb) });
            id
        };
        let weak = Rc::downgrade(&self.inner);
        SubscriptionGuard::new(move || {
            if let Some(rc) = weak.upgrade() {
                if let Ok(mut inner) = rc.try_borrow_mut() {
                    if let Some(entry) = inner.observers.iter_mut().find(|o| o.id == id) {
                        entry.alive = false;
                    }
                    inner.observers.retain(|o| o.alive);
                }
            }
        })
    }

    pub fn observer_count(&self) -> usize {
        self.inner.borrow().observers.iter().filter(|o| o.alive).count()
    }

    fn schedule_notify(&self) {
        let in_batch = BATCH_DEPTH.with(|d| d.get() > 0);
        if in_batch {
            let already_queued = {
                let mut inner = self.inner.borrow_mut();
                if inner.pending_notify {
                    true
                } else {
                    inner.pending_notify = true;
                    false
                }
            };
            if !already_queued {
                let weak = Rc::downgrade(&self.inner);
                FLUSH_QUEUE.with(|q| {
                    q.borrow_mut().push(Box::new(move || {
                        if let Some(rc) = weak.upgrade() {
                            Observable { inner: rc }.flush_observers();
                        }
                    }));
                });
            }
        } else {
            self.flush_observers();
        }
    }

    fn flush_observers(&self) {
        let mut inner = match self.inner.try_borrow_mut() {
            Ok(g) => g,
            Err(_) => return,
        };
        inner.pending_notify = false;
        let len = inner.observers.len();
        if len == 0 {
            return;
        }
        // Snapshot pointers/callbacks by swapping out the vec so re-entrant
        // subscriptions or `get()` calls inside callbacks cannot panic.
        let mut cbs = std::mem::take(&mut inner.observers);
        let snap_ref = inner.value_ptr();
        drop(inner);

        // SAFETY: `self.inner` stays alive for the duration of this call; we
        // re-borrow only immutably per callback, or pass a cloned view? Better:
        // keep no raw pointer — re-borrow immutably via `Rc` when invoking!
        let _ = snap_ref;
        for entry in &mut cbs {
            if entry.alive {
                // Re-read latest value safely via immutable borrow.
                let val_guard = self.inner.borrow();
                (entry.cb)(&val_guard.value);
            }
        }
        let mut inner = self.inner.borrow_mut();
        let newly_added = std::mem::take(&mut inner.observers);
        cbs.retain(|e| e.alive);
        cbs.extend(newly_added);
        inner.observers = cbs;
    }
}

impl<T: 'static> ObservableInner<T> {
    fn value_ptr(&self) -> *const T {
        &self.value as *const T
    }
}

/// Derived/computed value recomputed lazily when any dependency changes.
pub struct Computed<U: 'static> {
    output: Observable<U>,
    _scope: StateScope,
}

impl<U: Clone + PartialEq + 'static> Computed<U> {
    pub fn from_observable<T: Clone + 'static>(
        source: &Observable<T>,
        compute: impl Fn(&T) -> U + 'static,
    ) -> Self {
        let initial = source.with(&compute);
        let output = Observable::new(initial);
        let out_weak = Rc::downgrade(&output.inner);
        let guard = source.subscribe(move |v| {
            let next = compute(v);
            if let Some(rc) = out_weak.upgrade() {
                Observable { inner: rc }.set(next);
            }
        });
        let mut scope = StateScope::new();
        scope.track(guard);
        Self { output, _scope: scope }
    }

    pub fn from_pair<A: Clone + 'static, B: Clone + 'static>(
        a: &Observable<A>,
        b: &Observable<B>,
        compute: impl Fn(&A, &B) -> U + 'static,
    ) -> Self {
        let compute = Rc::new(compute);
        let initial = a.with(|av| b.with(|bv| compute(av, bv)));
        let output = Observable::new(initial);

        let mut scope = StateScope::new();
        {
            let b_clone = b.clone();
            let c = Rc::clone(&compute);
            let out_weak = Rc::downgrade(&output.inner);
            scope.track(a.subscribe(move |av| {
                let next = b_clone.with(|bv| c(av, bv));
                if let Some(rc) = out_weak.upgrade() {
                    Observable { inner: rc }.set(next);
                }
            }));
        }
        {
            let a_clone = a.clone();
            let c = Rc::clone(&compute);
            let out_weak = Rc::downgrade(&output.inner);
            scope.track(b.subscribe(move |bv| {
                let next = a_clone.with(|av| c(av, bv));
                if let Some(rc) = out_weak.upgrade() {
                    Observable { inner: rc }.set(next);
                }
            }));
        }
        Self { output, _scope: scope }
    }

    pub fn get(&self) -> U {
        self.output.get()
    }

    pub fn observable(&self) -> &Observable<U> {
        &self.output
    }

    pub fn subscribe(&self, cb: impl FnMut(&U) + 'static) -> SubscriptionGuard {
        self.output.subscribe(cb)
    }
}

/// Thread-safe queue delivering async/background worker results onto the UI thread.
#[derive(Clone)]
pub struct UiDispatcher<M: Send + 'static> {
    queue: Arc<Mutex<VecDeque<M>>>,
}

impl<M: Send + 'static> Default for UiDispatcher<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M: Send + 'static> UiDispatcher<M> {
    pub fn new() -> Self {
        Self { queue: Arc::new(Mutex::new(VecDeque::new())) }
    }

    /// Safe to invoke from any worker thread; returns `false` if poisoned.
    pub fn post(&self, msg: M) -> bool {
        if let Ok(mut q) = self.queue.lock() {
            q.push_back(msg);
            true
        } else {
            false
        }
    }

    /// Drains all pending messages on the UI thread.
    pub fn drain(&self) -> Vec<M> {
        if let Ok(mut q) = self.queue.lock() {
            q.drain(..).collect()
        } else {
            Vec::new()
        }
    }

    pub fn pending_count(&self) -> usize {
        self.queue.lock().map(|q| q.len()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn observable_batch_computed_and_scope_cleanup() {
        let count = Observable::new(0i32);
        let calls = Rc::new(Cell::new(0usize));
        let mut scope = StateScope::new();
        let c_ref = Rc::clone(&calls);
        scope.track(count.subscribe(move |_| c_ref.set(c_ref.get() + 1)));

        count.set(0); // unchanged
        assert_eq!(calls.get(), 0);

        batch(|| {
            count.set(1);
            count.set(2);
            count.set(3);
            assert_eq!(calls.get(), 0);
        });
        assert_eq!(calls.get(), 1);
        assert_eq!(count.get(), 3);

        let doubled = Computed::from_observable(&count, |v| v * 2);
        assert_eq!(doubled.get(), 6);
        count.set(5);
        assert_eq!(doubled.get(), 10);

        let a = Observable::new(2);
        let b = Observable::new(3);
        let sum = Computed::from_pair(&a, &b, |x, y| x + y);
        assert_eq!(sum.get(), 5);
        a.set(10);
        assert_eq!(sum.get(), 13);

        drop(scope);
        assert_eq!(count.observer_count(), 1); // only `doubled` remains
        drop(doubled);
        assert_eq!(count.observer_count(), 0);
    }

    #[test]
    fn dispatcher_delivers_background_messages_to_ui_thread() {
        let disp = UiDispatcher::<String>::new();
        let bg = disp.clone();
        std::thread::spawn(move || {
            assert!(bg.post("loaded".into()));
            assert!(bg.post("indexed".into()));
        })
        .join()
        .unwrap();
        assert_eq!(disp.pending_count(), 2);
        assert_eq!(disp.drain(), vec!["loaded", "indexed"]);
        assert_eq!(disp.pending_count(), 0);
    }
}
