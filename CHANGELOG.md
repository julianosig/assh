# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- The interface, error messages and command-line help in English and
  Brazilian Portuguese, chosen by `--lang`, `ASSH_LANG`, the dashboard's `l`
  key (saved in `settings.json`) or the locale.
- `assh help <command>...` prints the help of nested commands.
- MIT license, contribution guide, security policy and this changelog.
- `AGENTS.md` with the project conventions and a Codex review step
  (`scripts/review.sh`) before and after each change.

### Changed

- English is the default language; Portuguese follows the locale or an
  explicit choice.
- Both footers group keys by what they act on, in one key style, and list
  only the keys that work in the current state. The dashboard panels no
  longer repeat them on their borders.
- A session whose check or resume failed shows the failure badge.
- Subcommands no longer have their own `help` subcommand; use
  `assh help <command>` or `--help`.
- The README, the example configuration and the code comments are in English.
- The crate is a library with a thin binary, and modules are grouped into
  `terminal/`, `remote/`, `platform/` and `ui/`.
- Rust is pinned to 1.100.0; the minimum supported version is 1.89.
- Release builds use thin LTO, one codegen unit and stripped symbols.
- `toml` is updated to 1.2.1.

### Fixed

- State files are written through an exclusively created temporary file,
  so a file or link planted in the state directory is never followed.

### Removed

- The `fs2` dependency; file locking uses the standard library.
