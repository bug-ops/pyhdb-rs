//! Letting tool calls finish when the server shuts down.

use std::future::Future;
use std::time::Duration;

use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

/// How long a cut off call may take to answer.
const CUT_OFF_TIMEOUT: Duration = Duration::from_secs(1);

/// The transport has no signal for a reply that has left it, so it gets this long.
const FLUSH_DELAY: Duration = Duration::from_millis(250);

/// Tracks the tool calls in flight; clones share their state.
#[derive(Debug, Clone, Default)]
pub struct Drain {
    closing: CancellationToken,
    cut_off: CancellationToken,
    calls: TaskTracker,
}

impl Drain {
    /// `None` if the call was refused or cut off; a cut off call is not polled again, so
    /// it can no longer commit.
    pub async fn run<T>(&self, call: impl Future<Output = T>) -> Option<T> {
        let _in_flight = self.calls.token();
        if self.closing.is_cancelled() {
            return None;
        }
        tokio::select! {
            biased;
            () = self.cut_off.cancelled() => None,
            output = call => Some(output),
        }
    }

    /// Run `task` on the runtime, detached from the call that started it, and have
    /// [`finish`](Self::finish) wait for it.
    pub fn spawn<T: Send + 'static>(
        &self,
        task: impl Future<Output = T> + Send + 'static,
    ) -> JoinHandle<T> {
        self.calls.spawn(task)
    }

    /// Cut off every call that is still running.
    pub fn cut_off(&self) {
        self.cut_off.cancel();
    }

    /// Refuse new calls and wait for the running ones, cutting them off after `grace`.
    pub async fn finish(&self, grace: Duration) {
        self.closing.cancel();
        self.calls.close();
        if tokio::time::timeout(grace, self.calls.wait())
            .await
            .is_err()
        {
            self.cut_off();
            if tokio::time::timeout(CUT_OFF_TIMEOUT, self.calls.wait())
                .await
                .is_err()
            {
                tracing::warn!("tool calls still running at shutdown");
            }
        }
        tokio::time::sleep(FLUSH_DELAY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn running_calls_finish_and_new_ones_are_refused() {
        let drain = Drain::default();
        let running = drain.run(tokio::time::sleep(Duration::from_secs(3)));
        let shutdown = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            tokio::join!(drain.finish(Duration::from_secs(10)), async {
                assert!(drain.run(async {}).await.is_none());
            });
        };
        let (finished, ()) = tokio::join!(running, shutdown);
        assert!(finished.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn a_spawned_task_outlives_its_caller_and_is_waited_for() {
        let drain = Drain::default();
        let started = tokio::time::Instant::now();
        drop(drain.spawn(tokio::time::sleep(Duration::from_secs(3))));
        drain.finish(Duration::from_secs(10)).await;
        assert_eq!(started.elapsed(), Duration::from_secs(3) + FLUSH_DELAY);
    }

    #[tokio::test(start_paused = true)]
    async fn calls_outlasting_the_grace_period_are_cut_off() {
        let drain = Drain::default();
        let started = tokio::time::Instant::now();
        let (outcome, ()) = tokio::join!(
            drain.run(std::future::pending::<()>()),
            drain.finish(Duration::from_secs(10))
        );
        assert!(outcome.is_none());
        assert_eq!(started.elapsed(), Duration::from_secs(10) + FLUSH_DELAY);
    }
}
