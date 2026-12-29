//! The accept loop of the HTTP transport.
//!
//! It does what `axum::serve` does and adds what that lacks: a time limit on the request
//! header, and a limit on the number of open connections.

use std::io::ErrorKind;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 512;
/// Connections served by the overflow router once [`MAX_CONNECTIONS`] are open.
const MAX_OVERFLOW_CONNECTIONS: usize = 32;
const ACCEPT_RETRY_DELAY: Duration = Duration::from_secs(1);

/// How many connections are served, and how long a client may take to send a request header.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    connections: usize,
    overflow: usize,
    header_read_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: MAX_CONNECTIONS,
            overflow: MAX_OVERFLOW_CONNECTIONS,
            header_read_timeout: HEADER_READ_TIMEOUT,
        }
    }
}

async fn accept(listener: &TcpListener) -> TcpStream {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => return stream,
            // The client gave up while it was queued.
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::ConnectionRefused
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::ConnectionReset
                ) => {}
            // Mostly a shortage of descriptors, which passes as connections close.
            Err(e) => {
                tracing::error!(error = %e, "Failed to accept a connection");
                tokio::time::sleep(ACCEPT_RETRY_DELAY).await;
            }
        }
    }
}

/// Serve `app` until `shutdown`, then wait for the requests in flight.
///
/// Connections beyond the limit are served by `overflow`, and closed once that is full too.
pub(super) async fn serve(
    listener: TcpListener,
    app: Router,
    overflow: Router,
    limits: Limits,
    shutdown: CancellationToken,
) {
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_read_timeout);
    let connections = Arc::new(Semaphore::new(limits.connections));
    let overflowing = Arc::new(Semaphore::new(limits.overflow));
    let graceful = GracefulShutdown::new();

    loop {
        let stream = tokio::select! {
            stream = accept(&listener) => stream,
            () = shutdown.cancelled() => break,
        };
        let (router, permit) = if let Ok(permit) = Arc::clone(&connections).try_acquire_owned() {
            (app.clone(), permit)
        } else if let Ok(permit) = Arc::clone(&overflowing).try_acquire_owned() {
            (overflow.clone(), permit)
        } else {
            continue;
        };
        let connection =
            builder.serve_connection(TokioIo::new(stream), TowerToHyperService::new(router));
        let connection = graceful.watch(connection);
        tokio::spawn(async move {
            if let Err(e) = connection.await {
                tracing::debug!(error = %e, "Connection ended with an error");
            }
            drop(permit);
        });
    }

    drop(listener);
    graceful.shutdown().await;
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr};

    use axum::routing::get;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    async fn start(limits: Limits) -> (SocketAddr, CancellationToken) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let shutdown = CancellationToken::new();
        let app = Router::new().route("/", get(|| async { "app" }));
        let overflow = Router::new().route("/", get(|| async { "overflow" }));
        tokio::spawn(serve(listener, app, overflow, limits, shutdown.clone()));
        (addr, shutdown)
    }

    /// Everything the server sends before it closes the connection.
    async fn rest(mut client: TcpStream) -> String {
        let mut reply = String::new();
        client.read_to_string(&mut reply).await.unwrap();
        reply
    }

    async fn get_once(mut client: TcpStream) -> String {
        let request = b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
        client.write_all(request).await.unwrap();
        rest(client).await
    }

    #[tokio::test]
    async fn an_unfinished_header_closes_the_connection() {
        let limits = Limits {
            header_read_timeout: Duration::from_millis(100),
            ..Limits::default()
        };
        let (addr, _shutdown) = start(limits).await;
        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n")
            .await
            .unwrap();
        let reply = tokio::time::timeout(Duration::from_secs(5), rest(client)).await;
        assert!(!reply.unwrap().contains("app"));
    }

    #[tokio::test]
    async fn connections_over_the_limit_overflow_and_then_close() {
        let limits = Limits {
            connections: 1,
            overflow: 1,
            ..Limits::default()
        };
        let (addr, _shutdown) = start(limits).await;
        let first = TcpStream::connect(addr).await.unwrap();
        let second = TcpStream::connect(addr).await.unwrap();
        let third = TcpStream::connect(addr).await.unwrap();
        assert_eq!(rest(third).await, "");
        assert!(get_once(second).await.ends_with("overflow"));
        assert!(get_once(first).await.ends_with("app"));
    }

    #[tokio::test]
    async fn shutdown_closes_idle_connections_and_the_listener() {
        let (addr, shutdown) = start(Limits::default()).await;
        let idle = TcpStream::connect(addr).await.unwrap();
        let used = TcpStream::connect(addr).await.unwrap();
        assert!(get_once(used).await.ends_with("app"));
        shutdown.cancel();
        let closed = tokio::time::timeout(Duration::from_secs(5), rest(idle)).await;
        assert_eq!(closed.unwrap(), "");
        assert!(TcpStream::connect(addr).await.is_err());
    }
}
