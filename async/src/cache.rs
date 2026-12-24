use crate::{Failure, Fragment, deadline};
use futures_util::FutureExt;
use std::{
    panic::AssertUnwindSafe,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::watch, time::Instant};

/// One bounded slot for a public HTML fragment. Scope each instance to one
/// locale and content variant. Never store per-request or private content.
pub struct PublicFragment<E> {
    state: Arc<Mutex<State<E>>>,
    fresh: Duration,
    usable: Duration,
    timeout: Duration,
    max_bytes: usize,
    retry_after: Duration,
}

#[derive(Debug)]
pub enum RefreshError<E> {
    Failed(Failure<E>),
    /// The loader panicked or its runtime shut down.
    Cancelled,
}

type Loaded<E> = Result<Arc<Fragment>, Arc<RefreshError<E>>>;
struct State<E> {
    value: Option<(Instant, Arc<Fragment>)>,
    loading: Option<watch::Receiver<Option<Loaded<E>>>>,
    failed: Option<(Instant, Arc<RefreshError<E>>)>,
}

impl<E: Send + Sync + 'static> PublicFragment<E> {
    /// Pause between a failed load and the next attempt, unless changed with
    /// [`retry_after`](Self::retry_after).
    pub const RETRY_AFTER: Duration = Duration::from_secs(1);

    pub fn new(fresh: Duration, stale: Duration, timeout: Duration, max_bytes: usize) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                value: None,
                loading: None,
                failed: None,
            })),
            fresh,
            usable: fresh.saturating_add(stale),
            timeout,
            max_bytes,
            retry_after: Self::RETRY_AFTER,
        }
    }

    /// Set the pause after a failed load. Until it ends, calls do not start a
    /// new load. They return a stale value if there is one, otherwise the last
    /// error immediately. Zero lets the next call retry at once.
    #[must_use]
    pub fn retry_after(mut self, pause: Duration) -> Self {
        self.retry_after = pause;
        self
    }

    /// Detach an old refresh. Existing waiters can finish, but its result
    /// cannot repopulate the slot. The next call loads without a pause.
    pub fn invalidate(&self) {
        let mut state = self.state.lock().unwrap();
        state.value = None;
        state.loading = None;
        state.failed = None;
    }

    /// Share a single load including errors. A failure pauses further loads,
    /// see [`retry_after`](Self::retry_after). A stale hit returns immediately
    /// while one Tokio task refreshes the entry. Cold callers wait for it.
    /// The refresh survives client disconnects until its deadline.
    pub async fn get<F, Fut>(&self, load: F) -> Loaded<E>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<Fragment, E>> + Send + 'static,
    {
        let mut wait = {
            let mut state = self.state.lock().unwrap();
            let stale = if let Some((at, html)) = &state.value {
                let age = at.elapsed();
                if age < self.fresh {
                    return Ok(html.clone());
                }
                (age < self.usable).then(|| html.clone())
            } else {
                None
            };

            if state
                .loading
                .as_ref()
                .is_none_or(|rx| rx.has_changed().is_err())
            {
                if let Some((at, error)) = &state.failed
                    && at.elapsed() < self.retry_after
                {
                    return stale.ok_or_else(|| error.clone());
                }
                let (tx, rx) = watch::channel(None);
                state.loading = Some(rx.clone());
                let shared = self.state.clone();
                let timeout = self.timeout;
                let limit = self.max_bytes;
                tokio::spawn(async move {
                    // A panic must also be recorded, or it would skip the pause.
                    let load = AssertUnwindSafe(deadline(timeout, async { load().await }));
                    let result = match load.catch_unwind().await {
                        Ok(Ok(mut fragment)) => {
                            fragment.0.to_mut().shrink_to_fit();
                            Ok(Arc::new(fragment))
                        }
                        Ok(Err(e)) => Err(Arc::new(RefreshError::Failed(e))),
                        Err(_) => Err(Arc::new(RefreshError::Cancelled)),
                    };
                    let mut state = shared.lock().unwrap();
                    if state
                        .loading
                        .as_ref()
                        .is_some_and(|current| current.same_channel(&rx))
                    {
                        state.loading = None;
                        match &result {
                            Ok(html) => {
                                state.failed = None;
                                state.value =
                                    (html.0.len() <= limit).then(|| (Instant::now(), html.clone()));
                            }
                            Err(error) => state.failed = Some((Instant::now(), error.clone())),
                        }
                    }
                    drop(state);
                    let _ = tx.send(Some(result));
                });
            }
            if let Some(html) = stale {
                return Ok(html);
            }
            state.loading.as_ref().unwrap().clone()
        };
        wait.changed()
            .await
            .map_err(|_| Arc::new(RefreshError::Cancelled))?;
        wait.borrow_and_update().as_ref().unwrap().clone()
    }
}
