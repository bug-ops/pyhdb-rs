//! Newline-delimited transport that screens every line before the protocol layer parses it.

use std::io;
use std::time::Duration;

use rmcp::RoleServer;
use rmcp::model::ServerJsonRpcMessage;
use rmcp::service::{RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::transport::Transport;
use rmcp::transport::async_rw::{AsyncRwTransport, DEFAULT_MAX_LINE_LENGTH};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, DuplexStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_util::task::AbortOnDropHandle;

use super::numbers;

const PIPE_BYTES: usize = 64 * 1024;

/// Refusals that may wait for the output before no further input is read.
const MAX_PENDING_REFUSALS: usize = 16;

/// A peer that stopped reading must not keep the transport from closing.
const CLOSE_GRACE: Duration = Duration::from_secs(1);

/// rmcp's line transport behind [`numbers::inspect`]; refused lines are answered here.
pub(super) struct ScreenedTransport<W: AsyncWrite> {
    inner: AsyncRwTransport<RoleServer, DuplexStream, W>,
    refusals: mpsc::Receiver<ServerJsonRpcMessage>,
    sending: JoinSet<()>,
    _forwarder: AbortOnDropHandle<()>,
}

impl<W: AsyncWrite + Send + Unpin + 'static> ScreenedTransport<W> {
    pub(super) fn new(input: impl AsyncRead + Send + Unpin + 'static, output: W) -> Self {
        let (screened, forward) = tokio::io::duplex(PIPE_BYTES);
        let (refuse, refusals) = mpsc::channel(MAX_PENDING_REFUSALS);
        let forwarder = tokio::spawn(async move {
            if let Err(error) = screen(input, forward, refuse).await {
                tracing::error!("Error reading from stream: {error}");
            }
        });
        Self {
            inner: AsyncRwTransport::new_server(screened, output),
            refusals,
            sending: JoinSet::new(),
            _forwarder: AbortOnDropHandle::new(forwarder),
        }
    }

    /// Wait up to [`CLOSE_GRACE`] for the refusals being sent, then abort them.
    async fn flush_refusals(&mut self) {
        let sent = async { while self.sending.join_next().await.is_some() {} };
        if tokio::time::timeout(CLOSE_GRACE, sent).await.is_err() {
            // An unfinished send holds the writer lock that closing needs.
            self.sending.shutdown().await;
        }
    }

    fn reply(&mut self, refusal: ServerJsonRpcMessage) {
        let send = self.inner.send(refusal);
        self.sending.spawn(async move {
            if let Err(error) = send.await {
                tracing::debug!("Could not send a refusal: {error}");
            }
        });
    }
}

/// Copy lines from `input` to `forward`, diverting refused ones to `refuse`.
async fn screen(
    input: impl AsyncRead + Unpin,
    mut forward: DuplexStream,
    refuse: mpsc::Sender<ServerJsonRpcMessage>,
) -> io::Result<()> {
    let mut input = BufReader::new(input);
    let mut line = Vec::new();
    // rmcp discards longer lines itself, so they are streamed through unbuffered.
    let mut oversized = false;
    loop {
        let available = input.fill_buf().await?;
        if available.is_empty() {
            return Ok(());
        }
        let newline = available.iter().position(|&byte| byte == b'\n');
        let take = newline.map_or(available.len(), |index| index + 1);
        if !oversized && line.len().saturating_add(take) > DEFAULT_MAX_LINE_LENGTH {
            oversized = true;
            forward.write_all(&line).await?;
            line = Vec::new();
        }
        if oversized {
            forward.write_all(&available[..take]).await?;
        } else {
            line.extend_from_slice(&available[..take]);
        }
        input.consume(take);
        if newline.is_none() {
            continue;
        }
        if !oversized {
            match numbers::inspect(&line[..line.len() - 1]) {
                Some(refusal) => {
                    if refuse.send(refusal).await.is_err() {
                        return Ok(());
                    }
                }
                None => forward.write_all(&line).await?,
            }
        }
        oversized = false;
        line.clear();
    }
}

