use futures_util::FutureExt;
use std::{future::pending, sync::Arc, time::Duration};
use steel_template_async::{Failure, Fragment, PublicFragment, RefreshError};
use tokio::{sync::oneshot, time::advance};

const SECOND: Duration = Duration::from_secs(1);
fn slot() -> PublicFragment<&'static str> {
    PublicFragment::new(SECOND, SECOND, 5 * SECOND, 8)
}

#[tokio::test(start_paused = true)]
async fn cold_misses_share_results_and_errors() {
    let cache = slot();
    let (a, b) = tokio::join!(
        cache.get(|| async { Ok(Fragment::text("a")) }),
        cache.get(|| async { Ok(Fragment::text("b")) })
    );
    assert!(Arc::ptr_eq(&a.unwrap(), &b.unwrap()));
    cache.invalidate();
    let (a, b) = tokio::join!(
        cache.get(|| async { Err("a") }),
        cache.get(|| async { Err("b") })
    );
    assert!(Arc::ptr_eq(&a.unwrap_err(), &b.unwrap_err()));
    advance(SECOND).await;
    assert!(
        cache
            .get(|| async { Ok(Fragment::text("retry")) })
            .await
            .is_ok()
    );
}

#[tokio::test(start_paused = true)]
async fn stale_is_immediate_then_hard_expiry_waits_for_refresh() {
    let cache = slot();
    let old = cache
        .get(|| async { Ok(Fragment::text("old")) })
        .await
        .unwrap();
    advance(SECOND).await;
    let (release, wait) = oneshot::channel();
    let stale = cache
        .get(|| async move {
            wait.await.unwrap();
            Ok(Fragment::text("new"))
        })
        .now_or_never()
        .unwrap()
        .unwrap();
    assert!(Arc::ptr_eq(&old, &stale));
    assert!(Arc::ptr_eq(&old, &cache.get(pending).await.unwrap()));
    advance(SECOND).await;
    let mut blocked = Box::pin(cache.get(pending));
    assert!(blocked.as_mut().now_or_never().is_none());
    release.send(()).unwrap();
    assert_eq!(blocked.await.unwrap().as_str(), "new");
    assert_eq!(cache.get(pending).await.unwrap().as_str(), "new");
}

#[tokio::test(start_paused = true)]
async fn bounded_and_timeout_recover() {
    let cache = slot();
    let big = cache
        .get(|| async { Ok(Fragment::text("oversized")) })
        .await
        .unwrap();
    assert_eq!(big.as_str(), "oversized");
    assert!(matches!(
        &*cache.get(pending).await.unwrap_err(),
        RefreshError::Failed(Failure::Timeout)
    ));
    advance(SECOND).await;
    assert_eq!(
        cache
            .get(|| async { Ok(Fragment::text("ok")) })
            .await
            .unwrap()
            .as_str(),
        "ok"
    );
}

#[tokio::test]
async fn invalidation_prevents_old_publish() {
    let cache = slot();
    let (release, wait) = oneshot::channel();
    let mut old = Box::pin(cache.get(|| async move {
        wait.await.unwrap();
        Ok(Fragment::text("obsolete"))
    }));
    assert!(old.as_mut().now_or_never().is_none());
    cache.invalidate();
    cache
        .get(|| async { Ok(Fragment::text("current")) })
        .await
        .unwrap();
    release.send(()).unwrap();
    assert_eq!(old.await.unwrap().as_str(), "obsolete");
    assert_eq!(cache.get(pending).await.unwrap().as_str(), "current");
}

fn unexpected() -> std::future::Ready<Result<Fragment, &'static str>> {
    panic!("loaded during the pause")
}

#[tokio::test(start_paused = true)]
async fn failures_pause_loads_and_return_the_error_at_once() {
    let cache = slot().retry_after(3 * SECOND);
    let first = cache.get(|| async { Err("down") }).await.unwrap_err();
    advance(3 * SECOND - Duration::from_millis(1)).await;
    let again = cache.get(unexpected).now_or_never().unwrap().unwrap_err();
    assert!(Arc::ptr_eq(&first, &again));
    advance(Duration::from_millis(1)).await;
    // The pause ends on time, and a second failure starts a new one.
    let second = cache.get(|| async { Err("still down") }).await.unwrap_err();
    assert!(matches!(
        &*second,
        RefreshError::Failed(Failure::Load("still down"))
    ));
    let again = cache.get(unexpected).now_or_never().unwrap().unwrap_err();
    assert!(Arc::ptr_eq(&second, &again));
    advance(3 * SECOND).await;
    let html = cache.get(|| async { Ok(Fragment::text("up")) }).await;
    assert_eq!(html.unwrap().as_str(), "up");
}

#[tokio::test(start_paused = true)]
async fn stale_value_hides_the_error_until_it_expires() {
    let cache = PublicFragment::new(SECOND, 2 * SECOND, SECOND, 8).retry_after(5 * SECOND);
    let old = cache
        .get(|| async { Ok(Fragment::text("old")) })
        .await
        .unwrap();
    advance(SECOND).await;
    let stale = cache.get(|| async { Err("down") }).await.unwrap();
    assert!(Arc::ptr_eq(&old, &stale));
    // Let the background refresh fail.
    tokio::task::yield_now().await;
    let stale = cache.get(unexpected).now_or_never().unwrap().unwrap();
    assert!(Arc::ptr_eq(&old, &stale));
    advance(2 * SECOND).await;
    let error = cache.get(unexpected).now_or_never().unwrap().unwrap_err();
    assert!(matches!(
        &*error,
        RefreshError::Failed(Failure::Load("down"))
    ));
}

#[tokio::test(start_paused = true)]
async fn panics_and_timeouts_pause_loads() {
    let cache = slot();
    let error = cache.get(unexpected).await.unwrap_err();
    assert!(matches!(&*error, RefreshError::Cancelled));
    let again = cache.get(pending).now_or_never().unwrap().unwrap_err();
    assert!(Arc::ptr_eq(&error, &again));
    advance(SECOND).await;
    let error = cache.get(pending).await.unwrap_err();
    assert!(matches!(&*error, RefreshError::Failed(Failure::Timeout)));
    let again = cache.get(unexpected).now_or_never().unwrap().unwrap_err();
    assert!(Arc::ptr_eq(&error, &again));
}

#[tokio::test(start_paused = true)]
async fn invalidation_and_zero_pause_allow_an_immediate_retry() {
    let cache = slot();
    cache.get(|| async { Err("down") }).await.unwrap_err();
    cache.invalidate();
    cache
        .get(|| async { Ok(Fragment::text("up")) })
        .await
        .unwrap();

    let cache = slot().retry_after(Duration::ZERO);
    cache.get(|| async { Err("down") }).await.unwrap_err();
    cache
        .get(|| async { Ok(Fragment::text("up")) })
        .await
        .unwrap();
}
