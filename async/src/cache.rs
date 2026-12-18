use crate::{Failure, Fragment, deadline};
use std::{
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
}

#[derive(Debug)]
pub enum RefreshError<E> {
    Failed(Failure<E>),
    Cancelled,
}

type Loaded<E> = Result<Arc<Fragment>, Arc<RefreshError<E>>>;
struct State<E> {
    value: Option<(Instant, Arc<Fragment>)>,
    loading: Option<watch::Receiver<Option<Loaded<E>>>>,
}

impl<E: Send + Sync + 'static> PublicFragment<E> {
    pub fn new(fresh: Duration, stale: Duration, timeout: Duration, max_bytes: usize) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                value: None,
                loading: None,
            })),
            fresh,
            usable: fresh.saturating_add(stale),
            timeout,
            max_bytes,
        }
    }

    /// Detach an old refresh. Existing waiters can finish, but its result
    /// cannot repopulate the slot.
    pub fn invalidate(&self) {
        let mut state = self.state.lock().unwrap();
        state.value = None;
        state.loading = None;
    }

    /// Share a single load including errors. A stale hit returns immediately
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
                let (tx, rx) = watch::channel(None);
                state.loading = Some(rx.clone());
                let shared = self.state.clone();
                let timeout = self.timeout;
                let limit = self.max_bytes;
                tokio::spawn(async move {
                    let result = deadline(timeout, async { load().await })
                        .await
                        .map(|mut fragment| {
                            fragment.0.to_mut().shrink_to_fit();
                            Arc::new(fragment)
                        })
                        .map_err(|e| Arc::new(RefreshError::Failed(e)));
                    let mut state = shared.lock().unwrap();
                    if state
                        .loading
                        .as_ref()
                        .is_some_and(|current| current.same_channel(&rx))
                    {
                        state.loading = None;
                        if let Ok(html) = &result {
                            state.value =
                                (html.0.len() <= limit).then(|| (Instant::now(), html.clone()));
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
