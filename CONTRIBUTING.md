# Contributing to assh

Thanks for helping. assh is small and aims to stay easy to change, so the
process is short.

## Setup

- Rust through [rustup](https://rustup.rs). `rust-toolchain.toml` pins the
  toolchain; the minimum supported version is the `rust-version` in
  `Cargo.toml`.
- OpenSSH on `PATH`.
- Optional but used by CI: [`cargo-nextest`](https://nexte.st) and
  [`cargo-deny`](https://embarkstudios.github.io/cargo-deny/).

```sh
cargo fmt
cargo clippy --locked --all-targets -- -D warnings
cargo nextest run --locked    # or: cargo test --locked
cargo deny check              # when dependencies change
```

The test suite is hermetic: it never opens a network connection and never
touches your `~/.ssh` or clipboard.

## Making a change

[AGENTS.md](AGENTS.md) is the single source for the conventions: layout,
commit format, coding rules and boundaries. It is written for coding agents
and people alike. In short:

- Open an issue first for anything larger than a fix, so the approach can be
  agreed before you write it.
- One logical change per commit, in Conventional Commits format; every commit
  builds and passes the checks above.
- Add or update tests with the change, and update `docs/guide.md` and
  `CHANGELOG.md` when users would notice it.
- Pull requests are merged by rebase, so keep the history clean.

## AI assistance

Using coding agents is welcome. You are responsible for every line you
submit: read it, run it, and be able to explain it. `scripts/review.sh` runs
the second-opinion review the maintainers use; it needs the Codex CLI and is
optional for outside contributors.

## License

By contributing you agree that your work is licensed under the
[MIT License](LICENSE).
