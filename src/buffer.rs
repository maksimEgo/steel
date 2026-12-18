use std::{cell::Cell, ops::Deref};

thread_local! {
    static SPARE: Cell<String> = const { Cell::new(String::new()) };
}

/// An owned HTML response. The dropping thread retains at most one empty
/// allocation, up to 256 KiB. The buffer is never shared by live responses.
/// Clearing the length does not erase the backing memory.
#[must_use]
pub struct RenderBuffer(String);

impl RenderBuffer {
    pub(crate) fn empty() -> Self {
        Self(String::new())
    }
    pub const RETAIN_LIMIT: usize = 256 * 1024;

    pub fn with_capacity(capacity: usize) -> Self {
        let mut out = if capacity <= Self::RETAIN_LIMIT {
            SPARE.try_with(Cell::take).unwrap_or_default()
        } else {
            String::new()
        };
        out.reserve(capacity);
        Self(out)
    }

    /// Borrow the destination for render_into or other append operations.
    pub fn output(&mut self) -> &mut String {
        &mut self.0
    }

    /// Transfer ownership without returning this allocation to the pool.
    pub fn into_string(mut self) -> String {
        std::mem::take(&mut self.0)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn capacity(&self) -> usize {
        self.0.capacity()
    }
}

impl Deref for RenderBuffer {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<[u8]> for RenderBuffer {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl Drop for RenderBuffer {
    fn drop(&mut self) {
        if self.0.capacity() == 0 || self.0.capacity() > Self::RETAIN_LIMIT {
            return;
        }
        self.0.clear();
        let _ = SPARE.try_with(|spare| {
            let old = spare.take();
            spare.set(if old.capacity() > self.0.capacity() {
                old
            } else {
                std::mem::take(&mut self.0)
            });
        });
    }
}

impl crate::CapacityHint {
    /// Render with the same adaptive reservation as render(), returning the
    /// allocation to the thread-local pool on failure or response drop.
    pub fn render_pooled<E>(
        &self,
        write: impl FnOnce(&mut String) -> Result<(), E>,
    ) -> Result<RenderBuffer, E> {
        let mut html = RenderBuffer::with_capacity(self.capacity());
        write(html.output())?;
        self.observe(html.len());
        Ok(html)
    }
}
