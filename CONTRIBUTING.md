# Contributing to portwatch

Thanks for helping improve portwatch!

## Setup

Install Rust 1.95 or newer via [rustup](https://rustup.rs), then:

```bash
git clone https://github.com/IvanowGG/portwatch.git
cd portwatch
cargo test
```

The `kill` integration test starts a small Python listener; it is skipped when neither `python3` nor
`python` is available.

## Before opening a pull request

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

- Keep platform-specific code inside the `listeners`/`sysinfo` crates where possible; portwatch itself
  should stay OS-independent.
- Anything that stops processes must keep asking for confirmation by default and must never touch
  protected PIDs.
- Add an entry under `## [Unreleased]` in `CHANGELOG.md` and use [Conventional Commits](https://www.conventionalcommits.org/).

## Reporting bugs

Please include `portwatch --version`, your OS, whether you ran it with elevated privileges, the command,
and the output you expected.
