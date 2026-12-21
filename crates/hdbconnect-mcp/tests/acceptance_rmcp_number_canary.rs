//! Canary for #404: rmcp 3.16 silently drops a request whose JSON number is out of range.
//!
//! `transport/numbers.rs` exists because of this behaviour. The test drives rmcp's own line
//! transport (no screen) with `1e309` in request 1 and a plain request 2. As long as request 2
//! arrives first and nothing is written back, the screen is still required. When rmcp starts to
//! answer request 1 this test fails: shrink the screen (see the follow-up issue for the
//! upstream report) and delete the canary.
//!
//! Checked against rmcp 3.16.0.

use rmcp::RoleServer;
use rmcp::model::{ClientJsonRpcMessage, NumberOrString};
use rmcp::transport::Transport;
use rmcp::transport::async_rw::AsyncRwTransport;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const DROPPED: &str = r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":{"n":1e309}}"#;
const SENTINEL: &str = r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#;

#[tokio::test]
async fn test_rmcp_receive_skips_out_of_range_number_without_answering() {
    let (mut client, server) = tokio::io::duplex(4096);
    let (read, write) = tokio::io::split(server);
    let mut transport = AsyncRwTransport::<RoleServer, _, _>::new_server(read, write);

    client
        .write_all(format!("{DROPPED}\n{SENTINEL}\n").as_bytes())
        .await
        .unwrap();

    let first = tokio::time::timeout(std::time::Duration::from_secs(10), transport.receive())
        .await
        .expect("rmcp stalled instead of reading the second request")
        .expect("transport closed");
    let ClientJsonRpcMessage::Request(request) = first else {
        panic!("expected a request, got {first:?}");
    };
    assert_eq!(
        request.id,
        NumberOrString::Number(2),
        "rmcp now surfaces request 1: the number screen can shrink (#404)"
    );

    let mut written = [0_u8; 1];
    let mut read_back = tokio_test::task::spawn(client.read(&mut written));
    assert!(
        read_back.poll().is_pending(),
        "rmcp now answers request 1: the number screen can shrink (#404)"
    );
}
