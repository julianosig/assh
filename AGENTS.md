# AGENTS.md

assh is a Unix-only SSH workspace in Rust: a TUI dashboard, resumable remote
terminals, file transfer and supervised tunnels. One binary is both the local
client and the per-user remote agent. These rules apply to every contributor,
human or agent.

## Commands

```sh
cargo fmt
cargo clippy --locked --all-targets -- -D warnings
cargo nextest run --locked            # cargo test --locked also works
cargo deny check                      # when Cargo.toml or Cargo.lock change
```

Code is gated on `target_os`. When you touch `platform/`, `remote/transfer.rs`
or any `cfg` on macOS, also lint the Linux build (once:
`rustup target add x86_64-unknown-linux-musl`):

```sh
cargo-zigbuild clippy --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings
```

The TLS library compiles C, so the cross build needs a C compiler for Linux:
`cargo install cargo-zigbuild --locked` and Zig on `PATH`.

On Linux the macOS-only code cannot be checked locally: say so in your report
and rely on the macOS jobs in CI.

## Workflow for every requested change

1. **Plan.** State what will change, in which files, and how it will be tested.
   A small change needs two sentences, not a document.
2. **Review the plan** before writing code:
   `scripts/review.sh plan <<'EOF'` … plan … `EOF`
3. **Implement** in micro commits (see Commits).
4. **Verify** with the commands above. Paste real output when you report.
5. **Review the result:** `scripts/review.sh diff <base> <<'EOF'` … intent … `EOF`,
   where `<base>` is the commit you started from.
6. **Report** what changed, the verification output, both verdicts and anything
   left unresolved.

The reviewer is the Codex CLI running `gpt-6.2-sol` read-only; allow it ten
minutes. Fix every `blocker` and `major` finding, or tell the user why you
disagree. Re-review after fixes, at most twice; then hand the remaining
disagreement to the user instead of looping. If the script exits non-zero, no
review happened: say so and ask before continuing. Never report a review that
did not run. The review sends the plan, the diff and the files it reads to
OpenAI, so keep secrets and private hostnames out of all three.

Questions and read-only investigation need no review. If you are the reviewer
that `scripts/review.sh` started, only review: do not edit files and do not
start another review.

## Commits

- Conventional Commits: `type(scope): summary`, imperative, at most 72
  characters. Types: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`,
  `build`, `ci`, `chore`. The optional scope is the module (`tunnel`, `ui`,
  `agent`). Breaking changes use `!` and a `BREAKING CHANGE:` footer.
- One logical change per commit, and every commit builds and passes Clippy and
  the tests. The body says why, not what.
- Keep these in commits of their own: moves and renames, refactors,
  formatting, dependency bumps, toolchain or MSRV bumps.
- A bug fix carries its regression test in the same commit.
- Branch from `main`. Merge by rebase, never squash, so the micro commits
  survive. Do not push, tag or open a pull request unless asked.

## Layout

```
src/main.rs        runtime entry point, nothing else
src/cli.rs         arguments and dispatch; one function per mode
src/agent.rs       remote side: persistent PTYs behind a private socket
src/config.rs      TOML options, SSH alias discovery, host validation
src/state.rs       saved sessions and tunnels inside the vault file, instance lock
src/vault/         keys, password slots, sealing; the only home for cryptography
src/access.rs      asking for the password on the terminal
src/backup/        encrypted backup: object format, collector, R2 client, sync, restore
src/tunnel.rs      supervised forwards
src/i18n/          message catalog: one file per language
src/hints.rs       layout of the key hints in both footers
src/ui/            dashboard (Ratatui)
src/terminal/      attached session: PTY/TTY I/O, pass-through stream, footer, scroll
src/remote/        everything that runs `ssh`: arguments, quoting, install, transfer
src/platform/      OS-specific code and the only home for new `unsafe`
tests/it/          integration tests, one module per area, one binary
docs/guide.md      the full user manual; README.md is the short introduction
site/              assh.space website (SvelteKit); see site/README.md
```

Put new code where its neighbours are; add a directory only when a second file
needs it. Unit tests live in a `#[cfg(test)] mod tests` beside the code.
Integration tests are modules of `tests/it/main.rs` and drive the real binary.

## Rules the lints cannot check

- **English** for code, comments, docs and commit messages.
- **Every string a person reads lives in `src/i18n/`**, in every language,
  English first. Never decide anything by matching translated text: keep
  state as data (`TunnelState`, `SessionStatus`, `Tone`) and render it where
  it is drawn. Renderers take the catalog as a value; only error messages
  and command output use the global `i18n::t()`.
- **Text another program matches is protocol, not interface:**
  `agent::UNAVAILABLE`, the `--version` line, the agent's JSON and the upload
  reply stay byte-for-byte, because installed agents and clients of the same
  version must keep understanding each other.
- **Secrets:** keys and passwords live in `vault::Key` or `Zeroizing`
  buffers and are never printed, logged, put in an error message, an
  argument or an environment variable. New cryptography goes in `src/vault/`
  and uses the primitives already there; anything read from the vault file or
  from the backup object is bounded and validated before it is used, also
  after it authenticates. Argon2id and network requests run off the runtime.
- **Remote commands are a security boundary.** Anything interpolated into a
  command that runs on the server goes through `remote::ssh::shell_path` or
  `shell_words::quote`, and host names through `config::valid_host`. Add a
  test with a hostile value when you add a new interpolation.
- **Never block the runtime.** No `std::thread::sleep`, blocking process, file
  or socket calls on async paths: use Tokio's equivalents or `spawn_blocking`.
  Do not hold a lock across `.await`.
- **Errors:** return `anyhow::Result` with `.context(...)`. No new `unwrap()`
  or `expect()` outside tests, except a mutex lock or an invariant stated in
  a comment on that line.
- **Unsafe:** every block has a `// SAFETY:` comment (lint-enforced). Prefer
  a safe wrapper in `platform` over `unsafe` at the call site.
- **Tests are hermetic:** no network, no real `~/.ssh`, state in `tempfile`
  directories, a fake `ssh` on `PATH`, and `ASSH_LANG` set whenever they
  read text from the real binary. Layout tests run in every language. Wait with a deadline, never a bare
  sleep. Tests that need a real server are `#[ignore]`.
- Prefer a lint in `Cargo.toml` over a new rule in this file.

## Boundaries

- **Always:** update `docs/guide.md` (and `README.md` when the basics
  change) and the `Unreleased` section of `CHANGELOG.md` when behaviour
  visible to users changes.
- **Ask first:** adding a dependency; raising `rust-version`; changing lint,
  CI or `deny.toml` policy; changing the agent wire protocol, the vault file or
  the backup object format, which must stay compatible with installed agents,
  saved vaults and backups already in a bucket.
- **Never:** weaken a lint or a test to make a change pass; connect to real
  hosts, a real bucket or the user's clipboard from tests; commit secrets, private host
  names or anything under `dist/`.