impl<W: AsyncWrite + Send + Unpin + 'static> Transport<RoleServer> for ScreenedTransport<W> {
    type Error = io::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = io::Result<()>> + Send + 'static {
        self.inner.send(item)
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        loop {
            // Every branch is cancel safe, as the service loop drops this future at will.
            tokio::select! {
                biased;
                Some(refusal) = self.refusals.recv(),
                    if self.sending.len() < MAX_PENDING_REFUSALS => self.reply(refusal),
                Some(_) = self.sending.join_next() => {}
                message = self.inner.receive() => {
                    if message.is_none() {
                        while let Ok(refusal) = self.refusals.try_recv() {
                            self.reply(refusal);
                        }
                        // Before the handshake the transport is dropped without `close`.
                        self.flush_refusals().await;
                    }
                    return message;
                }
            }
        }
    }

    async fn close(&mut self) -> io::Result<()> {
        self.flush_refusals().await;
        self.inner.close().await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, Lines, ReadHalf, WriteHalf};

    use super::*;

    struct Peer {
        input: WriteHalf<DuplexStream>,
        output: Lines<BufReader<ReadHalf<DuplexStream>>>,
    }

    fn connect() -> (ScreenedTransport<WriteHalf<DuplexStream>>, Peer) {
        let (client, server) = tokio::io::duplex(PIPE_BYTES);
        let (server_read, server_write) = tokio::io::split(server);
        let (client_read, client_write) = tokio::io::split(client);
        let peer = Peer {
            input: client_write,
            output: BufReader::new(client_read).lines(),
        };
        (ScreenedTransport::new(server_read, server_write), peer)
    }

    fn method(message: &RxJsonRpcMessage<RoleServer>) -> Value {
        serde_json::to_value(message).unwrap()["method"].clone()
    }

    #[tokio::test]
    async fn refused_requests_are_answered_and_others_delivered() {
        let (mut transport, mut peer) = connect();
        peer.input
            .write_all(
                concat!(
                    r#"{"jsonrpc":"2.0","id":777,"method":"tools/call","params":{"name":"x","arguments":{"n":1e309}}}"#,
                    "\n",
                    r#"{"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":1,"progress":0.12345678901234567890123}}"#,
                    "\n",
                    r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
                    "\r\n",
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut delivered = Vec::new();
        for _ in 0..2 {
            delivered.push(method(&transport.receive().await.unwrap()));
        }
        assert_eq!(delivered, ["notifications/progress", "ping"]);
        let reply: Value =
            serde_json::from_str(&peer.output.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(
            (&reply["id"], &reply["error"]["code"]),
            (&json!(777), &json!(-32602))
        );
    }

    #[tokio::test]
    async fn a_refusal_is_sent_even_if_the_input_ends_right_after() {
        let (mut transport, mut peer) = connect();
        peer.input
            .write_all(b"{\"id\":1,\"method\":\"ping\",\"n\":1e309}\n")
            .await
            .unwrap();
        peer.input.shutdown().await.unwrap();
        assert!(transport.receive().await.is_none());
        transport.close().await.unwrap();
        assert!(peer.output.next_line().await.unwrap().is_some());
    }

    #[tokio::test]
    async fn a_refusal_is_sent_before_the_end_of_input_is_reported() {
        let (mut transport, mut peer) = connect();
        peer.input
            .write_all(b"{\"id\":1,\"method\":\"initialize\",\"n\":1e309}\n")
            .await
            .unwrap();
        peer.input.shutdown().await.unwrap();
        assert!(transport.receive().await.is_none());
        drop(transport);
        assert!(peer.output.next_line().await.unwrap().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn closing_does_not_wait_for_a_peer_that_stopped_reading() {
        let (output, _unread) = tokio::io::duplex(1);
        let input = io::Cursor::new(b"{\"id\":1,\"method\":\"ping\",\"n\":1e309}\n");
        let mut transport = ScreenedTransport::new(input, output);
        assert!(transport.receive().await.is_none());
        tokio::time::timeout(2 * CLOSE_GRACE, transport.close())
            .await
            .unwrap()
            .unwrap();
    }

    /// What [`screen`] forwards and refuses for a lossy request of `length` bytes.
    async fn screen_line(length: usize) -> (bool, bool) {
        let (client, mut screened) = tokio::io::duplex(PIPE_BYTES);
        let (refuse, mut refusals) = mpsc::channel(1);
        let mut line = br#"{"id":1,"method":"m","n":1e309,"pad":""#.to_vec();
        line.resize(length - 3, b'a');
        line.extend_from_slice(b"\"}\n");
        let screening = tokio::spawn(screen(io::Cursor::new(line.clone()), client, refuse));
        let mut forwarded = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(30),
            screened.read_to_end(&mut forwarded),
        )
        .await
        .unwrap()
        .unwrap();
        screening.await.unwrap().unwrap();
        assert!(forwarded.is_empty() || forwarded == line);
        (!forwarded.is_empty(), refusals.try_recv().is_ok())
    }

    #[tokio::test]
    async fn the_longest_line_the_protocol_layer_accepts_is_screened() {
        assert_eq!(screen_line(DEFAULT_MAX_LINE_LENGTH).await, (false, true));
    }

    #[tokio::test]
    async fn an_oversized_line_is_left_to_the_protocol_layer() {
        assert_eq!(
            screen_line(DEFAULT_MAX_LINE_LENGTH + 1).await,
            (true, false)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn closing_closes_the_output() {
        let (output, mut peer) = tokio::io::duplex(PIPE_BYTES);
        let mut transport = ScreenedTransport::new(tokio::io::empty(), output);
        transport.close().await.unwrap();
        let mut sent = Vec::new();
        tokio::time::timeout(CLOSE_GRACE, peer.read_to_end(&mut sent))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sent, [] as [u8; 0]);
    }
}
