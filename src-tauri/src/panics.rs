//! What lets Agion go on when a piece of its code fails: the work that failed
//! ends with an error, and the rest does not notice.

use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use futures_util::FutureExt;

/// A watch that failed starts again after this.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 60_000 });

/// A lock held by code that failed still opens. The lists and caches behind
/// them stay usable, and refusing them would break every use until the next launch.
pub trait Held<T> {
    fn held(&self) -> MutexGuard<'_, T>;
}

impl<T> Held<T> for Mutex<T> {
    fn held(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// What `work` gives, or None when its code failed. The journal has the reason.
pub async fn caught<T>(work: impl Future<Output = T>) -> Option<T> {
    AssertUnwindSafe(work).catch_unwind().await.ok()
}

/// Runs a watch that lasts as long as Agion, and starts it again when it fails.
pub async fn watched<F: Future<Output = ()>>(watch: impl Fn() -> F) {
    while caught(watch()).await.is_none() {
        tokio::time::sleep(PAUSE).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn work_that_fails_ends_alone() {
        assert_eq!(caught(async { 3 }).await, Some(3));
        let failed: Option<()> = caught(async {
            tokio::task::yield_now().await;
            panic!("panne voulue par le test")
        })
        .await;
        assert!(failed.is_none());
    }

    #[tokio::test]
    async fn a_watch_that_fails_starts_again() {
        let tries = AtomicU32::new(0);
        watched(|| async {
            if tries.fetch_add(1, Ordering::Relaxed) < 2 {
                panic!("panne voulue par le test");
            }
        })
        .await;
        assert_eq!(tries.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn a_lock_opens_after_a_failure() {
        let list = Arc::new(Mutex::new(vec![1]));
        let other = list.clone();
        let failed = std::thread::spawn(move || {
            let _guard = other.lock().unwrap();
            panic!("panne voulue par le test");
        })
        .join();
        assert!(failed.is_err() && list.lock().is_err());
        list.held().push(2);
        assert_eq!(*list.held(), [1, 2]);
    }
}
