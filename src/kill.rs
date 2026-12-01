//! Finding and stopping the processes behind a port.

use crate::model::{Entry, Proto};
use anyhow::{Result, bail};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessesToUpdate, Signal, System};

/// A process that owns one or more sockets on the requested port.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub pid: u32,
    pub process: String,
    pub sockets: Vec<String>,
}

/// Groups the sockets on `port` (optionally one protocol) by owning process.
pub fn targets(entries: &[Entry], port: u16, proto: Option<Proto>) -> Vec<Target> {
    let mut map: BTreeMap<u32, Target> = BTreeMap::new();
    for e in entries
        .iter()
        .filter(|e| e.port == port && proto.is_none_or(|p| p == e.proto))
    {
        let t = map.entry(e.pid).or_insert_with(|| Target {
            pid: e.pid,
            process: e.process.clone(),
            sockets: Vec::new(),
        });
        t.sockets
            .push(format!("{} {}:{}", e.proto, e.display_address(), e.port));
    }
    map.into_values().collect()
}

/// PIDs that must never be killed: the kernel/idle (0), Windows System (4), init (1) and ourselves.
pub fn is_protected(pid: u32) -> bool {
    pid == 0 || pid == 1 || (cfg!(windows) && pid == 4) || pid == std::process::id()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The process exited.
    Stopped,
    /// The signal was sent but the process was still running after the timeout.
    StillRunning,
    /// The process was already gone.
    NotFound,
}

/// Asks the process to stop (SIGTERM on Unix; TerminateProcess on Windows, which has no
/// graceful signal) or kills it with `force`, then waits up to `timeout` for it to exit.
pub fn stop(pid: u32, force: bool, timeout: Duration) -> Result<Outcome> {
    if is_protected(pid) {
        bail!("refusing to stop protected process {pid}");
    }
    let pid = Pid::from_u32(pid);
    let mut sys =
        System::new().map_err(|e| anyhow::anyhow!("cannot read the process list: {e}"))?;
    sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    let Some(process) = sys.process(pid) else {
        return Ok(Outcome::NotFound);
    };
    let sent = if force {
        process.kill()
    } else {
        process
            .kill_with(Signal::Term)
            .unwrap_or_else(|| process.kill())
    };
    if !sent {
        bail!(
            "could not signal process {pid} (permission denied? try with sudo / as administrator)"
        );
    }
    let start = Instant::now();
    while start.elapsed() < timeout {
        std::thread::sleep(Duration::from_millis(100));
        sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
        if sys
            .process(pid)
            .is_none_or(|p| p.status() == sysinfo::ProcessStatus::Zombie)
        {
            return Ok(Outcome::Stopped);
        }
    }
    Ok(Outcome::StillRunning)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::entry;

    #[test]
    fn groups_targets_by_pid() {
        let v = vec![
            entry(Proto::Tcp, "0.0.0.0", 8080, 7, "node"),
            entry(Proto::Tcp, "::", 8080, 7, "node"),
            entry(Proto::Udp, "0.0.0.0", 8080, 9, "game"),
            entry(Proto::Tcp, "0.0.0.0", 80, 3, "nginx"),
        ];
        let t = targets(&v, 8080, None);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].pid, 7);
        assert_eq!(t[0].sockets, ["TCP *:8080", "TCP [::]:8080"]);
        assert_eq!(targets(&v, 8080, Some(Proto::Udp))[0].process, "game");
        assert!(targets(&v, 1, None).is_empty());
    }

    #[test]
    fn protects_system_and_self() {
        assert!(is_protected(0));
        assert!(is_protected(std::process::id()));
        assert!(stop(std::process::id(), false, Duration::ZERO).is_err());
    }

    #[test]
    fn missing_process_is_not_found() {
        // PIDs are never this large on any supported OS.
        assert_eq!(
            stop(4_000_000_000, false, Duration::ZERO).unwrap(),
            Outcome::NotFound
        );
    }
}
