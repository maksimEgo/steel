use steel_template_derive::AsyncTemplate;

#[derive(AsyncTemplate)]
#[template(source = "<p>{{ self.text().await }}</p>")]
struct Message<'a> {
    value: &'a str,
}
impl Message<'_> {
    async fn text(&self) -> &str {
        tokio::task::yield_now().await;
        self.value
    }
}

#[tokio::test]
async fn concurrent_renders_keep_their_own_output() {
    let a = Message { value: "x&y" };
    let b = Message { value: "<x>" };
    let (one, two) = tokio::join!(a.render_pooled_async(), b.render_pooled_async());
    assert_eq!(one.unwrap().as_str(), a.render_async().await.unwrap());
    assert_eq!(two.unwrap().as_str(), b.render_async().await.unwrap());
}

#[cfg(feature = "axum")]
mod http {
    use futures_util::StreamExt;
    use steel_template::RenderBuffer;
    use steel_template_async::{pooled_html, stream_pooled};

    fn html(content: &str) -> RenderBuffer {
        let mut buf = RenderBuffer::with_capacity(1024);
        buf.output().push_str(content);
        buf
    }

    #[tokio::test]
    async fn bytes_keep_the_allocation_until_last_owner_drops() {
        let out = html("hello");
        let ptr = out.as_ptr();
        let response = pooled_html(out);
        assert_eq!(
            response.headers()["content-type"],
            "text/html; charset=utf-8"
        );
        let mut body = response.into_body().into_data_stream();
        let bytes = body.next().await.unwrap().unwrap();
        assert_eq!(bytes.as_ptr(), ptr);
        let copy = bytes.clone();
        drop(bytes);
        drop(body);
        let other = html("other");
        assert_ne!(other.as_ptr(), ptr);
        assert_eq!(copy, "hello");
        drop(copy);
        assert_eq!(html("again").as_ptr(), ptr);
    }

    #[tokio::test]
    async fn head_is_yielded_first_and_disconnect_drops_the_tail() {
        let (guard, cancelled) = tokio::sync::oneshot::channel::<()>();
        let response = stream_pooled(html("head"), async move {
            let _guard = guard;
            std::future::pending::<Result<RenderBuffer, std::io::Error>>().await
        });
        let mut body = response.into_body().into_data_stream();
        assert_eq!(body.next().await.unwrap().unwrap(), "head");
        drop(body);
        assert!(cancelled.await.is_err());
    }

    #[tokio::test]
    async fn failed_tail_terminates_the_stream() {
        let response = stream_pooled(html("head"), async { Err(std::io::Error::other("failed")) });
        let mut body = response.into_body().into_data_stream();
        assert_eq!(body.next().await.unwrap().unwrap(), "head");
        assert!(body.next().await.unwrap().is_err());
        assert!(body.next().await.is_none());
        assert!(body.next().await.is_none());
    }
}

#[tokio::test]
async fn collecting_moves_the_first_owned_chunk_and_reuses_capacity() {
    use steel_template_async::{Fragment, Page};
    let mut prefix = String::with_capacity(128);
    prefix.push_str("first");
    let ptr = prefix.as_ptr();
    let html = Page::<()>::new(std::num::NonZeroUsize::MIN)
        .ready(Fragment::html(prefix))
        .literal("second")
        .render_async()
        .await
        .unwrap();
    assert_eq!(html, "firstsecond");
    assert_eq!(html.as_ptr(), ptr);
}

#[tokio::test]
async fn pooled_collection_discards_partial_results_on_error() {
    use steel_template_async::{Fragment, Page};
    let window = std::num::NonZeroUsize::MIN;
    let failed = Page::new(window)
        .literal("partial")
        .component(async { Err("failed") })
        .render_pooled_async()
        .await;
    assert_eq!(failed.err(), Some("failed"));
    let html = Page::<()>::new(window)
        .literal("<p>")
        .ready(Fragment::text("<&>"))
        .literal("</p>")
        .render_pooled_async()
        .await
        .unwrap();
    assert_eq!(html.as_str(), "<p>&lt;&amp;&gt;</p>");
}

#[tokio::test]
async fn async_segments_preserve_escaping() {
    #[derive(AsyncTemplate)]
    #[template(segmented, source = "<p>{{ self.text().await }}</p>")]
    struct AsyncMessage {}
    impl AsyncMessage {
        async fn text(&self) -> &'static str {
            tokio::task::yield_now().await;
            "A&B"
        }
    }
    assert_eq!(
        AsyncMessage {}
            .render_segmented_async()
            .await
            .unwrap()
            .to_string(),
        "<p>A&amp;B</p>"
    );
}

#[cfg(feature = "axum")]
#[tokio::test]
async fn segmented_http_reuses_storage_and_survives_disconnect() {
    use futures_util::StreamExt;
    use steel_template::{Segments, SnapshotCache};
    let revision = std::sync::Arc::new(());
    let slots = SnapshotCache::new().snapshot(&revision, 1);
    slots
        .append(0, &mut String::new(), |s| {
            s.push_str(&"x".repeat(1200));
            Ok(())
        })
        .unwrap();
    let mut output = Segments::with_capacity(16);
    output.push('A');
    output.push_str(include_str!("../../README.md"));
    slots.append(0, &mut output, |_| panic!()).unwrap();
    output.push('B');
    let ptrs = output.chunks().map(str::as_ptr).collect::<Vec<_>>();
    let response = steel_template_async::segmented_html(output);
    let mut body = response.into_body().into_data_stream();
    let mut retained = vec![];
    for ptr in ptrs {
        let bytes = body.next().await.unwrap().unwrap();
        assert_eq!(ptr, bytes.as_ptr());
        retained.push(bytes);
    }
    assert!(body.next().await.is_none());
    drop(body);
    drop(slots);
    assert_eq!(retained[2], "x".repeat(1200));
    assert_eq!(retained[3], "B");
    let mut cancelled = Segments::with_capacity(4);
    cancelled.push('Q');
    cancelled.push_str(include_str!("../../README.md"));
    let mut body = steel_template_async::segmented_html(cancelled)
        .into_body()
        .into_data_stream();
    let first = body.next().await.unwrap().unwrap();
    drop(body);
    assert_eq!(first, "Q");
}
