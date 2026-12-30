//! Regression tests that run the server binary with an isolated environment.

#![expect(
    clippy::unwrap_used,
    reason = "integration test helpers fail by panicking"
)]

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
    // Windows cannot open a socket without it (os error 10106).
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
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
            "Row limit: 5",
            "Query timeout: 7s",
            "DML max affected rows: 7",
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
            "Row limit: 5",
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
        &["Transport: Stdio", "Row limit: 3", "Query timeout: 7s"],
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

const URL: &str = "hdbsql://u:p@127.0.0.1:1";
const IGNORED: &str = "./hdbconnect-mcp.toml is ignored";

#[test]
fn a_config_file_in_the_working_directory_is_not_read() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("hdbconnect-mcp.toml"), FILE_CONFIG).unwrap();
    let log = startup_log(server(home.path()).env("HANA_URL", URL));

    assert_logged(&log, &[IGNORED, "Read-only mode: true", "Row limit: 10000"]);
    assert!(!log.contains("Loaded configuration"), "{log}");

    // Also when the start fails for want of what the file holds.
    let stderr = startup_failure(&mut server(home.path()));
    assert_logged(&stderr, &[IGNORED, "connection_url"]);
}

#[test]
fn a_working_directory_without_a_config_file_or_a_named_file_warns_nothing() {
    let home = tempfile::tempdir().unwrap();
    let log = startup_log(server(home.path()).env("HANA_URL", URL));
    assert!(!log.contains(IGNORED), "{log}");

    std::fs::write(home.path().join("hdbconnect-mcp.toml"), FILE_CONFIG).unwrap();
    let log = startup_log(server(home.path()).args(["--config", "hdbconnect-mcp.toml"]));
    assert_logged(&log, &["Loaded configuration"]);
    assert!(!log.contains(IGNORED), "{log}");
}

fn startup_failure(command: &mut Command) -> String {
    let output = command.stdin(Stdio::null()).output().unwrap();
    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn invalid_arguments_stop_startup() {
    let home = tempfile::tempdir().unwrap();
    for arguments in [
        ["--transport", "htp"],
        ["--pool-size", "0"],
        ["--row-limit", "0"],
        ["--dml-ops", "insrt"],
        ["--dml-ops", "noinsert"],
    ] {
        let stderr = startup_failure(server(home.path()).env("HANA_URL", URL).args(arguments));
        assert!(stderr.contains(arguments[0]), "{stderr}");
    }
}

#[test]
fn invalid_environment_values_stop_startup() {
    let home = tempfile::tempdir().unwrap();
    for (name, value) in [
        ("MCP_ROW_LIMIT", "abc"),
        ("MCP_HTTP_PORT", "x"),
        ("MCP_TRANSPORT", "htp"),
    ] {
        let stderr = startup_failure(server(home.path()).env("HANA_URL", URL).env(name, value));
        assert!(stderr.contains(name), "{stderr}");
    }
}

#[cfg(feature = "http")]
#[test]
fn an_unusable_bearer_token_stops_http_startup_without_leaking_it() {
    let home = tempfile::tempdir().unwrap();
    for (token, leaked) in [("", None), ("s3cret\n", Some("s3cret")), ("  ", None)] {
        let stderr = startup_failure(
            server(home.path())
                .env("HANA_URL", URL)
                .env("MCP_HTTP_PORT", "0")
                .env("MCP_HTTP_BEARER_TOKEN", token)
                .args(["--transport", "http"]),
        );
        assert!(stderr.contains("MCP_HTTP_BEARER_TOKEN"), "{stderr}");
        assert!(
            leaked.is_none_or(|secret| !stderr.contains(secret)),
            "{stderr}"
        );
    }
}

#[cfg(feature = "http")]
#[test]
fn unauthenticated_http_on_a_network_address_stops_startup() {
    let home = tempfile::tempdir().unwrap();
    let stderr = startup_failure(
        server(home.path())
            .env("HANA_URL", URL)
            .env("MCP_HTTP_PORT", "0")
            .args(["--transport", "http", "--http-host", "0.0.0.0"]),
    );
    assert!(stderr.contains("MCP_HTTP_BEARER_TOKEN"), "{stderr}");
}

#[test]
fn verbose_wins_over_rust_log() {
    let home = tempfile::tempdir().unwrap();
    let log = startup_log(
        server(home.path())
            .env("HANA_URL", URL)
            .env("RUST_LOG", "warn")
            .arg("--verbose"),
    );
    assert_logged(&log, &["DEBUG", "Log filter: debug"]);
}

/// Plays an OTLP/gRPC collector until the request of one exporter holds `needle`.
#[cfg(feature = "telemetry")]
fn collect_until(listener: &TcpListener, needle: &[u8]) -> std::io::Result<()> {
    let (mut stream, _) = listener.accept()?;
    // An empty HTTP/2 SETTINGS frame, the preface of a server.
    stream.write_all(&[0, 0, 0, 4, 0, 0, 0, 0, 0])?;
    let mut received = Vec::new();
    let mut chunk = [0; 4096];
    while !received.windows(needle.len()).any(|bytes| bytes == needle) {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        received.extend_from_slice(&chunk[..read]);
    }
    Ok(())
}

#[cfg(feature = "telemetry")]
#[test]
fn a_quiet_log_does_not_stop_the_trace_export() {
    let home = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || sender.send(collect_until(&listener, b"tool.name")));

    let mut child = server(home.path())
        .env("HANA_URL", URL)
        .env("RUST_LOG", "warn")
        .env("OTEL_EXPORTER_OTLP_ENDPOINT", endpoint)
        .spawn()
        .unwrap();
    // Closing stdin ends the server, which flushes the spans.
    child
        .stdin
        .take()
        .unwrap()
        .write_all(PING_SESSION.as_bytes())
        .unwrap();

    let exported = receiver.recv_timeout(Duration::from_secs(30));
    child.kill().ok();
    let output = child.wait_with_output().unwrap();
    let log = String::from_utf8_lossy(&output.stderr);

    assert!(
        matches!(exported, Ok(Ok(()))),
        "no tool call span: {exported:?}\n{log}"
    );
    assert!(!log.contains("INFO"), "{log}");
}

