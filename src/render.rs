//! Table, JSON and change-event output.

use crate::model::{Entry, Proto, Scope};
use colored::{ColoredString, Colorize};
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

/// Sockets that appeared and disappeared between two scans.
#[derive(Debug, Default, PartialEq)]
pub struct Diff {
    pub opened: Vec<Entry>,
    pub closed: Vec<Entry>,
}

pub fn diff(old: &[Entry], new: &[Entry]) -> Diff {
    let old_keys: HashSet<_> = old.iter().map(Entry::key).collect();
    let new_keys: HashSet<_> = new.iter().map(Entry::key).collect();
    Diff {
        opened: new
            .iter()
            .filter(|e| !old_keys.contains(&e.key()))
            .cloned()
            .collect(),
        closed: old
            .iter()
            .filter(|e| !new_keys.contains(&e.key()))
            .cloned()
            .collect(),
    }
}

fn proto(p: Proto) -> ColoredString {
    match p {
        Proto::Tcp => "TCP".cyan(),
        Proto::Udp => "UDP".magenta(),
    }
}

fn address(e: &Entry) -> ColoredString {
    let text = e.display_address();
    match e.scope() {
        Scope::Local => text.green(),
        Scope::All => text.yellow().bold(),
        Scope::Interface => text.normal(),
    }
}

fn pad(s: &str, width: usize) -> String {
    let n = s.chars().count();
    if n >= width {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(width - n))
    }
}

/// Columns: PROTO ADDRESS PORT PID PROCESS [STATE].
pub fn print_table(
    out: &mut dyn Write,
    entries: &[Entry],
    show_state: bool,
    highlight: &HashSet<(Proto, std::net::IpAddr, u16, u32)>,
) -> io::Result<()> {
    let addr_w = entries
        .iter()
        .map(|e| e.display_address().chars().count())
        .max()
        .unwrap_or(0)
        .max(7);
    let pid_w = entries
        .iter()
        .map(|e| e.pid.to_string().len())
        .max()
        .unwrap_or(0)
        .max(3);
    let proc_w = entries
        .iter()
        .map(|e| e.process.chars().count())
        .max()
        .unwrap_or(0)
        .clamp(7, 32);
    let mut header = format!(
        "  {}  {}  {:>5}  {:>pid_w$}  {}",
        pad("PROTO", 5),
        pad("ADDRESS", addr_w),
        "PORT",
        "PID",
        pad("PROCESS", proc_w)
    );
    if show_state {
        header.push_str("  STATE");
    }
    writeln!(out, "{}", header.trim_end().bold().underline())?;
    for e in entries {
        let marker = if highlight.contains(&e.key()) {
            "+".green().bold()
        } else {
            " ".normal()
        };
        let process = if e.process.chars().count() > proc_w {
            let mut s: String = e.process.chars().take(proc_w - 1).collect();
            s.push('…');
            s
        } else if show_state {
            pad(&e.process, proc_w)
        } else {
            e.process.clone()
        };
        let mut line = format!(
            "{marker} {}    {}  {}  {}  {}",
            proto(e.proto),
            pad_colored(address(e), &e.display_address(), addr_w),
            format!("{:>5}", e.port).bold(),
            format!("{:>pid_w$}", e.pid).dimmed(),
            process.white().bold()
        );
        if show_state {
            line.push_str(&format!("  {}", state(&e.state)));
        }
        writeln!(out, "{}", line.trim_end())?;
    }
    Ok(())
}

fn state(s: &str) -> ColoredString {
    match s {
        "LISTEN" => s.green(),
        "ESTABLISHED" => s.cyan(),
        "-" => s.dimmed(),
        _ => s.yellow(),
    }
}

fn pad_colored(colored: ColoredString, plain: &str, width: usize) -> String {
    let n = plain.chars().count();
    format!("{colored}{}", " ".repeat(width.saturating_sub(n)))
}

fn plural<'a>(n: usize, one: &'a str, many: &'a str) -> &'a str {
    if n == 1 { one } else { many }
}

/// One-line summary under the table.
pub fn print_summary(out: &mut dyn Write, entries: &[Entry]) -> io::Result<()> {
    let processes: HashSet<u32> = entries.iter().map(|e| e.pid).collect();
    let exposed = entries.iter().filter(|e| e.scope() == Scope::All).count();
    let tcp = entries.iter().filter(|e| e.proto == Proto::Tcp).count();
    writeln!(
        out,
        "\n{} {} {} ({} TCP, {} UDP) · {} {} · {} on all interfaces",
        "●".green(),
        entries.len().to_string().bold(),
        plural(entries.len(), "socket", "sockets"),
        tcp,
        entries.len() - tcp,
        processes.len().to_string().bold(),
        plural(processes.len(), "process", "processes"),
        if exposed > 0 {
            exposed.to_string().yellow().bold()
        } else {
            exposed.to_string().normal()
        }
    )
}

