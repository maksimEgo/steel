use futures_util::{FutureExt, StreamExt};
use std::{future::pending, num::NonZeroUsize, time::Duration};
use steel_template_async::{Failure, Fragment, Page, deadline, parallel};
use steel_template_derive::AsyncTemplate;
use tokio::sync::oneshot;

#[derive(AsyncTemplate)]
#[template(source = "<p>{{ self.label().await }}</p>")]
struct Greeting<'a> {
    name: &'a str,
}
impl Greeting<'_> {
    async fn label(&self) -> &str {
        tokio::task::yield_now().await;
        self.name
    }
}

#[tokio::test]
async fn derives_escape_and_append() {
    let page = Greeting { name: "<&>" };
    let mut prefix = String::from("before");
    page.render_into_async(&mut prefix).await.unwrap();
    assert_eq!(page.render_async().await.unwrap(), "<p>&lt;&amp;&gt;</p>");
    assert_eq!(prefix, "before<p>&lt;&amp;&gt;</p>");
    assert_eq!(
        Fragment::text("<&>\"'").as_str(),
        "&lt;&amp;&gt;&quot;&#039;"
    );
}

#[tokio::test(start_paused = true)]
async fn typed_concurrency_and_deadlines() {
    let now = tokio::time::Instant::now();
    let wait = Duration::from_secs(1);
    let name = String::from("hello");
    let pair = parallel!(
        async {
            tokio::time::sleep(wait).await;
            Ok::<_, ()>(name.as_str())
        },
        async {
            tokio::time::sleep(wait).await;
            Ok(7)
        }
    )
    .unwrap();
    assert_eq!(pair, ("hello", 7));
    assert_eq!(now.elapsed(), wait);
    assert_eq!(
        deadline(wait, pending::<Result<(), ()>>()).await,
        Err(Failure::Timeout)
    );
    assert_eq!(
        deadline(wait, async { Err::<(), _>(42) }).await,
        Err(Failure::Load(42))
    );
}

#[tokio::test]
async fn window_preserves_order_and_cancels_on_drop() {
    let (release, wait) = oneshot::channel();
    let (ready, mut started) = oneshot::channel();
    let (last, mut tail) = oneshot::channel();
    let (guard, cancelled) = oneshot::channel::<()>();
    let page = Page::<()>::new(NonZeroUsize::new(2).unwrap())
        .component(async move {
            wait.await.unwrap();
            Ok(Fragment::text("first"))
        })
        .component(async move {
            ready.send(()).unwrap();
            Ok(Fragment::text("second"))
        })
        .component(async move {
            let _guard = guard;
            last.send(()).unwrap();
            pending().await
        });
    let mut chunks = Box::pin(page.stream());
    assert!(chunks.next().now_or_never().is_none());
    started.try_recv().unwrap();
    assert_eq!(tail.try_recv(), Err(oneshot::error::TryRecvError::Empty));
    release.send(()).unwrap();
    assert_eq!(chunks.next().await.unwrap().unwrap(), "first");
    assert_eq!(chunks.next().await.unwrap().unwrap(), "second");
    assert!(chunks.next().now_or_never().is_none());
    tail.await.unwrap();
    drop(chunks);
    assert!(cancelled.await.is_err());
}

#[tokio::test]
async fn errors_are_terminal() {
    let page = || {
        Page::new(NonZeroUsize::MIN)
            .literal("head")
            .component(async { Err("failure") })
            .literal("tail")
    };
    assert_eq!(page().render_async().await, Err("failure"));
    let mut chunks = Box::pin(page().stream());
    assert!(chunks.next().await.unwrap().is_ok());
    assert_eq!(chunks.next().await, Some(Err("failure")));
    assert_eq!(chunks.next().await, None);
}

#[cfg(feature = "axum")]
#[tokio::test]
async fn axum_head_precedes_blocked_body() {
    use axum::response::IntoResponse;
    let (tx, rx) = oneshot::channel();
    let response = Page::<std::io::Error>::new(NonZeroUsize::new(2).unwrap())
        .literal("<head></head>")
        .component(async move {
            rx.await.unwrap();
            Ok(Fragment::text("a & b"))
        })
        .into_response();
    assert_eq!(
        response.headers()["content-type"],
        "text/html; charset=utf-8"
    );
    let mut body = response.into_body().into_data_stream();
    assert_eq!(
        body.next().now_or_never().unwrap().unwrap().unwrap(),
        "<head></head>"
    );
    assert!(body.next().now_or_never().is_none());
    tx.send(()).unwrap();
    assert_eq!(body.next().await.unwrap().unwrap(), "a &amp; b");
    assert!(body.next().await.is_none());
}

#[tokio::test]
async fn static_chunk_borrows_original_html() {
    let page = Page::<()>::new(NonZeroUsize::MIN).literal("abc");
    assert!(matches!(
        Box::pin(page.stream()).next().await,
        Some(Ok(std::borrow::Cow::Borrowed("abc")))
    ));
}

#[tokio::test]
async fn parallel_error_drops_siblings() {
    let (guard, cancelled) = oneshot::channel::<()>();
    let result = parallel!(
        async move {
            let _guard = guard;
            pending::<Result<(), ()>>().await
        },
        async { Err::<(), _>(()) }
    );
    assert_eq!(result, Err(()));
    assert!(cancelled.await.is_err());
}

#[tokio::test]
async fn ready_prefix_precedes_all_loader_work_with_window_one() {
    let (tx, mut rx) = oneshot::channel();
    let page = Page::<()>::new(NonZeroUsize::MIN)
        .ready(Fragment::html(String::from("<head></head>")))
        .component(async move {
            tx.send(()).unwrap();
            Ok(Fragment::text("one & two"))
        });
    let mut chunks = Box::pin(page.stream());
    assert_eq!(chunks.next().await.unwrap().unwrap(), "<head></head>");
    assert_eq!(rx.try_recv(), Err(oneshot::error::TryRecvError::Empty));
    assert_eq!(chunks.next().await.unwrap().unwrap(), "one &amp; two");
    rx.await.unwrap();
    assert!(chunks.next().await.is_none());
}

#[tokio::test]
async fn polling_after_end_is_safe_for_compression_middleware() {
    for result in [Ok(Fragment::text("ok")), Err("error")] {
        let page = Page::new(NonZeroUsize::MIN).component(async { result });
        let mut chunks = Box::pin(page.stream());
        assert!(chunks.next().await.is_some());
        for _ in 0..3 {
            assert!(chunks.next().await.is_none());
        }
    }
}
