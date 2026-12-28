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
touches your `~/.ssh` or clipboard. It sets `ASSH_LANG` itself, so your
locale does not matter.

## Release binaries

The release ships a macOS client with a static Linux x86_64 build inside, so
it can set up servers on its own. Building it on a Mac needs the Linux target,
[`cargo-zigbuild`](https://github.com/rust-cross/cargo-zigbuild) and Zig on
`PATH` (the TLS library compiles C):

```sh
rustup target add x86_64-unknown-linux-musl
cargo install cargo-zigbuild --locked
sh scripts/package-macos.sh      # writes dist/
```

The same tools lint the Linux build from a Mac:

```sh
cargo-zigbuild clippy --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings
```

## Previews and the live test

```sh
# Pictures of the real dashboard rendering, with demo data (needs Pillow and Menlo):
ASSH_PREVIEW_DIR=dist/previews cargo test --locked ui::dashboard::tests
python3 scripts/render-previews.py dist/previews

# Optional end-to-end run against a server of yours:
python3 scripts/test-real-ssh.py --host HOST --binary dist/assh-macos-arm64 --native-clipboard
```

The live test is not yet ported to the access password and stops with a
message until it is.

[AGENTS.md](AGENTS.md) maps the source tree; the website lives in
[`site/`](site/README.md) and is not part of the Rust build.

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
