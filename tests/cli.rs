use assert_cmd::Command;
use predicates::prelude::*;
use std::io::Read;
use std::net::{TcpListener, UdpSocket};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

fn portwatch() -> Command {
    let mut cmd = Command::cargo_bin("portwatch").unwrap();
    cmd.arg("--color").arg("never");
    cmd
}

fn json(cmd: &mut Command) -> serde_json::Value {
    let out = cmd.assert().success().get_output().stdout.clone();
    serde_json::from_slice(&out).unwrap()
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
fn help_shows_examples() {
    portwatch()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Examples:"))
        .stdout(predicate::str::contains("kill"));
}

#[test]
fn finds_our_tcp_listener_with_pid() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let v = json(portwatch().args(["-p", &port.to_string(), "--json"]));
    let entries = v.as_array().unwrap();
    assert_eq!(entries.len(), 1, "{v}");
    assert_eq!(entries[0]["proto"], "tcp");
    assert_eq!(entries[0]["address"], "127.0.0.1");
    assert_eq!(entries[0]["port"], port);
    assert_eq!(entries[0]["pid"], std::process::id());
    assert_eq!(entries[0]["state"], "LISTEN");
}

#[test]
fn finds_udp_and_filters_by_protocol() {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port().to_string();
    let v = json(portwatch().args(["-u", "-p", &port, "--json"]));
    assert_eq!(v[0]["proto"], "udp");
    assert_eq!(v[0]["pid"], std::process::id());
    let v = json(portwatch().args(["-t", "-p", &port, "--json"]));
    assert!(v.as_array().unwrap().is_empty());
    let v = json(portwatch().args(["--public", "-p", &port, "--json"]));
    assert!(v.as_array().unwrap().is_empty());
}

#[test]
fn table_output_and_empty_message() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    portwatch()
        .args(["-p", &port])
        .assert()
        .success()
        .stdout(predicate::str::contains("PROTO"))
        .stdout(predicate::str::contains(format!("127.0.0.1  {port:>5}")))
        .stdout(predicate::str::contains(
            "1 socket (1 TCP, 0 UDP) · 1 process",
        ));
    portwatch()
        .args(["-p", &free_port().to_string()])
        .assert()
        .success()
        .stdout(predicate::str::contains("No matching sockets."));
}

#[test]
fn check_reports_free_and_used_ports() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    portwatch()
        .args(["check", &port])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("is in use by"));
    drop(listener);
    portwatch()
        .args(["check", &free_port().to_string()])
        .assert()
        .success()
        .stdout(predicate::str::contains("is free"));
}

#[test]
fn invalid_arguments_fail() {
    portwatch().args(["-p", "99999"]).assert().failure();
    portwatch()
        .args(["watch", "-i", "0"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--interval"));
}

#[test]
fn watch_reports_opened_and_closed_sockets() {
    let port = free_port();
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("portwatch"))
        .args(["watch", "--json", "-i", "0.25", "--count", "40", "-p"])
        .arg(port.to_string())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    drop(listener);
    let status = child.wait().unwrap();
    assert!(status.success());
    let mut out = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    let events: Vec<serde_json::Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(
        events
            .iter()
            .any(|e| e["event"] == "opened" && e["port"] == port),
        "{out}"
    );
    assert!(
        events
            .iter()
            .any(|e| e["event"] == "closed" && e["port"] == port),
        "{out}"
    );
}

/// Starts a separate process that listens on `port`, using Python (available on CI runners).
fn spawn_listener(port: u16) -> Option<Child> {
    let code = format!(
        "import socket,time\ns=socket.socket()\ns.bind(('127.0.0.1',{port}))\ns.listen()\nprint('ready',flush=True)\ntime.sleep(120)"
    );
    for python in ["python3", "python"] {
        let child = std::process::Command::new(python)
            .args(["-c", &code])
            .stdout(Stdio::piped())
            .spawn();
        if let Ok(mut child) = child {
            let mut buf = [0u8; 5];
            if child.stdout.as_mut().unwrap().read_exact(&mut buf).is_ok() && &buf == b"ready" {
                return Some(child);
            }
            let _ = child.kill();
        }
    }
    None
}

fn wait_exit(child: &mut Child, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[test]
fn kill_asks_and_stops_the_owner() {
    let port = free_port();
    let Some(mut child) = spawn_listener(port) else {
        eprintln!("python not found; skipping kill test");
        return;
    };
    let p = port.to_string();
    // Answering "n" keeps the process alive.
    portwatch()
        .args(["kill", &p])
        .write_stdin("n\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("listens on TCP 127.0.0.1"))
        .stdout(predicate::str::contains("skipped"));
    assert!(child.try_wait().unwrap().is_none());
    // --yes stops it.
    portwatch()
        .args(["kill", &p, "--yes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("stopped"));
    assert!(wait_exit(&mut child, Duration::from_secs(10)));
    portwatch()
        .args(["kill", &p, "--yes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("nothing is listening"));
}

#[test]
fn by_process_view_lists_our_sockets() {
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let (tp, up) = (
        tcp.local_addr().unwrap().port(),
        udp.local_addr().unwrap().port(),
    );
    portwatch()
        .args(["-P", "--pid", &std::process::id().to_string()])
        .assert()
        .success()
        .stdout(predicate::str::contains(format!(
            "pid {}",
            std::process::id()
        )))
        .stdout(predicate::str::contains(format!("TCP 127.0.0.1:{tp}")))
        .stdout(predicate::str::contains(format!("UDP 127.0.0.1:{up}")));
}
