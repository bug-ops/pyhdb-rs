//! Transport layer abstraction
//!
//! Supports stdio (default) and HTTP/SSE transports

#[cfg(feature = "http")]
mod auth;
#[cfg(feature = "http")]
mod http;
pub(crate) mod numbers;
mod stdio;

use std::future::Future;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::transport::io::stdio;
use tokio_util::sync::CancellationToken;

use crate::config::{Config, TransportMode};
use crate::server::ServerHandler;
use crate::transport::stdio::ScreenedTransport;
use crate::{Cause, Result, TransportError};

/// How long requests in flight may take to finish after `shutdown`.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

/// Run the MCP server with the configured transport until the client disconnects or
/// `shutdown` is cancelled.
///
/// # Errors
///
/// [`crate::Error::Transport`] if the transport cannot be started or fails.
pub async fn run_transport(
    handler: ServerHandler,
    config: &Config,
    shutdown: CancellationToken,
) -> Result<()> {
    let drain = handler.drain.clone();
    #[cfg(feature = "http")]
    let stopper_signal = shutdown.clone();
    // Cancelling the protocol layer drops replies, so it waits for the calls in flight.
    let stop = CancellationToken::new();
    let stopper = tokio::spawn({
        let (drain, stop) = (drain.clone(), stop.clone());
        async move {
            shutdown.cancelled().await;
            drain.finish(SHUTDOWN_GRACE).await;
            stop.cancel();
        }
    });
    let served = match config.transport.mode {
        TransportMode::Stdio => run_stdio(handler, stop).await,
        #[cfg(feature = "http")]
        TransportMode::Http => {
            http::run_http(
                handler,
                config.transport.http_host,
                config.transport.http_port,
                stopper_signal,
                stop,
            )
            .await
        }
        #[cfg(not(feature = "http"))]
        TransportMode::Http => Err(TransportError::HttpUnavailable.into()),
    };
    // Calls that the client no longer waits for must not commit either.
    drain.cut_off();
    stopper.abort();
    served
}

/// `None` if `serving` did not end within the grace period after `shutdown`.
async fn within_grace<T>(
    shutdown: &CancellationToken,
    serving: impl Future<Output = T>,
) -> Option<T> {
    let expired = async {
        shutdown.cancelled().await;
        tokio::time::sleep(SHUTDOWN_GRACE).await;
    };
    tokio::select! {
        output = serving => Some(output),
        () = expired => None,
    }
}

async fn run_stdio(handler: ServerHandler, shutdown: CancellationToken) -> Result<()> {
    let serving = async {
        let (input, output) = stdio();
        let transport = ScreenedTransport::new(input, output);
        let server = match handler
            .serve_with_ct(transport, shutdown.child_token())
            .await
        {
            Ok(server) => server,
            Err(_) if shutdown.is_cancelled() => return Ok(()),
            Err(e) => {
                return Err(TransportError::StdioStart(Cause::new(e)).into());
            }
        };
        server
            .waiting()
            .await
            .map_err(|e| TransportError::Stdio(Cause::new(e)))?;
        Ok(())
    };
    within_grace(&shutdown, serving).await.unwrap_or(Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn serving_is_abandoned_after_the_grace_period() {
        let shutdown = CancellationToken::new();
        shutdown.cancel();
        let started = tokio::time::Instant::now();
        let ended = within_grace(&shutdown, std::future::pending::<()>()).await;
        assert!(ended.is_none());
        assert_eq!(started.elapsed(), SHUTDOWN_GRACE);
    }
}
