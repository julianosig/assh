# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- MIT license, contribution guide, security policy and this changelog.
- `AGENTS.md` with the project conventions and a Codex review step
  (`scripts/review.sh`) before and after each change.

### Changed

- The README, the example configuration and the code comments are in English.
- The crate is a library with a thin binary, and modules are grouped into
  `terminal/`, `remote/`, `platform/` and `ui/`.
- Rust is pinned to 1.100.0; the minimum supported version is 1.89.
- Release builds use thin LTO, one codegen unit and stripped symbols.
- `toml` is updated to 1.2.1.

### Removed

- The `fs2` dependency; file locking uses the standard library.
