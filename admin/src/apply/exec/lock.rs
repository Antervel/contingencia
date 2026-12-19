#![allow(dead_code)]

use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::{Mutex, MutexGuard};

fn lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Acquire the global apply lock, waiting at most `timeout`.
///
/// The lock is global: a second apply waits (up to the limit)
/// and is then refused as busy.
pub async fn acquire(timeout: Duration) -> Option<MutexGuard<'static, ()>> {
    match tokio::time::timeout(timeout, lock().lock()).await {
        Ok(guard) => Some(guard),
        Err(_) => None,
    }
}

/// Whether an apply holds the lock now (the pages say so instead of
/// queueing a change silently, ticket E4-11).
pub fn busy() -> bool {
    lock().try_lock().is_err()
}

/// The timeout for the global lock (ticket E4-07, step 2:
/// wait for a limited time and then refuse with a clear
/// message).
pub const LOCK_TIMEOUT: Duration = Duration::from_secs(30);

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lock_is_serialized() {
        let first = acquire(Duration::from_secs(5)).await;
        assert!(first.is_some());
        // While the first holder keeps the lock, a second
        // acquire with a short timeout fails.
        let second =
            tokio::time::timeout(Duration::from_millis(200), acquire(Duration::from_secs(5))).await;
        assert!(second.is_err());
        drop(first);
    }

    #[tokio::test]
    async fn lock_is_available_again_after_release() {
        // Wait for the other tests to release the lock: the apply and
        // reconcile tests running in parallel hold it in turn, so wait as
        // long as a real apply would.
        assert!(
            acquire(LOCK_TIMEOUT).await.is_some(),
            "the lock was never released"
        );
    }
}
