//! Regression tests that run the server binary with an isolated environment.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const PING_SESSION: &str = concat!(
    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#,
    "\n",
    r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    "\n",
    r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"ping","arguments":{}}}"#,
    "\n",
);

fn server(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hdbconnect-mcp"));
    command
        .env_clear()
        .env("HOME", home)
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// Returns the startup log and kills the server, which in HTTP mode never exits on its own.
fn startup_log(command: &mut Command) -> String {
    let mut child = command.spawn().unwrap();
    let stderr = BufReader::new(child.stderr.take().unwrap());
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in stderr.lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });

    let mut log = String::new();
    while let Ok(line) = receiver.recv_timeout(Duration::from_secs(30)) {
        log.push_str(&line);
        log.push('\n');
        if line.contains("Procedures enabled:") {
            break;
        }
    }
    child.kill().ok();
    child.wait().unwrap();
    log
}

fn assert_logged(log: &str, expected: &[&str]) {
    for line in expected {
        assert!(log.contains(line), "missing {line:?} in {log}");
    }
}

#[test]
fn tls_connection_attempt_returns_error_instead_of_panicking() {
    let home = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            drop(stream);
        }
    });

    let mut child = server(home.path())
        .env(
            "HANA_URL",
            format!("hdbsqls://u:p@localhost:{port}?insecure_omit_server_certificate_check"),
        )
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(PING_SESSION.as_bytes()).unwrap();

    let stdout = BufReader::new(child.stdout.take().unwrap());
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let reply = stdout
            .lines()
            .map_while(Result::ok)
            .find(|line| line.contains(r#""id":2"#));
        sender.send(reply)
    });
    let reply = receiver.recv_timeout(Duration::from_secs(45));
    drop(stdin);
    child.kill().ok();
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    child.wait().unwrap();

    assert!(!stderr.contains("panicked"), "{stderr}");
    let reply = reply.ok().flatten().expect("no reply to ping");
    assert!(reply.contains("error"), "{reply}");
}

const FILE_CONFIG: &str = "[connection]\nurl = \"hdbsql://u:p@127.0.0.1:1\"\n\
    [security]\nread_only = false\nrow_limit = 5\nquery_timeout_secs = 99\n";

fn server_with_file(home: &Path, content: &str) -> Command {
    let path = home.join("config.toml");
    std::fs::write(&path, content).unwrap();
    let mut command = server(home);
    command.arg("--config").arg(path);
    command
}

#[test]
fn environment_values_apply_when_flags_are_unset() {
    let home = tempfile::tempdir().unwrap();
    let log = startup_log(
        server(home.path())
            .env("HANA_URL", "hdbsql://u:p@127.0.0.1:1")
            .env("MCP_ROW_LIMIT", "5")
            .env("MCP_QUERY_TIMEOUT_SECS", "7")
            .env("MCP_READ_ONLY", "false")
            .env("HANA_ALLOW_DML", "true")
            .env("HANA_DML_MAX_ROWS", "7"),
    );

    assert_logged(
        &log,
        &[
            "Transport: Stdio",
            "Read-only mode: false",
            "Row limit: Some(5)",
            "Query timeout: 7s",
            "DML max affected rows: Some(7)",
        ],
    );
}

#[test]
fn config_file_values_apply_when_flags_and_env_are_unset() {
    let home = tempfile::tempdir().unwrap();
    let log = startup_log(&mut server_with_file(home.path(), FILE_CONFIG));

    assert_logged(
        &log,
        &[
            "Read-only mode: false",
            "Row limit: Some(5)",
            "Query timeout: 99s",
        ],
    );
}

#[test]
fn flags_override_environment_and_environment_overrides_file() {
    let home = tempfile::tempdir().unwrap();
    let log = startup_log(
        server_with_file(home.path(), FILE_CONFIG)
            .env("MCP_ROW_LIMIT", "6")
            .env("MCP_QUERY_TIMEOUT_SECS", "7")
            .env("MCP_TRANSPORT", "http")
            .env("MCP_HTTP_PORT", "0")
            .args(["--row-limit", "3", "--transport", "stdio"]),
    );

    assert_logged(
        &log,
        &[
            "Transport: Stdio",
            "Row limit: Some(3)",
            "Query timeout: 7s",
        ],
    );
}

#[test]
fn http_transport_is_selected_by_environment() {
    let home = tempfile::tempdir().unwrap();
    let log = startup_log(
        server(home.path())
            .env("HANA_URL", "hdbsql://u:p@127.0.0.1:1")
            .env("MCP_TRANSPORT", "http")
            .env("MCP_HTTP_PORT", "0"),
    );

    assert_logged(&log, &["Transport: Http"]);
}

#[test]
fn invalid_url_error_does_not_echo_the_password() {
    let home = tempfile::tempdir().unwrap();
    let output = server(home.path())
        .args(["--url", "hdbsql://user:s3cret@[bad"])
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Invalid --url"), "{stderr}");
    assert!(!stderr.contains("s3cret"), "{stderr}");
}

#[test]
fn partial_schema_filter_stops_startup() {
    let home = tempfile::tempdir().unwrap();
    let output = server(home.path())
        .env("HANA_URL", "hdbsql://u:p@127.0.0.1:1")
        .args(["--schema-filter-schemas", "APP"])
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("without a mode"), "{stderr}");
}