#[test]
fn server_info_and_tools_describe_this_server() {
    let home = tempfile::tempdir().unwrap();
    let mut child = server(home.path()).env("HANA_URL", URL).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let session = PING_SESSION.replace(
        r#""method":"tools/call","params":{"name":"ping","arguments":{}}"#,
        r#""method":"tools/list""#,
    );
    stdin.write_all(session.as_bytes()).unwrap();

    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut reply =
        || -> serde_json::Value { serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap() };
    let info = reply()["result"]["serverInfo"].clone();
    let tools = reply()["result"]["tools"].clone();
    child.kill().ok();
    child.wait().unwrap();

    assert_eq!(info["name"], "hdbconnect-mcp");
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    let tools = tools.as_array().unwrap();
    assert_eq!(tools.len(), 9);
    let read_only = [
        "ping",
        "list_schemas",
        "list_tables",
        "describe_table",
        "list_procedures",
        "describe_procedure",
    ];
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        let annotations = &tool["annotations"];
        if read_only.contains(&name) {
            assert_eq!(annotations["readOnlyHint"], true, "{name}");
        } else {
            assert_eq!(annotations["destructiveHint"], true, "{name}");
        }
        assert_eq!(tool["outputSchema"]["type"], "object", "{name}");
    }
}

#[cfg(unix)]
#[expect(
    clippy::expect_used,
    reason = "integration test helpers fail by panicking"
)]
fn assert_exits_cleanly_on(signal: &str, command: &mut Command) {
    let mut child = command.spawn().unwrap();
    // Kept open so that only the signal can end a stdio server.
    let stdin = child.stdin.take();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    lines
        .by_ref()
        .map_while(Result::ok)
        .find(|line| line.contains("Procedures enabled:"))
        .expect("server did not start");
    let drain = std::thread::spawn(move || lines.map_while(Result::ok).count());
    std::thread::sleep(Duration::from_millis(500));

    let sent = Command::new("kill")
        .args([signal, &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(15) {
            child.kill().ok();
            panic!("still running after {signal}");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "{signal}: {status}");
    drop(stdin);
    drain.join().unwrap();
}

#[cfg(unix)]
#[test]
fn stdio_server_exits_cleanly_on_signals() {
    let home = tempfile::tempdir().unwrap();
    for signal in ["-INT", "-TERM"] {
        assert_exits_cleanly_on(signal, server(home.path()).env("HANA_URL", URL));
    }
}

#[cfg(all(unix, feature = "http"))]
#[test]
fn http_server_exits_cleanly_on_signals() {
    let home = tempfile::tempdir().unwrap();
    for signal in ["-INT", "-TERM"] {
        assert_exits_cleanly_on(
            signal,
            server(home.path())
                .env("HANA_URL", URL)
                .env("MCP_HTTP_PORT", "0")
                .args(["--transport", "http"]),
        );
    }
}

#[cfg(feature = "telemetry")]
#[test]
fn https_otlp_endpoint_is_accepted() {
    let home = tempfile::tempdir().unwrap();
    let log = startup_log(
        server(home.path())
            .env("HANA_URL", URL)
            .env("OTEL_EXPORTER_OTLP_ENDPOINT", "https://localhost:4317"),
    );
    assert_logged(&log, &["Procedures enabled:"]);
}

#[cfg(feature = "telemetry")]
#[test]
fn an_otlp_endpoint_without_a_scheme_is_named_without_its_value() {
    let home = tempfile::tempdir().unwrap();
    let log = startup_log(
        server(home.path())
            .env("HANA_URL", URL)
            .env("OTEL_EXPORTER_OTLP_ENDPOINT", "collector.invalid:4317"),
    );
    assert_logged(
        &log,
        &["The OTLP endpoint has no scheme", "Procedures enabled:"],
    );
    assert!(!log.contains("collector.invalid"), "{log}");
}
