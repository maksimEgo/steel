use std::any::Any;
use std::fmt;
use std::sync::{
    Arc, Mutex, OnceLock, Weak,
    atomic::{AtomicUsize, Ordering},
};

type Revision = dyn Any + Send + Sync;
type Entry<T> = (Weak<Revision>, Arc<T>);

// Enough for a few locales or tenants. Every template and list keeps its own.
const REVISIONS: usize = 4;

/// Values of the most recent revisions, latest first. A weak identity keeps
/// the address unique without retaining old settings.
struct Recent<T>([Option<Entry<T>>; REVISIONS]);

impl<T> Recent<T> {
    const fn new() -> Self {
        Self([const { None }; REVISIONS])
    }

    #[inline]
    fn get<R>(&mut self, revision: &Arc<R>) -> Option<&Arc<T>> {
        let key = Arc::as_ptr(revision).cast::<()>();
        if !matches!(&self.0[0], Some((id, _)) if id.as_ptr().cast::<()>() == key) {
            self.promote(key)?;
        }
        self.0[0].as_ref().map(|(_, value)| value)
    }

    // Keep the search out of the path for an unchanged revision.
    #[inline(never)]
    fn promote(&mut self, key: *const ()) -> Option<()> {
        let found = self
            .0
            .iter()
            .position(|entry| matches!(entry, Some((id, _)) if id.as_ptr().cast::<()>() == key))?;
        self.0[..=found].rotate_right(1);
        Some(())
    }

    /// Return the replaced entries, so that the caller can drop them after
    /// unlocking. This includes all revisions that are no longer in use.
    #[must_use]
    fn insert<R: Any + Send + Sync>(&mut self, revision: &Arc<R>, value: Arc<T>) -> Self {
        let id: Weak<Revision> = Arc::downgrade(revision) as Weak<R>;
        let key = id.as_ptr().cast::<()>();
        let mut old = Self::new();
        for (entry, old) in self.0.iter_mut().zip(&mut old.0) {
            if entry
                .as_ref()
                .is_some_and(|(id, _)| id.strong_count() == 0 || id.as_ptr().cast::<()>() == key)
            {
                *old = entry.take();
            }
        }
        let free = self.0.iter().position(Option::is_none);
        let last = free.unwrap_or(REVISIONS - 1);
        self.0[..=last].rotate_right(1);
        if let Some(least_recent) = self.0[0].replace((id, value)) {
            old.0[last] = Some(least_recent);
        }
        old
    }
}

/// One cache per compiled template with the fragments of recent revisions.
/// In-flight renders keep their own fragments.
#[doc(hidden)]
pub struct SnapshotCache(Mutex<Recent<Fragments>>);

impl SnapshotCache {
    pub const fn new() -> Self {
        Self(Mutex::new(Recent::new()))
    }

    pub fn snapshot<T: Any + Send + Sync>(
        &self,
        revision: &Arc<T>,
        count: usize,
    ) -> Arc<Fragments> {
        let mut recent = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(fragments) = recent.get(revision)
            && fragments.0.len() == count
        {
            return Arc::clone(fragments);
        }
        let slots = Arc::new(Fragments((0..count).map(|_| OnceLock::new()).collect()));
        let old = recent.insert(revision, Arc::clone(&slots));
        drop(recent);
        drop(old);
        slots
    }
}

impl Default for SnapshotCache {
    fn default() -> Self {
        Self::new()
    }
}

#[doc(hidden)]
pub struct Fragments(Box<[OnceLock<Arc<str>>]>);
impl Fragments {
    /// Render on a miss outside the lock. Failed writes never populate a slot.
    #[inline(always)]
    pub fn append(
        &self,
        index: usize,
        out: &mut impl crate::Output,
        render: impl FnOnce(&mut String) -> fmt::Result,
    ) -> fmt::Result {
        append_slot(&self.0[index], out, render)
    }

    /// Check the shape once. A generated constant index then addresses an
    /// array with a compile-time bound, even across a call to the renderer.
    #[inline(always)]
    pub fn fixed<const N: usize>(&self) -> FixedSlots<'_, N> {
        FixedSlots(
            self.0
                .as_ref()
                .try_into()
                .expect("template slot count changed"),
        )
    }
}

#[doc(hidden)]
pub struct FixedSlots<'a, const N: usize>(&'a [OnceLock<Arc<str>>; N]);
impl<const N: usize> FixedSlots<'_, N> {
    #[inline(always)]
    pub fn append(
        &self,
        index: usize,
        out: &mut impl crate::Output,
        render: impl FnOnce(&mut String) -> fmt::Result,
    ) -> fmt::Result {
        append_slot(&self.0[index], out, render)
    }
}

