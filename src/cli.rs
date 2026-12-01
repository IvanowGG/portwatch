//! Command-line interface.

use crate::filter::{Filter, PortSpec};
use crate::kill::{self, Outcome};
use crate::model::{self, Entry, Proto};
use crate::render;
use anyhow::{Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use colored::Colorize;
use serde::Serialize;
use std::collections::HashSet;
use std::io::{self, BufRead, IsTerminal, Write};
use std::time::Duration;

const EXAMPLES: &str = "\
Examples:
  portwatch                          all listening TCP/UDP sockets with their process
  portwatch -p 3000-3999 -t          TCP listeners on ports 3000-3999
  portwatch -n node --public         node processes reachable from other machines
  portwatch --all -p 443             every TCP state (connections too) on port 443
  portwatch --json | jq '.[].port'   JSON for scripts
  portwatch -P                       one line per process with all its ports
  portwatch watch -i 1               print opened/closed sockets as they happen
  portwatch watch --table            live-refreshing table
  portwatch check 8080 && npm start  exit 1 if the port is taken
  portwatch kill 8080                stop whatever listens on 8080 (asks first)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorChoice {
    Auto,
    Always,
    Never,
}

/// List listening TCP/UDP ports with their owning process, watch changes and free ports.
#[derive(Debug, Parser)]
#[command(name = "portwatch", version, about, after_help = EXAMPLES)]
pub struct Cli {
    #[command(flatten)]
    pub list: ListArgs,

    /// When to use colors
    #[arg(long, value_enum, default_value_t = ColorChoice::Auto, global = true)]
    pub color: ColorChoice,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Args, Clone, Default, PartialEq)]
pub struct FilterArgs {
    /// Only these ports: 8080, 3000-3999 or 22,80,443 (repeatable)
    #[arg(short, long = "port", value_name = "PORTS")]
    pub ports: Vec<PortSpec>,
    /// Only TCP
    #[arg(short, long)]
    pub tcp: bool,
    /// Only UDP
    #[arg(short, long)]
    pub udp: bool,
    /// Only processes whose name contains this text (case-insensitive)
    #[arg(short = 'n', long, value_name = "NAME")]
    pub process: Option<String>,
    /// Only these process ids (repeatable)
    #[arg(long, value_name = "PID")]
    pub pid: Vec<u32>,
    /// Only sockets reachable from other hosts (not loopback)
    #[arg(long, conflicts_with = "local")]
    pub public: bool,
    /// Only loopback sockets
    #[arg(long)]
    pub local: bool,
    /// Only IPv4
    #[arg(short = '4', long = "ipv4", conflicts_with = "ipv6")]
    pub ipv4: bool,
    /// Only IPv6
    #[arg(short = '6', long = "ipv6")]
    pub ipv6: bool,
}

impl FilterArgs {
    pub fn to_filter(&self) -> Filter {
        let mut protos = Vec::new();
        if self.tcp {
            protos.push(Proto::Tcp);
        }
        if self.udp {
            protos.push(Proto::Udp);
        }
        Filter {
            protos,
            ports: self.ports.clone(),
            process: self.process.clone(),
            pids: self.pid.clone(),
            public_only: self.public,
            local_only: self.local,
            ipv4_only: self.ipv4,
            ipv6_only: self.ipv6,
        }
    }
}

#[derive(Debug, Args, Clone, Default, PartialEq)]
pub struct ListArgs {
    #[command(flatten)]
    pub filter: FilterArgs,
    /// Include TCP connections in every state, not only listeners
    #[arg(short, long)]
    pub all: bool,
    /// Print JSON instead of a table
    #[arg(long)]
    pub json: bool,
    /// One line per process with all of its sockets
    #[arg(short = 'P', long, conflicts_with = "json")]
    pub by_process: bool,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// List sockets (default)
    #[command(alias = "ls")]
    List(ListArgs),
    /// Watch for sockets being opened and closed
    Watch {
        #[command(flatten)]
        filter: FilterArgs,
        /// Seconds between scans
        #[arg(short, long, default_value_t = 2.0)]
        interval: f64,
        /// Redraw a full table on every change instead of printing events
        #[arg(long, conflicts_with = "json")]
        table: bool,
        /// Print events as JSON lines
        #[arg(long)]
        json: bool,
        /// Stop after N scans
        #[arg(long, value_name = "N")]
        count: Option<u64>,
    },
    /// Stop the process(es) listening on a port, after confirmation
    Kill {
        port: u16,
        /// Only TCP sockets
        #[arg(short, long, conflicts_with = "udp")]
        tcp: bool,
        /// Only UDP sockets
        #[arg(short, long)]
        udp: bool,
        /// Do not ask for confirmation
        #[arg(short, long)]
        yes: bool,
        /// Kill immediately (SIGKILL) instead of asking the process to terminate
        #[arg(short, long)]
        force: bool,
        /// Seconds to wait for the process to exit
        #[arg(long, default_value_t = 5.0)]
        timeout: f64,
    },
    /// Exit 0 if a port is free, 1 if something listens on it
    Check {
        port: u16,
        #[arg(short, long, conflicts_with = "udp")]
        tcp: bool,
        #[arg(short, long)]
        udp: bool,
    },
}

