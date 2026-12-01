<div align="center">

# 🔌 portwatch

**See which process owns every listening TCP/UDP port, watch changes live, and free a port safely.**

[![CI](https://github.com/IvanowGG/portwatch/actions/workflows/ci.yml/badge.svg)](https://github.com/IvanowGG/portwatch/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/IvanowGG/portwatch)](https://github.com/IvanowGG/portwatch/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/rust-1.95%2B-orange?logo=rust)
![Platforms](https://img.shields.io/badge/platforms-Linux%20%7C%20macOS%20%7C%20Windows-informational)

<img src="docs/screenshots/list.png" alt="portwatch listing nginx, redis, python and nc sockets" width="640">

</div>

A friendlier `netstat -tulpn` / `lsof -i` / `Get-NetTCPConnection` that works the same on Linux, macOS and Windows.

## Features

- **Every listening socket** with protocol, address, port, **PID and process name** (TCP listeners + bound UDP sockets)
- `--all` adds TCP connections in every state (`ESTABLISHED`, `TIME_WAIT`, ...)
- **Exposure at a glance**: `*` / `[::]` (all interfaces) in yellow, loopback in green
- **Filters**: ports and ranges (`-p 80,443,3000-3999`), `--tcp` / `--udp`, process name (`-n node`), `--pid`,
  `--public` (reachable from other hosts) / `--local`, `-4` / `-6`
- **Watch mode**: prints `+ opened` / `- closed` events as they happen, or a live table (`--table`), or JSON lines (`--json`)
- **`kill <port>`**: shows who owns the port and asks before stopping it; graceful `SIGTERM` first (`--force` for `SIGKILL`),
  waits until the process is gone, never touches PID 0/1/4 or itself
- **`check <port>`**: exit code 0 if free, 1 if taken; perfect for scripts (`portwatch check 3000 && npm start`)
- **JSON output** for everything you can list; colors respect `NO_COLOR` and `--color`

## Quick start

```bash
cargo install --git https://github.com/IvanowGG/portwatch
portwatch                 # what is listening?
portwatch kill 8080       # free a port (asks first)
```

> Seeing other users' processes needs privileges: run with `sudo` on Linux/macOS or from an
> administrator terminal on Windows. Without them, sockets of other users show up with less detail.

## Installation

**Release binary**: download the archive for your platform from the
[releases page](https://github.com/IvanowGG/portwatch/releases) (`x86_64-unknown-linux-gnu`,
`x86_64-unknown-linux-musl`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc`):

```bash
curl -LO https://github.com/IvanowGG/portwatch/releases/download/v1.1.0/portwatch-v1.1.0-x86_64-unknown-linux-musl.tar.gz
tar xzf portwatch-v1.1.0-x86_64-unknown-linux-musl.tar.gz
sudo mv portwatch-v1.1.0-x86_64-unknown-linux-musl/portwatch /usr/local/bin/
```

On Windows, unzip `portwatch-v1.1.0-x86_64-pc-windows-msvc.zip` and add the folder to `PATH`.

**With cargo** (Rust 1.95+):

```bash
cargo install --git https://github.com/IvanowGG/portwatch
```

**From source**: `git clone https://github.com/IvanowGG/portwatch && cd portwatch && cargo build --release`

## Usage

```bash
portwatch                          # all listening TCP/UDP sockets with their process
portwatch -p 3000-3999 -t          # TCP listeners on ports 3000-3999
portwatch -n node --public         # node processes reachable from other machines
portwatch --all -p 443             # every TCP state (connections too) on port 443
portwatch --json | jq '.[].port'   # JSON for scripts
portwatch -P                       # one line per process: nginx  pid 2622  TCP *:80, TCP [::]:80
portwatch watch -i 1               # print opened/closed sockets as they happen
portwatch watch --table            # live-refreshing table, new sockets marked with +
portwatch watch --json             # JSON lines: {"time", "event": "opened"|"closed", ...}
portwatch check 8080 && npm start  # exit 1 if the port is taken
portwatch kill 8080                # stop whatever listens on 8080 (asks first)
portwatch kill 5353 --udp --yes --force
```

<img src="docs/screenshots/watch-kill.png" alt="portwatch watch, kill and check" width="640">

### JSON

```json
[
  {
    "proto": "tcp",
    "address": "127.0.0.1",
    "port": 6379,
    "pid": 2632,
    "process": "redis-server",
    "path": "/usr/bin/redis-check-rdb",
    "state": "LISTEN"
  }
]
```

### Exit codes

| Code | Meaning |
|------|---------|
| `0` | Success / `check`: port is free / `kill`: everything stopped |
| `1` | `check`: port is in use / `kill`: a process was protected or still running |
| `2` | Error (bad arguments, socket table not readable) |

## Options

| Option | Description |
|--------|-------------|
| `-p, --port <PORTS>` | `8080`, `3000-3999` or `22,80,443`; repeatable |
| `-t, --tcp` / `-u, --udp` | Only one protocol |
| `-n, --process <NAME>` | Process name contains text (case-insensitive) |
| `--pid <PID>` | Only these PIDs; repeatable |
| `--public` / `--local` | Not loopback / loopback only |
| `-4, --ipv4` / `-6, --ipv6` | Address family |
| `-a, --all` | Include TCP connections in every state (adds a STATE column) |
| `-P, --by-process` | One line per process with all of its sockets |
| `--json` | JSON output |
| `--color <WHEN>` | `auto`, `always`, `never` |
| `watch -i <SECS>` | Scan interval (default 2) |
| `watch --table` / `--json` / `--count <N>` | Live table / JSON lines / stop after N scans |
| `kill -y / -f / --timeout <SECS>` | No prompt / SIGKILL / how long to wait for exit (default 5) |

## Screenshots

| List | Filters | JSON |
|------|---------|------|
| <img src="docs/screenshots/list.png" width="300"> | <img src="docs/screenshots/filter.png" width="300"> | <img src="docs/screenshots/json.png" width="300"> |

Screenshots are taken in a Linux container running real nginx, redis, python and netcat services.

## How it works

```
listeners crate ── reads the OS socket table + owning PIDs
   (Linux: /proc/net/{tcp,udp}{,6} + /proc/*/fd · macOS/BSD: libproc · Windows: GetExtendedTcpTable/UdpTable)
      └─ model.rs   Entry {proto, address, port, pid, process, state}, sorted by port
          └─ filter.rs  port specs, protocol, process, scope, family
              ├─ render.rs  table / summary / JSON / watch diff events
              └─ kill.rs    group by PID, protect system PIDs, sysinfo terminate + wait
```

```
src/
├── main.rs     # entry point and exit codes
├── cli.rs      # clap commands: list, watch, kill, check
├── model.rs    # socket entries from the OS
├── filter.rs   # port specs and filters
├── render.rs   # table, summary, diff + events
└── kill.rs     # finding and stopping port owners
tests/cli.rs    # binds real TCP/UDP sockets and asserts portwatch finds, watches and kills them
```

## Development

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The integration tests open real sockets in the test process (and a Python child process for `kill`), so they
run against the actual OS socket table on Linux, macOS and Windows in CI.

## Roadmap

- [ ] Show the process owner (user) and command line
- [ ] Container awareness (map Docker port bindings to containers)
- [ ] Interactive TUI with kill shortcut

## License

[MIT](LICENSE) © Ivailo Ivanov