#[inline(always)]
fn append_slot(
    slot: &OnceLock<Arc<str>>,
    out: &mut impl crate::Output,
    render: impl FnOnce(&mut String) -> fmt::Result,
) -> fmt::Result {
    if let Some(html) = slot.get() {
        out.cached(html);
        Ok(())
    } else {
        populate(slot, out.dynamic(), render)
    }
}

// Keep the closure body and allocation off the path for a warm fragment.
#[cold]
#[inline(never)]
fn populate(
    slot: &OnceLock<Arc<str>>,
    out: &mut String,
    render: impl FnOnce(&mut String) -> fmt::Result,
) -> fmt::Result {
    let start = out.len();
    render(out)?;
    let value = &out[start..];
    if value.len() <= 16 * 1024 {
        slot.get_or_init(|| value.into());
    }
    Ok(())
}

/// Per-template adaptive buffer reservation. Only records the length of a
/// successful render, never its contents. The ceiling limits reservations,
/// not output size.
pub struct CapacityHint {
    next: AtomicUsize,
    limit: usize,
}
impl CapacityHint {
    pub const fn new(initial: usize, limit: usize) -> Self {
        Self {
            next: AtomicUsize::new(initial),
            limit,
        }
    }
    pub fn capacity(&self) -> usize {
        self.next.load(Ordering::Relaxed).min(self.limit)
    }
    #[inline]
    pub fn render<E>(&self, write: impl FnOnce(&mut String) -> Result<(), E>) -> Result<String, E> {
        let old = self.capacity();
        let mut out = String::with_capacity(old);
        write(&mut out)?;
        self.update(old, out.len());
        Ok(out)
    }
    /// Record a successful render when the writer cannot use a synchronous closure.
    pub fn observe(&self, len: usize) {
        self.update(self.capacity(), len);
    }
    #[inline]
    fn update(&self, old: usize, len: usize) {
        // Leave headroom for small changes. Avoid a shared atomic write per request.
        if len > old || len < old / 2 {
            let next = len.saturating_add(len / 8).min(self.limit);
            if next != old {
                self.next.store(next, Ordering::Relaxed);
            }
        }
    }
}

/// Lazily memoize boolean flags for two immutable inputs, such as settings
/// and their schema. Use a separate cache for each audience. The index must
/// name the same pure expression across all calls to this cache.
pub struct FlagCache<A, B> {
    current: Mutex<Option<FlagEntry<A, B>>>,
}

struct FlagEntry<A, B> {
    revision: Weak<A>,
    schema: Weak<B>,
    flags: Arc<Flags>,
}

pub struct Flags(Box<[OnceLock<bool>]>);

impl<A, B> FlagCache<A, B> {
    pub const fn new() -> Self {
        Self {
            current: Mutex::new(None),
        }
    }

    pub fn snapshot(&self, revision: &Arc<A>, schema: &Arc<B>, count: usize) -> Arc<Flags> {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = &*current
            && entry.revision.as_ptr() == Arc::as_ptr(revision)
            && entry.schema.as_ptr() == Arc::as_ptr(schema)
            && entry.flags.0.len() == count
        {
            return entry.flags.clone();
        }
        let flags = Arc::new(Flags((0..count).map(|_| OnceLock::new()).collect()));
        *current = Some(FlagEntry {
            revision: Arc::downgrade(revision),
            schema: Arc::downgrade(schema),
            flags: flags.clone(),
        });
        flags
    }
}

impl<A, B> Default for FlagCache<A, B> {
    fn default() -> Self {
        Self::new()
    }
}

impl Flags {
    /// Evaluate a flag at most once on this snapshot. The callback runs
    /// outside the cache mutex and must only read the immutable inputs.
    #[inline]
    pub fn get(&self, index: usize, read: impl FnOnce() -> bool) -> bool {
        *self.0[index].get_or_init(read)
    }
}

/// One typed value for each of the four most recent immutable revisions.
/// In-flight renders keep their own Arc. The initializer runs outside the
/// mutex. Concurrent cold misses may compute the same value independently.
pub struct Memo<T>(Mutex<Recent<T>>);

impl<T> Memo<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(Recent::new()))
    }
    pub fn get<R: Any + Send + Sync>(&self, revision: &Arc<R>, init: impl FnOnce() -> T) -> Arc<T> {
        if let Some(value) = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(revision)
        {
            return value.clone();
        }
        let result = Arc::new(init());
        let old = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(revision, result.clone());
        drop(old);
        result
    }
}
impl<T> Default for Memo<T> {
    fn default() -> Self {
        Self::new()
    }
}
