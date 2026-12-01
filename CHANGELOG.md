# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.1.0] - 2026-12-01

### Added

- `-P, --by-process`: one line per process with all of its sockets.

## [1.0.0] - 2026-12-01

### Added

- List listening TCP and bound UDP sockets with PID and process name; `--all` adds every TCP state.
- Filters for ports/ranges, protocol, process name, PID, public/local scope and IPv4/IPv6.
- `watch` with event lines, a live table (`--table`) or JSON lines (`--json`); `--count` to stop.
- `kill <port>` with confirmation, graceful terminate or `--force`, protected system PIDs.
- `check <port>` with exit codes for scripts; JSON output.
- Release binaries for Linux (gnu, musl), macOS (x86_64, arm64) and Windows.

[Unreleased]: https://github.com/IvanowGG/portwatch/compare/v1.1.0...HEAD
[1.1.0]: https://github.com/IvanowGG/portwatch/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/IvanowGG/portwatch/releases/tag/v1.0.0
