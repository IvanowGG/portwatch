//! Socket entries and collecting them from the operating system.

use anyhow::{Result, anyhow};
use clap::ValueEnum;
use serde::Serialize;
use std::fmt;
use std::net::IpAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Proto {
    Tcp,
    Udp,
}

impl fmt::Display for Proto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Proto::Tcp => "TCP",
            Proto::Udp => "UDP",
        })
    }
}

/// Where a socket can be reached from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Loopback only (127.0.0.0/8, ::1)
    Local,
    /// Wildcard address (0.0.0.0, ::): every interface
    All,
    /// A specific non-loopback address
    Interface,
}

/// One bound socket and the process that owns it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Entry {
    pub proto: Proto,
    pub address: IpAddr,
    pub port: u16,
    pub pid: u32,
    pub process: String,
    pub path: String,
    pub state: String,
}

impl Entry {
    pub fn scope(&self) -> Scope {
        if self.address.is_loopback() {
            Scope::Local
        } else if self.address.is_unspecified() {
            Scope::All
        } else {
            Scope::Interface
        }
    }

    /// Identity used to detect opened/closed sockets between two scans.
    pub fn key(&self) -> (Proto, IpAddr, u16, u32) {
        (self.proto, self.address, self.port, self.pid)
    }

    /// `*` for all interfaces, otherwise the address (IPv6 in brackets).
    pub fn display_address(&self) -> String {
        match self.address {
            a if a.is_unspecified() && a.is_ipv4() => "*".to_string(),
            a if a.is_unspecified() => "[::]".to_string(),
            IpAddr::V6(a) => format!("[{a}]"),
            IpAddr::V4(a) => a.to_string(),
        }
    }

    pub fn is_listening(&self) -> bool {
        self.proto == Proto::Udp || self.state == "LISTEN"
    }
}

/// Sorts by port, then protocol, address and pid.
pub fn sort(entries: &mut [Entry]) {
    entries.sort_by(|a, b| {
        (a.port, a.proto, a.address, a.pid).cmp(&(b.port, b.proto, b.address, b.pid))
    });
}

fn state_name(state: listeners::SocketState) -> &'static str {
    use listeners::SocketState as S;
    match state {
        S::Established => "ESTABLISHED",
        S::SynSent => "SYN_SENT",
        S::SynReceived => "SYN_RECEIVED",
        S::FinWait1 => "FIN_WAIT1",
        S::FinWait2 => "FIN_WAIT2",
        S::TimeWait => "TIME_WAIT",
        S::Closed => "CLOSED",
        S::CloseWait => "CLOSE_WAIT",
        S::LastAck => "LAST_ACK",
        S::Listen => "LISTEN",
        S::Closing => "CLOSING",
        S::Unknown => "-",
    }
}

/// Reads all sockets from the OS. With `all = false` only listening TCP sockets and bound
/// UDP sockets are returned; with `all = true` TCP connections in every state are included.
pub fn collect(all: bool) -> Result<Vec<Entry>> {
    let listeners =
        listeners::get_all().map_err(|e| anyhow!("cannot read the socket table: {e}"))?;
    let mut entries: Vec<Entry> = listeners
        .into_iter()
        .map(|l| Entry {
            proto: match l.protocol {
                listeners::Protocol::TCP => Proto::Tcp,
                listeners::Protocol::UDP => Proto::Udp,
            },
            address: l.socket.ip(),
            port: l.socket.port(),
            pid: l.process.pid,
            process: if l.process.name.is_empty() {
                "?".to_string()
            } else {
                l.process.name
            },
            path: l.process.path,
            state: if l.protocol == listeners::Protocol::UDP {
                "-".to_string()
            } else {
                state_name(l.state).to_string()
            },
        })
        .filter(|e| all || e.is_listening())
        .collect();
    sort(&mut entries);
    entries.dedup();
    Ok(entries)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn entry(proto: Proto, addr: &str, port: u16, pid: u32, name: &str) -> Entry {
        Entry {
            proto,
            address: addr.parse().unwrap(),
            port,
            pid,
            process: name.to_string(),
            path: format!("/usr/bin/{name}"),
            state: if proto == Proto::Tcp { "LISTEN" } else { "-" }.to_string(),
        }
    }

    #[test]
    fn scopes_and_display() {
        let e = entry(Proto::Tcp, "0.0.0.0", 80, 1, "nginx");
        assert_eq!(e.scope(), Scope::All);
        assert_eq!(e.display_address(), "*");
        let e = entry(Proto::Tcp, "::", 80, 1, "nginx");
        assert_eq!(e.display_address(), "[::]");
        let e = entry(Proto::Tcp, "::1", 80, 1, "nginx");
        assert_eq!(e.scope(), Scope::Local);
        assert_eq!(e.display_address(), "[::1]");
        let e = entry(Proto::Udp, "192.168.1.5", 53, 1, "dns");
        assert_eq!(e.scope(), Scope::Interface);
        assert!(e.is_listening());
    }

    #[test]
    fn sorts_by_port() {
        let mut v = vec![
            entry(Proto::Udp, "0.0.0.0", 443, 2, "b"),
            entry(Proto::Tcp, "0.0.0.0", 443, 1, "a"),
            entry(Proto::Tcp, "127.0.0.1", 22, 3, "c"),
        ];
        sort(&mut v);
        let order: Vec<(u16, Proto)> = v.iter().map(|e| (e.port, e.proto)).collect();
        assert_eq!(
            order,
            [(22, Proto::Tcp), (443, Proto::Tcp), (443, Proto::Udp)]
        );
    }

    #[test]
    fn collects_real_sockets() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let entries = collect(false).unwrap();
        let me = std::process::id();
        assert!(
            entries
                .iter()
                .any(|e| e.port == port && e.pid == me && e.proto == Proto::Tcp),
            "own listener on port {port} not found"
        );
    }
}