/// Prints `+`/`-` lines for a diff, prefixed with a timestamp.
pub fn print_events(out: &mut dyn Write, d: &Diff, time: &str) -> io::Result<()> {
    for e in &d.opened {
        writeln!(
            out,
            "{} {} {} {} {}:{} {} {}",
            time.dimmed(),
            "+".green().bold(),
            "opened".green(),
            proto(e.proto),
            e.display_address(),
            e.port.to_string().bold(),
            e.process.white().bold(),
            format!("(pid {})", e.pid).dimmed()
        )?;
    }
    for e in &d.closed {
        writeln!(
            out,
            "{} {} {} {} {}:{} {} {}",
            time.dimmed(),
            "-".red().bold(),
            "closed".red(),
            proto(e.proto),
            e.display_address(),
            e.port.to_string().bold(),
            e.process.white().bold(),
            format!("(pid {})", e.pid).dimmed()
        )?;
    }
    Ok(())
}

/// Groups entries by process for `--by-process` style summaries.
pub fn ports_by_pid(entries: &[Entry]) -> HashMap<u32, Vec<u16>> {
    let mut map: HashMap<u32, Vec<u16>> = HashMap::new();
    for e in entries {
        let v = map.entry(e.pid).or_default();
        if !v.contains(&e.port) {
            v.push(e.port);
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::entry;

    #[test]
    fn diff_detects_changes() {
        let a = vec![
            entry(Proto::Tcp, "0.0.0.0", 80, 1, "nginx"),
            entry(Proto::Tcp, "127.0.0.1", 3000, 2, "node"),
        ];
        let b = vec![
            entry(Proto::Tcp, "0.0.0.0", 80, 1, "nginx"),
            entry(Proto::Udp, "0.0.0.0", 53, 3, "dns"),
        ];
        let d = diff(&a, &b);
        assert_eq!(d.opened.len(), 1);
        assert_eq!(d.opened[0].port, 53);
        assert_eq!(d.closed.len(), 1);
        assert_eq!(d.closed[0].port, 3000);
        assert_eq!(diff(&a, &a), Diff::default());
    }

    #[test]
    fn table_and_summary_text() {
        colored::control::set_override(false);
        let v = vec![
            entry(Proto::Tcp, "0.0.0.0", 80, 1, "nginx"),
            entry(Proto::Udp, "127.0.0.1", 5353, 22, "mdns"),
        ];
        let mut out = Vec::new();
        let hl = [v[1].key()].into_iter().collect();
        print_table(&mut out, &v, true, &hl).unwrap();
        print_summary(&mut out, &v).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains("PROTO  ADDRESS     PORT  PID  PROCESS  STATE"),
            "{text}"
        );
        assert!(
            text.contains("  TCP    *             80    1  nginx    LISTEN"),
            "{text}"
        );
        assert!(
            text.contains("+ UDP    127.0.0.1   5353   22  mdns     -"),
            "{text}"
        );
        assert!(text.contains("2 sockets (1 TCP, 1 UDP) · 2 processes · 1 on all interfaces"));
    }

    #[test]
    fn events_text() {
        colored::control::set_override(false);
        let d = Diff {
            opened: vec![entry(Proto::Tcp, "::", 8080, 5, "python")],
            closed: vec![entry(Proto::Tcp, "127.0.0.1", 3000, 6, "node")],
        };
        let mut out = Vec::new();
        print_events(&mut out, &d, "12:00:00").unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("12:00:00 + opened TCP [::]:8080 python (pid 5)"));
        assert!(text.contains("12:00:00 - closed TCP 127.0.0.1:3000 node (pid 6)"));
    }

    #[test]
    fn groups_ports_by_pid() {
        let v = vec![
            entry(Proto::Tcp, "0.0.0.0", 80, 1, "nginx"),
            entry(Proto::Tcp, "::", 80, 1, "nginx"),
            entry(Proto::Tcp, "0.0.0.0", 443, 1, "nginx"),
        ];
        assert_eq!(ports_by_pid(&v)[&1], vec![80, 443]);
    }
}