fn setup_colors(choice: ColorChoice) {
    let enabled = match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
    };
    colored::control::set_override(enabled);
}

fn proto_choice(tcp: bool, udp: bool) -> Option<Proto> {
    match (tcp, udp) {
        (true, false) => Some(Proto::Tcp),
        (false, true) => Some(Proto::Udp),
        _ => None,
    }
}

/// Runs the CLI and returns the process exit code.
pub fn run(cli: Cli) -> Result<i32> {
    setup_colors(cli.color);
    if cli.command.is_some() && cli.list != ListArgs::default() {
        bail!("put filters after the subcommand, e.g. `portwatch watch -p 8080`");
    }
    let stdout = io::stdout();
    let mut out = stdout.lock();
    match cli.command {
        None => list(&mut out, &cli.list),
        Some(Command::List(args)) => list(&mut out, &args),
        Some(Command::Watch {
            filter,
            interval,
            table,
            json,
            count,
        }) => {
            if !(interval > 0.0 && interval.is_finite()) {
                bail!("--interval must be a positive number of seconds");
            }
            watch(
                &mut out,
                &filter.to_filter(),
                Duration::from_secs_f64(interval),
                table,
                json,
                count,
            )
        }
        Some(Command::Kill {
            port,
            tcp,
            udp,
            yes,
            force,
            timeout,
        }) => kill_port(&mut out, port, proto_choice(tcp, udp), yes, force, timeout),
        Some(Command::Check { port, tcp, udp }) => {
            let entries = model::collect(false)?;
            let targets = kill::targets(&entries, port, proto_choice(tcp, udp));
            if targets.is_empty() {
                writeln!(
                    out,
                    "{} port {} is free",
                    "✓".green().bold(),
                    port.to_string().bold()
                )?;
                Ok(0)
            } else {
                for t in &targets {
                    writeln!(
                        out,
                        "{} port {} is in use by {} {} [{}]",
                        "✗".red().bold(),
                        port.to_string().bold(),
                        t.process.white().bold(),
                        format!("(pid {})", t.pid).dimmed(),
                        t.sockets.join(", ")
                    )?;
                }
                Ok(1)
            }
        }
    }
}

fn list(out: &mut dyn Write, args: &ListArgs) -> Result<i32> {
    let entries = args.filter.to_filter().apply(model::collect(args.all)?);
    if args.json {
        writeln!(out, "{}", serde_json::to_string_pretty(&entries)?)?;
    } else if entries.is_empty() {
        writeln!(out, "{}", "No matching sockets.".dimmed())?;
    } else if args.by_process {
        render::print_by_process(out, &entries)?;
        render::print_summary(out, &entries)?;
    } else {
        render::print_table(out, &entries, args.all, &HashSet::new())?;
        render::print_summary(out, &entries)?;
    }
    Ok(0)
}

#[derive(Serialize)]
struct Event<'a> {
    time: String,
    event: &'static str,
    #[serde(flatten)]
    entry: &'a Entry,
}

fn watch(
    out: &mut dyn Write,
    filter: &Filter,
    interval: Duration,
    table: bool,
    json: bool,
    count: Option<u64>,
) -> Result<i32> {
    let now = || chrono::Local::now().format("%H:%M:%S").to_string();
    let mut previous = filter.apply(model::collect(false)?);
    let mut fresh = HashSet::new();
    if table {
        redraw(out, &previous, &fresh, interval)?;
    } else if !json {
        writeln!(
            out,
            "{} watching {} sockets every {:.1}s (Ctrl-C to stop)",
            now().dimmed(),
            previous.len().to_string().bold(),
            interval.as_secs_f64()
        )?;
    }
    out.flush()?;
    let mut scans = 1;
    while count.is_none_or(|c| scans < c) {
        std::thread::sleep(interval);
        scans += 1;
        let current = filter.apply(model::collect(false)?);
        let d = render::diff(&previous, &current);
        if table {
            if !d.opened.is_empty() || !d.closed.is_empty() {
                fresh = d.opened.iter().map(Entry::key).collect();
                redraw(out, &current, &fresh, interval)?;
            }
        } else if json {
            let time = chrono::Local::now().to_rfc3339();
            for (event, list) in [("opened", &d.opened), ("closed", &d.closed)] {
                for entry in list {
                    let line = serde_json::to_string(&Event {
                        time: time.clone(),
                        event,
                        entry,
                    })?;
                    writeln!(out, "{line}")?;
                }
            }
        } else {
            render::print_events(out, &d, &now())?;
        }
        out.flush()?;
        previous = current;
    }
    Ok(0)
}

