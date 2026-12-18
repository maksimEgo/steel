#![doc = include_str!("../README.md")]
//! Concurrent loaders and ordered, demand-driven HTML output.
mod cache;
pub use cache::{PublicFragment, RefreshError};
use futures_util::{
    Stream, StreamExt, TryStreamExt,
    future::{BoxFuture, Either, Ready, ready},
    stream,
};
use std::{borrow::Cow, num::NonZeroUsize, time::Duration};

/// Prepare independent typed values on the current task. Returns on the first
/// error and drops the remaining futures. No work is spawned.
pub use tokio::try_join as parallel;

#[derive(Debug, PartialEq, Eq)]
pub enum Failure<E> {
    Timeout,
    Load(E),
}

/// Bound one optional component. A timeout drops its future. Required
/// components can propagate the failure instead of choosing a fallback.
pub async fn deadline<T, E>(
    limit: Duration,
    load: impl Future<Output = Result<T, E>>,
) -> Result<T, Failure<E>> {
    tokio::time::timeout(limit, load)
        .await
        .map_err(|_| Failure::Timeout)?
        .map_err(Failure::Load)
}

/// HTML body content. Use text for untrusted values and html only for trusted
/// markup, such as the completed output of a Steel template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment(Cow<'static, str>);

impl Fragment {
    pub fn text(text: &str) -> Self {
        let mut out = String::with_capacity(text.len());
        steel_template::escape_str(&mut out, text);
        Self(Cow::Owned(out))
    }
    pub fn html(rendered: impl Into<String>) -> Self {
        Self(Cow::Owned(rendered.into()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

type Part<'a, E> = Either<Ready<Result<Fragment, E>>, BoxFuture<'a, Result<Fragment, E>>>;

/// Components may borrow request data until render_async completes.
/// Keep the concurrency window small for large fragments and connection pools.
pub struct Page<'a, E> {
    parts: Vec<Part<'a, E>>,
    limit: NonZeroUsize,
}

impl<'a, E: Send + 'a> Page<'a, E> {
    pub fn new(limit: NonZeroUsize) -> Self {
        Self {
            parts: Vec::new(),
            limit,
        }
    }
    pub fn component(
        mut self,
        load: impl Future<Output = Result<Fragment, E>> + Send + 'a,
    ) -> Self {
        self.parts.push(Either::Right(Box::pin(load)));
        self
    }
    /// Queue an already rendered fragment without boxing a future.
    pub fn ready(mut self, part: Fragment) -> Self {
        self.parts.push(Either::Left(ready(Ok(part))));
        self
    }
    /// Emit trusted static markup without allocating a future or a String.
    pub fn literal(self, html: &'static str) -> Self {
        self.ready(Fragment(Cow::Borrowed(html)))
    }
    /// Results are committed in template order. Stopping consumption bounds
    /// read-ahead to the window. Dropping this stream drops its in-flight jobs.
    pub fn stream(self) -> impl Stream<Item = Result<Cow<'static, str>, E>> + Send + 'a {
        let queue = stream::iter(self.parts).buffered(self.limit.get());
        stream::unfold(Some(queue), |state| async move {
            let mut queue = state?;
            match queue.next().await? {
                Ok(part) => Some((Ok(part.0), Some(queue))),
                Err(err) => Some((Err(err), None)),
            }
        })
        .fuse()
    }
    /// Collect into a reusable buffer. An error drops the partial response.
    pub async fn render_pooled_async(self) -> Result<steel_template::RenderBuffer, E> {
        self.stream()
            .try_fold(
                steel_template::RenderBuffer::with_capacity(0),
                |mut out, chunk| async move {
                    out.output().push_str(&chunk);
                    Ok(out)
                },
            )
            .await
    }
    /// Collect atomically when headers must remain mutable until all work succeeds.
    pub async fn render_async(self) -> Result<String, E> {
        self.stream()
            .try_fold(String::new(), |mut out, chunk| async move {
                if out.capacity() == 0 {
                    return Ok(chunk.into_owned());
                }
                out.push_str(&chunk);
                Ok(out)
            })
            .await
    }
}

#[cfg(feature = "axum")]
impl<E: Into<axum::BoxError> + Send + 'static> axum::response::IntoResponse for Page<'static, E> {
    fn into_response(self) -> axum::response::Response {
        use axum::{body::Body, http::header::CONTENT_TYPE};
        (
            [(CONTENT_TYPE, "text/html; charset=utf-8")],
            Body::from_stream(self.stream().map_ok(|chunk| match chunk {
                Cow::Borrowed(s) => axum::body::Bytes::from_static(s.as_bytes()),
                Cow::Owned(s) => axum::body::Bytes::from(s),
            })),
        )
            .into_response()
    }
}

/// Transfer a pooled buffer to the HTTP body. Its last Bytes owner returns
/// the allocation to the pool, including when the connection is closed.
#[cfg(feature = "axum")]
pub fn pooled_html(html: steel_template::RenderBuffer) -> axum::response::Response {
    use axum::response::IntoResponse;
    axum::response::Html(axum::body::Bytes::from_owner(html)).into_response()
}

/// Yield a completed head before polling the body future. Errors in the body
/// terminate the response after headers have already been sent.
#[cfg(feature = "axum")]
pub fn stream_pooled<E>(
    head: steel_template::RenderBuffer,
    tail: impl Future<Output = Result<steel_template::RenderBuffer, E>> + Send + 'static,
) -> axum::response::Response
where
    E: Into<axum::BoxError> + Send + 'static,
{
    use axum::{
        body::{Body, Bytes},
        response::IntoResponse,
    };
    let first = stream::once(std::future::ready(Ok::<_, E>(Bytes::from_owner(head))));
    let rest = stream::once(async move { tail.await.map(Bytes::from_owner) });
    axum::response::Html(Body::from_stream(first.chain(rest).fuse())).into_response()
}

/// Send completed HTML in order without flattening the dynamic buffer,
/// static literals or cached revision blocks into one String.
#[cfg(feature = "axum")]
pub fn segmented_html(html: steel_template::Segments) -> axum::response::Response {
    use axum::{
        body::{Body, Bytes},
        response::IntoResponse,
    };
    use steel_template::Segment;
    struct Shared(std::sync::Arc<str>);
    impl AsRef<[u8]> for Shared {
        fn as_ref(&self) -> &[u8] {
            self.0.as_bytes()
        }
    }
    let (buffer, parts) = html.into_parts();
    let bytes = Bytes::from_owner(buffer);
    let frames = parts.into_iter().map(move |part| {
        Ok::<_, std::convert::Infallible>(match part {
            Segment::Static(s) => Bytes::from_static(s.as_bytes()),
            Segment::Shared(s) => Bytes::from_owner(Shared(s)),
            Segment::Dynamic(range) => bytes.slice(range),
        })
    });
    axum::response::Html(Body::from_stream(stream::iter(frames))).into_response()
}
