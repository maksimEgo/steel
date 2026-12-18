//! Ordered static, shared and request-local HTML.
use crate::RenderBuffer;
use std::{cell::Cell, fmt, ops::Range, sync::Arc};

/// One piece of a response. Ranges refer to its accompanying RenderBuffer.
pub enum Segment {
    Dynamic(Range<usize>),
    Static(&'static str),
    Shared(Arc<str>),
}

thread_local! {
    static SPARE: Cell<Vec<Segment>> = const { Cell::new(Vec::new()) };
}

/// An ordered response with one pooled buffer for all request-local values.
/// References to cached HTML remain valid across revision changes.
#[must_use]
pub struct Segments {
    buffer: RenderBuffer,
    parts: Vec<Segment>,
    start: usize,
    shared: usize,
    min_shared: usize,
}

impl Segments {
    pub const MIN_SHARED: usize = 1024;
    pub fn with_capacity(capacity: usize) -> Self {
        Self::with_threshold(capacity, Self::MIN_SHARED)
    }

    /// Reference static and cached fragments at least this many bytes long.
    /// Smaller thresholds trade fewer copies for additional response chunks.
    /// Empty fragments never occupy a descriptor.
    pub fn with_threshold(capacity: usize, min_shared: usize) -> Self {
        Self {
            min_shared: min_shared.max(1),
            buffer: RenderBuffer::with_capacity(capacity),
            parts: SPARE.try_with(Cell::take).unwrap_or_default(),
            start: 0,
            shared: 0,
        }
    }
    pub fn len(&self) -> usize {
        self.buffer.len() + self.shared
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Bytes referenced directly from literals and cached HTML.
    pub fn shared_len(&self) -> usize {
        self.shared
    }
    pub fn segment_count(&self) -> usize {
        self.parts.len() + usize::from(self.start < self.buffer.len())
    }
    pub fn push(&mut self, c: char) {
        self.buffer.output().push(c)
    }
    /// Append trusted markup with static lifetime.
    #[inline]
    pub fn push_str(&mut self, s: &'static str) {
        if s.len() >= self.min_shared && self.parts.len() < 31 {
            self.share(Segment::Static(s), s.len());
        } else {
            self.buffer.output().push_str(s)
        }
    }
    fn flush(&mut self) {
        let end = self.buffer.len();
        if self.start < end {
            self.parts.push(Segment::Dynamic(self.start..end));
            self.start = end;
        }
    }
    fn share(&mut self, part: Segment, len: usize) {
        self.flush();
        self.parts.push(part);
        self.shared += len;
    }
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.parts
            .iter()
            .map(|part| match part {
                Segment::Dynamic(range) => &self.buffer[range.clone()],
                Segment::Static(s) => *s,
                Segment::Shared(s) => s.as_ref(),
            })
            .chain((self.start < self.buffer.len()).then(|| &self.buffer[self.start..]))
    }
    /// Transfer the backing storage and ordered descriptors to a transport.
    pub fn into_parts(mut self) -> (RenderBuffer, Vec<Segment>) {
        self.flush();
        (
            std::mem::replace(&mut self.buffer, RenderBuffer::empty()),
            std::mem::take(&mut self.parts),
        )
    }
}
impl Drop for Segments {
    fn drop(&mut self) {
        if self.parts.capacity() != 0 {
            self.parts.clear();
            let _ = SPARE.try_with(|slot| slot.set(std::mem::take(&mut self.parts)));
        }
    }
}
impl fmt::Display for Segments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for chunk in self.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

mod private {
    use super::*;
    pub trait Sink {
        fn dynamic(&mut self) -> &mut String;
        fn cached(&mut self, s: &Arc<str>);
    }
    impl Sink for String {
        #[inline]
        fn dynamic(&mut self) -> &mut String {
            self
        }
        #[inline]
        fn cached(&mut self, s: &Arc<str>) {
            self.push_str(s)
        }
    }
    impl Sink for Segments {
        #[inline]
        fn dynamic(&mut self) -> &mut String {
            self.buffer.output()
        }
        #[inline]
        fn cached(&mut self, s: &Arc<str>) {
            if s.len() >= self.min_shared && self.parts.len() < 31 {
                self.share(Segment::Shared(s.clone()), s.len());
            } else {
                self.buffer.output().push_str(s)
            }
        }
    }
}
/// Destinations supported by generated templates.
pub trait Output: private::Sink {}
impl Output for String {}
impl Output for Segments {}