fn redraw(
    out: &mut dyn Write,
    entries: &[Entry],
    fresh: &HashSet<(Proto, std::net::IpAddr, u16, u32)>,
    interval: Duration,
) -> Result<()> {
    if io::stdout().is_terminal() {
        crossterm::execute!(
            io::stdout(),
            crossterm::terminal::Clear(crossterm::terminal::ClearType::All),
            crossterm::cursor::MoveTo(0, 0)
        )?;
    }
    writeln!(
        out,
        "{} {}   {}\n",
        "portwatch".cyan().bold(),
        chrono::Local::now().format("%H:%M:%S").to_string().dimmed(),
        format!(
            "refresh {:.1}s · + = new since last change · Ctrl-C quits",
            interval.as_secs_f64()
        )
        .dimmed()
    )?;
    render::print_table(out, entries, false, fresh)?;
    render::print_summary(out, entries)?;
    Ok(())
}

fn kill_port(
    out: &mut dyn Write,
    port: u16,
    proto: Option<Proto>,
    yes: bool,
    force: bool,
    timeout: f64,
) -> Result<i32> {
    let entries = model::collect(false)?;
    let targets = kill::targets(&entries, port, proto);
    if targets.is_empty() {
        writeln!(
            out,
            "{} nothing is listening on port {port}",
            "✓".green().bold()
        )?;
        return Ok(0);
    }
    let mut failures = 0;
    for t in targets {
        writeln!(
            out,
            "{} {} {} listens on {}",
            "●".yellow(),
            t.process.white().bold(),
            format!("(pid {})", t.pid).dimmed(),
            t.sockets.join(", ")
        )?;
        if kill::is_protected(t.pid) {
            writeln!(
                out,
                "  {} protected system process, skipped",
                "!".yellow().bold()
            )?;
            failures += 1;
            continue;
        }
        if !yes {
            write!(
                out,
                "  {} {} (pid {})? [y/N] ",
                if force { "Kill" } else { "Stop" },
                t.process,
                t.pid
            )?;
            out.flush()?;
            let mut answer = String::new();
            io::stdin().lock().read_line(&mut answer)?;
            if !io::stdin().is_terminal() {
                writeln!(out, "{}", answer.trim().cyan())?;
            }
            if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
                writeln!(out, "  {}", "skipped".dimmed())?;
                continue;
            }
        }
        match kill::stop(t.pid, force, Duration::from_secs_f64(timeout.max(0.0)))? {
            Outcome::Stopped => writeln!(out, "  {} stopped {}", "✓".green().bold(), t.process)?,
            Outcome::NotFound => writeln!(out, "  {} already exited", "✓".green().bold())?,
            Outcome::StillRunning => {
                failures += 1;
                writeln!(
                    out,
                    "  {} {} is still running after {timeout}s (try --force)",
                    "✗".red().bold(),
                    t.process
                )?;
            }
        }
    }
    Ok(if failures == 0 { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_root_filters_and_subcommands() {
        let cli = Cli::try_parse_from(["portwatch", "-p", "80,443", "-t", "--public"]).unwrap();
        assert!(cli.command.is_none());
        let f = cli.list.filter.to_filter();
        assert_eq!(f.protos, [Proto::Tcp]);
        assert!(f.public_only);
        let cli = Cli::try_parse_from(["portwatch", "kill", "8080", "-y", "--udp"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Kill {
                port: 8080,
                yes: true,
                udp: true,
                ..
            })
        ));
        assert!(Cli::try_parse_from(["portwatch", "-p", "nope"]).is_err());
        assert!(Cli::try_parse_from(["portwatch", "--public", "--local"]).is_err());
    }

    #[test]
    fn proto_choices() {
        assert_eq!(proto_choice(true, false), Some(Proto::Tcp));
        assert_eq!(proto_choice(false, true), Some(Proto::Udp));
        assert_eq!(proto_choice(false, false), None);
    }
}
