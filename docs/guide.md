# ASSH guide

An SSH workspace written in Rust: a TUI dashboard, persistent sessions, file transfer and supervised tunnels. The same binary is both the client and the remote agent. **No tmux, no sudo, no system service and no Rust toolchain on the server.**

Website: <https://assh.space>. Its source and deploy scripts are in [`site/`](../site/README.md).

## Getting started

Install the latest release for macOS (Apple Silicon) or Linux x86_64 into `~/.local/bin`, without sudo. The script checks the download against the release's `SHA256SUMS` before putting it in place:

```sh
curl -fsSL https://assh.space/install.sh | sh
```

Your computer needs OpenSSH. The distributed macOS client embeds a static Linux x86_64 agent: on the first connection it detects the remote system and architecture, sends the agent over SSH to `~/.local/bin/assh` and starts the session, with no sudo and no manual deploy. For destinations with the same system and architecture as the client, it sends its own executable. The macOS client integrates natively with the clipboard for text, files and images.

```sh
./dist/assh-macos-arm64
# Select a host and press Enter; installation happens when needed.

# Or open a session directly:
./dist/assh-macos-arm64 connect devbox --name work
```

Installation writes to a temporary file with private permissions, verifies that it runs, and publishes the complete file without overwriting a destination created by another connection. An agent of the same version is kept up to date on its own: on the first connection of each run, assh compares the SHA-256 of the server's agent with the build it carries and, when they differ, uploads its own to a new private file beside it, checks the file's digest and version line, and only then renames it over the old one. A daemon that is already running keeps the old file open, so the sessions it holds stay open, and the next attach uses the new build. A server without `sha256sum`, `shasum` or `openssl` keeps the agent it has. An existing executable with a different version still requires an explicit update (`assh deploy`), since it may speak another protocol with the daemon that holds the open sessions. `auto_install = false` disables this behavior.

Automatic installation authenticates with keys or ssh-agent. It does not change `~/.ssh/config`, host key verification or the user's permissions. Platforms without a bundled agent get a message with the detected system and architecture; no third-party executables are downloaded.

For development, `cargo run -- init` creates the TOML file with disabled tunnel examples. A client built without an embedded agent can use `assh-linux-x86_64` next to the executable; debug builds also look for that file in `dist/`. The distributed binary works on its own. Manual installation remains available:

```sh
assh deploy devbox --binary ./assh-linux-x86_64
```

### On a Linux x86_64 computer

`dist/assh-linux-x86_64` is also the client for Linux on x86_64. It is static, so it runs on any distribution without installing libraries. It needs only OpenSSH, and hosts are read from `~/.ssh/config` as on macOS:

```sh
install -m 755 assh-linux-x86_64 ~/.local/bin/assh
assh
```

It sends its own executable to Linux x86_64 servers, so a server of another system or architecture gets the message about a missing agent. `Ctrl+B`, `p` reads the desktop's clipboard through X11, which Wayland desktops such as GNOME and KDE share through XWayland: files copied in the file manager are uploaded, an image copied as PNG too, and otherwise the text is pasted. Without a graphical session (no `DISPLAY`, as over SSH or on a Wayland desktop without XWayland) it says so. A file downloaded with `Ctrl+B`, `g` is saved without being copied to the clipboard: putting something there on Linux needs a program that stays running to hand it out.

The macOS binary does not run on Linux. To build the static server binary from macOS:

```sh
rustup target add x86_64-unknown-linux-musl
cargo install cargo-zigbuild --locked
# Make Zig available on PATH (for example, the ziglang distribution for Python).
PATH=/path/to/zig:$PATH sh scripts/package-macos.sh
```

`rust-toolchain.toml` pins Rust 1.100.0 with rustfmt and Clippy; the minimum supported Rust version is 1.89.

## Dashboard

The dashboard uses btop-inspired panels: servers in cyan, tunnels in green and sessions in violet. The selected host and tunnel are highlighted; the tunnel list shows the local port, the destination, pauses, errors and reconnections. The top bar summarizes the hosts in the SSH config, the listening local ports and the saved sessions. These indicators do not measure the health of the remote service.

The footer is the one place that lists the keys. It has a row for each panel (hosts, tunnels, sessions) in that panel's colour, with aligned columns, and a last row with the current notice on the left and the global keys on the right. It only shows keys that work in the current state: while a session is opening, for example, only cancelling and quitting. On narrower windows the labels get shorter before any key is dropped. The layout adapts from 60×20 upwards; in smaller windows a compact view keeps the selected host and the main commands. Inside SSH, the active tab stays in the top frame and local commands remain in the footer.

The first screen opens before any network connection. Checking the agent and the saved sessions happens in the background, with preparation shared between tabs of the same host. Meanwhile the tab shows `checking`; `Esc` cancels the selected opening and `q` quits without waiting for a slow server. Old entries that the agent confirms as closed are removed automatically from the list and from the history, without trying to reattach them. A tab that fails to verify or resume is never removed: it stays in the list and in the history with a `failed` badge and the reason, and is tried again on its own after a backoff that grows up to `reconnect_max_seconds`; a tab that fails to open stays selected, with a footer of its own (`NOT OPEN`): `Ctrl+B`, then `r`, retries it at once, `Ctrl+B`, then `x`, removes it, and `Esc` returns to the dashboard. It opens by itself once a retry reconnects it, but not while a `Ctrl+B` sequence, a tab number or the mirror port question is half typed. A paste meanwhile never reaches a shell: the port question takes it if it is a whole port that fits, and otherwise it is dropped. Sessions that are reconnecting automatically after a transport drop keep being supervised.

The client uses Tokio for tasks, SSH processes, host preparation, transfers, signals and timers. The PTY and local terminal descriptors use `AsyncFd` with non-blocking reads and writes; notifications wake the interface when data arrives. Uploads and downloads run in cancellable tasks, keeping the shortcuts available. During a file paste, the next input waits for the remote path to preserve command order. Clipboard access and image encoding use the `spawn_blocking` pool. The remote agent keeps its own independent PTY backend; the async runtime is concentrated in the client.

## Mirroring a port from the interface

Normal use does not require creating or editing configuration. In the dashboard, select the host with `↑`/`↓`, press **`t`**, type the port on the server and confirm with **Enter**. A second step asks for the port on your computer, filled in with the same one: confirm it with **Enter**, or type another (the first digit replaces the suggestion). Inside SSH, **`Ctrl+B`, release, `t`** opens the same dialog for the host of the current session.

For example, given `5432` twice, assh tries to open `127.0.0.1:5432` on your computer and forward it to `127.0.0.1:5432` as seen by the selected host; given `5432` and then `6000`, it opens `127.0.0.1:6000` instead. If the local port is unavailable, it tries the next one, then the one after it and so on, up to 100 ports counting the original (never above 65535), and uses the first one that is free. If `ssh` then cannot open the chosen port, because another program took it in the meantime, the next attempt moves on to the next free port. The list shows the route `127.0.0.1:PORT → host:PORT` and the state. If every one of them is taken, it shows the error and keeps retrying with progressive backoff.

The mirror is saved automatically. On reopening, enabled tunnels are started again and the last chosen local port is reused when available, even if the original port has become free. Keys, ssh-agent and the existing SSH config keep being used as usual.

The tunnel forwards TCP and preserves the service protocol. An HTTPS service still requires `https://`; mirroring does not change redirects or the application's public URL. For example, if `https://localhost:9444` answers with a redirect to `https://localhost:9443`, the browser will use port 9443. In that case, free that port and recreate the mirror on it, or adjust the application's external URL. Pausing and resuming reuses the alternative port already saved; registering the mirror again with `t` and confirming the local port lets assh choose that port once it is free.

In the dashboard, `←`/`→` select a tunnel, **Space** enables or pauses it and **`x`** removes a mirror created from the interface. Pauses and removals are saved too. Registering the same host and port again selects and re-enables the existing mirror, with the local port given in the second step, instead of creating a duplicate. A mirror given a local port other than the server's in the second step is saved in a way that versions of assh before this one cannot read: they refuse to open the saved state, or to merge the tabs and mirrors of a backup that holds one. Ports moved to on their own, because the asked one was taken, do not count. Quitting the client closes the local connections; reopening restores the saved mirrors.

## Terminal and clipboard

Selecting a server and pressing `Enter` creates a session and opens the **direct terminal**, with a help footer, shown by default. The original output reaches the local terminal without being redrawn cell by cell: colors, mouse, hyperlinks, OSC 52 and image protocols pass through SSH. The dashboard uses Ratatui; the active terminal uses pass-through.

A fixed frame at the top shows the tab name, its number and how many tabs are open (for example, “Tab 1 · 3 open”) and the list of tabs, highlighting the current one. Tabs are numbered from 0, the number shown next to each name. The list works like a browser's tab strip: every tab is shown, in order, while there is room; then long names are shortened with `…`; and only when there are too many even so does it show the tabs around the current one, with `‹3` and `5›` counting the ones hidden on each side. The footer has three rows: the connection state with the prefix reminder, the keys that act on tabs, and the keys that act on the session. `Ctrl+B`, `h` hides or shows the tab frame and `Ctrl+B`, `f` the footer, giving their rows to the shell; both choices are saved in `settings.json` and apply to every tab until changed. Labels get shorter on narrow terminals before any key is dropped, and a terminal too short for three rows shows one row of essentials. Top and footer are reserved outside the usable shell area. The remote PTY area follows that reservation and window resizes. Pressing the prefix shows `PREFIX ACTIVE`. A last footer row shows the server's load live, every two seconds: CPU (with the number of processors), memory and disk of the home directory's filesystem, each as a bar coloured by load (green, yellow from 60 %, red from 85 %) with the numbers in binary units, such as `3.1/7.7 GiB`. Narrow terminals shorten the bars, then drop them, then drop the disk; terminals under 12 rows show no row. The samples come over a second SSH connection per server, opened with `BatchMode=yes` when a tab of that server is first entered and closed with its last tab: for a server that needs a password or a second factor, an agent too old to know `agent metrics`, or a server that is not Linux, the gauges stay empty, with dashes. The row is there from the moment the tab is entered, so the shell is never resized when the first sample arrives. Samples older than six seconds are shown the same way, not as current numbers. The footer is also redrawn after clears and screen switches; it is never inserted inside fragmented graphics or clipboard sequences.

Returning to the dashboard and switching tabs keeps the SSH transports open. Inactive tabs keep following their output in the background. On resume, the client draws a single textual image of the current viewport and continues with live output; selecting the already active tab does not reconnect. This textual restoration does not rebuild old images: graphical programs may need to redraw their content. Live image and clipboard protocols keep being forwarded directly. Reconnecting the transport or reopening the client still uses the agent restoration described below.

| Flow | How to use it |
| --- | --- |
| Copy text from the screen | `Ctrl+B`, release, `m`: freezes the view and enables terminal selection; drag and copy with `Cmd+C` on a Mac. `Esc` returns to live output |
| Paste text | The terminal's normal shortcut; bracketed paste is preserved |
| Paste files copied in Finder | `Ctrl+B`, release, `p`: uploads the files and inserts the shell-escaped remote paths |
| Paste an image from the clipboard | `Ctrl+B`, `p`: encodes it as PNG, uploads it and inserts the remote path |
| Drag or paste local paths | If the terminal produces a bracketed paste containing only existing local files, assh uploads them and substitutes the remote paths |
| Copy a file from the server to the Mac | `Ctrl+B`, `g`: browse the server's folders, or type or paste a path, and press Enter. The file is saved in the folder assh was started from and placed on the clipboard |
| Copy an image from the server to the Mac | Same `g` shortcut: the clipboard receives both the image and the file representation |
| Copy through OSC 52 | The sequence reaches the local terminal, which applies its own clipboard access policy |

`Cmd+V` is handled first by the terminal application. When that application only sends text, it does not tell the TUI about an image or file on the clipboard. The `Ctrl+B`, `p` shortcut queries the native clipboard directly; it can be bound to a key in a terminal that can send `NUL` followed by `p`. assh never monitors or sends the clipboard automatically.

The mouse wheel acts only on the SSH area, with the top and footer fixed. If the remote application captures the mouse, the event is forwarded with adjusted coordinates; otherwise assh scrolls the textual history of the session. In alternate-screen applications without mouse capture, the wheel sends up and down arrows. `Esc` returns to live content. Output keeps being received while you browse history or select text. In Terminal.app, keep **View > Allow Mouse Reporting** enabled (`Cmd+R` toggles it); disabling it prevents the wheel from reaching assh. Use `Ctrl+B`, `m` to select text without changing that global preference.

Visual images require the local terminal to support the protocol used by the remote program, such as [Kitty Graphics](https://sw.kovidgoyal.net/kitty/graphics-protocol/) or [iTerm2 Inline Images](https://iterm2.com/documentation-images.html). Preserving those bytes removes the barrier of an intermediate emulator, but it does not add graphics support to a terminal that lacks it. Visual rendering still has to be validated in the user's terminal application; the tests verify that the bytes are preserved.

Uploaded files live in individual directories under `~/.local/share/assh/uploads` on the server. Uploads from the attached terminal share one SSH connection per server, opened when the tab attaches, so a paste does not wait for a new login; it belongs to the client, ends with it, and never forwards the agent or display. A shared connection that stops answering is dropped after `connect_timeout_seconds` and the file goes over a connection of its own, with nothing sent twice. The server reports how much has arrived, and a file that arrives short or long is refused and removed instead of being kept truncated. Uploads need an agent that reports this count, which assh installs and keeps up to date on its own. One it cannot replace, with `auto_install = false`, on a server it carries no agent for, or on one without `sha256sum`, `shasum` or `openssl`, refuses them, and the message says to update it with `assh deploy HOST --binary FILE`. `Ctrl+B`, `g` saves into the folder assh was started from; a name already there gets a number before its extension (`setup.1.exe`, `setup.2.exe`), and nothing existing is overwritten or followed through a link. `assh download` saves to `~/Downloads/assh`. Transfers preserve the bytes; they do not synchronize permissions, directories or metadata. Files stay in those locations until the user removes them.

## Sessions without root

The remote agent owns the PTYs and shells. Disconnecting SSH or closing the client only removes the connection; the shell keeps running in the agent. When the app is reopened, the saved names are reattached. Tabs are independent sessions.

- It uses only a private Unix socket and opens no additional TCP port.
- Default runtime: the temporary directory `assh-UID` with mode 0700, and a 0600 socket. Ownership is verified and unsafe directories are rejected.
- The agent starts detached from the SSH session with `setsid`, without a service manager.
- Each session keeps up to 16 MiB of original output in memory for replay, including graphics sequences. Past that limit, resuming uses a textual VT100 snapshot; old images are not rebuilt in that case. Live transmission remains direct.
- `Ctrl+D` or `exit` ends the remote shell and removes its tab from the resume list, including the saved history, once the agent's inventory confirms the shell ended or no longer lists it (after `agent kill`, say); a clean disconnect from a shell the inventory still lists as running attaches it again. Until the inventory answers, the tab waits, also across a restart of assh: a shell gone from the server by then is not started anew under the same name. `Ctrl+B`, then `d`, returns to the dashboard and keeps the tab. Failures while verifying or resuming keep the tab, marked `failed`, and retry it with a backoff; transport drops with a reconnection in progress keep being supervised. Metadata of ended shells may still appear in `agent list`; use `agent kill NAME` before explicitly reusing that same remote identifier.
- Restarting the server or the agent ends its processes. An old SSH session created outside assh is not adopted retroactively.

On the server, you can inspect and end a specific session:

```sh
~/.local/bin/assh agent list
~/.local/bin/assh agent kill NAME
```

The client stores the host, the remote identifier and the custom title of each tab, and the mirrors created from the interface, in the sealed file `~/.local/state/assh/vault` (see [Password and lock](#password-and-lock)). Every change replaces the file atomically and the directory has an instance lock. Terminal content is not written to this history. Which tab was used most recently, for `assh connect --last`, and which tabs wait for their server to confirm that their shell ended are kept in `settings.json` beside it, as fingerprints keyed by the vault that name neither host nor tab; they do not change the vault, so earlier versions keep opening it.

When a save removes a tab or a mirror, by `Ctrl+B x`, by a shell that ended or by anything else, the vault it replaces is kept in `~/.local/state/assh/history` (private, the newest 20). Keeping it is best effort: if the copy cannot be made, for example because `history` is not a private directory of yours, the save still happens without it. `assh recover` lists those earlier states with their tabs and titles, and `assh recover NUMBER` adds back the tabs and mirrors of one that are missing now; nothing saved is removed or changed, and the dashboard must be closed. A tab brought back reattaches its shell only if that shell still runs on the server. The copies are whole vaults: they hold the backup settings of their time too, and open only with the password that sealed them, so `assh password` deletes them before the new password takes over.

## Shortcuts

In the direct terminal, press **`Ctrl+B`**, release, and press one of the keys below:

| Key | Action |
| --- | --- |
| `d` | Return to the dashboard, keeping the remote process |
| `t` | Mirror a port of the current host; just enter the port |
| `[` | Previous tab |
| `]` or `/` | Next tab |
| `,` | Rename the current tab; Enter saves, Esc cancels |
| `0`–`99` | Open the tab with that number. With at most 10 tabs every number has one digit, and it opens at once. With more, it opens once no other digit follows for 0.6 s, or at once on Enter; Backspace corrects, Esc cancels. Unless an Enter already confirmed the number, an Enter that is the very next key within a second is taken as the number's and dropped, whether a tab opened or none had that number; replies the terminal sends by itself, such as mouse reports, do not count as that key. Keys typed in the same burst as the number go to the tab it opens, and are dropped if that tab does not open at once |
| `h` | Hide or show the tab frame at the top; the choice is kept for the next start |
| `f` | Hide or show the footer (status, keys and gauges); the choice is kept for the next start. With it hidden, prompts such as renaming use the shell's last line for a moment |
| `m` | Toggle local selection to copy text; `Esc` returns to live output |
| `p` | Paste the clipboard: files, image or text. A PNG, such as a screenshot, is sent as the app copied it, metadata included; on the Mac another image is converted to PNG by macOS, keeping its bit depth, and on Linux only a PNG counts as an image. The temporary copy is private and removed after the upload, also when the paste is cancelled. Pasted text cannot end the shell's bracketed paste early: escape characters in it are dropped. While a file goes up, a box in the middle of the shell shows its name, a bar and the percentage the server has received |
| `g` | Browse the server's files and download one into the folder assh was started from, also copying it to the Mac clipboard. It opens in the folder you are working in, also inside a shell started with `su` (on Linux servers; elsewhere the home folder). When that shell is another user's and the SSH login is not root, the server does not reveal its folder, and the browser opens in the login shell's. Arrows move, Enter opens a folder or downloads a file, `←` or Backspace goes up, typing filters the list, and a typed or pasted path (`/…`, `~/…` or containing `/`) is opened or downloaded with Enter. Esc closes |
| `r` | Reconnect the current session |
| `q` | Quit the client, keeping the remote process |

`Ctrl+B` is the shortcut shown in the footer. On macOS, `Ctrl+Space` can be captured by input source switching before it reaches the terminal, so it is not advertised. The application still accepts the NUL prefix (`Ctrl+Space`/`Ctrl+@`) when the terminal actually sends it. Pressing the same prefix twice sends the literal key to the server (for example, `Ctrl+B`, `Ctrl+B`). Unknown shortcuts after the prefix show a local message and are not sent to the shell. Outside the prefix, keys keep going to the server. A lone `Escape` is sent after the short wait needed to recognize a paste sequence.

Renaming changes only the local title and saves it to the history immediately. The identifier and the processes of the remote session are preserved. Names may contain spaces and accents, up to 80 characters.

In the dashboard:

| Key | Action |
| --- | --- |
| `↑` / `↓`, `j` / `k` | Select a server |
| `Enter`, `n` | New session on the selected server |
| `Tab`; `0`–`99` | Open an existing session; with at most 10 tabs a digit opens at once, otherwise a number opens after 0.6 s without another digit, or on Enter |
| `t` | Mirror a port of the selected host |
| `←` / `→` | Select the previous / next tunnel, going round at either end |
| `Space` | Enable or pause the mirror; the state is saved automatically |
| `x` | Remove the selected mirror |
| `r` | Reconnect the clients of the saved sessions |
| `h` | Refresh SSH aliases |
| `b` | Back up now; asks for the password, `Esc` declines |
| `l` | Switch the interface language; the choice is saved |
| `q` | Quit |

## Password and lock

The dashboard, `assh connect` and `assh supervise` ask for a password before anything is read or started. The first run asks you to choose it (at least 12 characters); `assh password` changes it. There is no recovery: a forgotten password loses the saved tabs and the backup.

- **Lock.** After `auto_lock_seconds` (300 by default) without a key, paste or mouse action, the dashboard or the attached terminal is replaced by a lock view. Tunnels and sessions keep running; nothing typed at the lock reaches a server. A paste begun at the lock is dropped up to its end, with a notice of how much was dropped; keys typed until then go with it. `Ctrl+C` leaves assh from the lock view.
- **At rest.** Saved tabs, mirrors, the backup key and the R2 credentials live in one file, `vault` (and its earlier states in `history`, see [Sessions without root](#sessions-without-root)), sealed with XChaCha20-Poly1305 under a key that Argon2id (128 MiB, three passes) derives from the password. No hash of the password is stored: checking it is opening the vault.
- **Without a terminal.** When standard input is not a terminal, its first line is the password, so a service manager can run `assh supervise < /path/to/password-file`. The dashboard started that way from a terminal still reads its keys from the terminal. The password is never taken from arguments or the environment.
- **Password-free.** `upload`, `download`, `deploy`, `hosts`, `check`, `init` and the remote `agent` and `file` modes touch no saved state and ask for nothing.

What this does **not** protect: `config.toml` (including tunnels declared there) and `~/.ssh` stay as they are on disk, so use full-disk encryption for those; someone at an unlocked shell can run `ssh` directly; malware running as you while assh is unlocked can read its memory; and a short or guessable password can be found by trying passwords against a stolen copy of the vault or of the backup, which Argon2id only slows down.

## Encrypted backup to Cloudflare R2

```sh
assh backup setup      # Where the backup lives; starts it, or joins an existing one
assh backup sync       # Back up now
assh backup status     # Where it is, which installations and how many snapshots
assh backup restore    # Extract the newest snapshot into a new directory
assh backup rekey      # New backup key; other installations join again
```

A backup is one object in an R2 bucket. It holds, for each installation, up to 20 snapshots of: `config.toml`, the saved tabs and mirrors, the interface language, the `ssh_config` file with everything it includes, and the private keys it names through `IdentityFile` plus the default `~/.ssh/id_*` keys, with their `.pub` and `-cert.pub` files. What `ssh_config` names is taken only from inside `~/.ssh`: a key or an included file kept elsewhere is left out, and reported, unless you list it under `[backup] include` in `config.toml`, so nothing that writes to `ssh_config` can decide what else gets uploaded. Each file is limited to 1 MiB and a snapshot to 16 MiB; when the whole backup would outgrow 64 MiB, an installation's oldest snapshots are dropped first.

- **Sealed before it leaves.** The object is compressed with zstd and sealed on your machine under a random backup key; R2 stores ciphertext and never sees a name or a key. A file identical across snapshots or installations is stored once.
- **Needs the password, every time.** The backup key and the R2 credentials open only with the key a password yields, and assh does not keep that key. So a backup runs when the password has just been entered: at start, after unlocking, and with `b` in the dashboard.
- **Several passwords, one backup.** The backup key is wrapped once per enrolled password. On a second machine with a different password, `assh backup setup` asks once for a password that already opens the backup, then adds that machine's own; from then on both open it. `assh backup status` shows how many are enrolled.
- **Nothing is overwritten blindly.** The object is replaced only if it is still the version that was read. A missing object, an older copy put back, or another backup in the same place stop the sync with a message that names the flag to continue (`--recreate`, `--accept-older`) instead of being written over.
- **Restoring stages.** `assh backup restore` writes the files into a new directory (`~/assh-restore-TIME`, or `--to DIR`), readable by you only, and replaces nothing; you move what you want into place. `--tabs` also merges the snapshot's tabs and mirrors into this installation. `--from NAME` picks an installation and `--snapshot N` an older snapshot. Like a sync, a restore refuses a backup older than the last one this installation saw unless `--accept-older` is given.
- **After a leak.** `assh password` re-keys the local vault and replaces this installation's password in the backup at the next sync. Copies of the backup taken earlier still open with the old password, so also run `assh backup rekey`, which replaces the backup key itself, and rotate the R2 API token.

Create an R2 API token with object read and write access to one bucket. `assh backup setup` asks for the Cloudflare account id (or the endpoint URL of a jurisdiction such as `https://ACCOUNT.eu.r2.cloudflarestorage.com`), the bucket, the token's access key id and secret, and a name for the installation. A proxy named in the environment (`ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY`) is used, except for an endpoint on this machine itself (`localhost` or a loopback address), which is always reached directly.

**Quantum resistance.** Everything that protects the data at rest is symmetric: Argon2id, HKDF-SHA256 and XChaCha20-Poly1305 with 256-bit keys, which a quantum computer weakens to about 128 bits rather than breaks. No public-key cryptography is involved in the vault or in the backup. In transit, assh uses TLS 1.3 and tries the hybrid post-quantum key exchange X25519MLKEM768 first, alone. Only if the endpoint refuses that handshake does it connect with classical X25519 instead, without asking: the secrecy of a backup does not rest on the transport. The object is sealed before it leaves and the secret key of the API token is never sent, so a recorded classical session, opened one day by a quantum computer, would show what the storage provider holds anyway: the sealed object, its name and size, the access key id, and signed URLs that expired five minutes after they were made. Someone able to interfere with the connection can force the classical exchange, since that refusal cannot be authenticated. `assh backup status` says which key exchange its connection used. None of this helps against a weak password.

## Language

The interface, the error messages and the command-line help are available in English (`en`) and Brazilian Portuguese (`pt-BR`). The language is chosen, in this order, by:

1. `--lang <code>` on the command line;
2. the `ASSH_LANG` environment variable;
3. the choice made with `l` in the dashboard, saved in `settings.json` in the state directory;
4. the locale (`LC_ALL`, `LC_MESSAGES`, `LANG`);
5. English.

Pressing `l` switches the running interface immediately and saves the choice for the next start; `--lang` and `ASSH_LANG` still win for the runs where they are given. The agent on the server uses the server's own environment. Messages produced by the argument parser itself, such as an unknown option, are in English.

To add a language, add a variant to `Lang` in `src/i18n.rs` and copy `src/i18n/en.rs` to a new file: the compiler lists every message that is still missing.

## Configuration and commands

The TOML file is optional and covers advanced options and manual tunnels (including reverse and SOCKS). See [config.example.toml](../config.example.toml). Aliases are discovered automatically from `~/.ssh/config`, including multiple names, comments, quotes and `Include` files. Patterns such as `Host *.company` do not become entries. The index does not evaluate `Match` conditions or tokens and environment variables in `Include`; OpenSSH evaluates the real options when connecting.

```toml
ssh_config = "~/.ssh/config"
remote_binary = "~/.local/bin/assh"
auto_install = true
restore_sessions = true
keep_alive_seconds = 15
keep_alive_count = 3
connect_timeout_seconds = 10
reconnect_max_seconds = 60

[[tunnels]]
name = "postgres"
host = "devbox"
kind = "local"
forward = "127.0.0.1:5433:127.0.0.1:5432"
enabled = true
```

Tunnels support `local`, `remote` and `dynamic`, with the same forward specification as `ssh -L`, `-R` and `-D`. They use keep-alive, timeouts, `ExitOnForwardFailure` and progressive reconnection backoff. The dashboard distinguishes SSH authentication from the health of the destination service: there is no application probe in this version. Forwards in the SSH config also affect tunnels; keep managed forwards in the TOML file to avoid duplicates.

Supervision continues while a tab is in the direct terminal. Quitting the client closes its local tunnels. `assh supervise` runs supervision without an interface, for use with a user process manager. The TUI and the supervisor still share the instance lock, with no IPC between them.

OpenSSH keeps its own authentication and host key verification. The SSH terminal allows interactive authentication; automatic installation, tunnels, deploy and file transfer use keys or ssh-agent (`BatchMode=yes`). No SSH configuration is overwritten. The remote binary path and, optionally, `remote_runtime` are configurable. Changes to the TOML file require restarting the client.

```sh
cargo install --path . --locked
assh hosts
assh --lang pt-BR dashboard        # One run in another language
assh help connect                  # Same as: assh connect --help
assh check                         # Validates TOML/aliases and ssh -V, without connecting
assh password                      # Changes the access password
assh recover [NUMBER]              # Lists earlier saved states, or adds back the tabs of one
assh backup status                 # See "Encrypted backup to Cloudflare R2"
assh dashboard --no-restore        # Enabled tunnels still start
assh connect devbox --name work    # Opens directly; Ctrl+B,d reaches the dashboard
assh c devbox                      # `c` is short for `connect`
assh c --last                      # Reopens the tab used most recently
assh upload devbox ./image.png     # Prints the remote path created
assh download devbox /remote/path  # Prints the local path created
```

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo nextest run --locked         # or: cargo test --locked
# Lint the Linux build from macOS (the TLS library has C code, so Zig is the cross compiler):
cargo-zigbuild clippy --locked --all-targets --target x86_64-unknown-linux-musl -- -D warnings
cargo deny check

# Optional live test against a real server. Not yet ported to the access
# password and the sealed vault: it stops with a message until it is.
python3 scripts/test-real-ssh.py --host devbox \
  --binary dist/assh-macos-arm64 --native-clipboard
```

The suite reads English text and sets `ASSH_LANG` itself, so it does not depend on your locale. The local suite covers host discovery, persistence, frames, resuming the same shell, OSC/Kitty output, fragmented paste, keyboard handling, dashboard rendering and the tunnel lifecycle. The footer tests cover scrolling, the alternate screen, clears, cursor restoration, line wrapping, origin mode and fragmented image/UTF-8 sequences. The suite never reaches real servers and never modifies the user's clipboard.

To generate visual previews of the real widget rendering, using demo data:

```sh
ASSH_PREVIEW_DIR=dist/previews cargo test --locked ui::dashboard::tests
# Requires Pillow and the macOS Menlo font:
python3 scripts/render-previews.py dist/previews
```

The images include the dashboard from 60×20 to 180×48, the 40×14 compact view, the empty state, the port form and the SSH frame with scrolling and tables. They are exports of the Ratatui cells and of the SSH frame's ANSI output, not Terminal.app screenshots.

The live test also checks the footer, the prefix notice, the usable area on resize, renaming without reconnecting, tab switching with `/`, protection against unknown shortcuts, title persistence across restarts, mirror creation from the TUI with the original port taken, the port + 1 choice, pause/resume and restoration of that same address after a restart. It confirms that `Ctrl+D` ends the shell and removes the tab from the history without restoring it on restart, while returning to the dashboard keeps the other session. It runs an isolated copy of the client, with no helper agent, against an empty remote directory and verifies rootless automatic installation. It verifies the same shell PID and environment after a transport drop, preservation of OSC 52 and graphics without a newline, an HTTP tunnel, 1 MiB upload/download with every byte value, upload on pasting a local path and restoration after restarting the app. Remote Python is used only for the test's HTTP server; the agent does not depend on it. The test uses no tmux, sudo or compiler on the server and cleans up its resources when it ends.

Those scenarios last passed on 2026-11-02 against a Linux x86_64 host (UID 1000) with the native agent and Rust 1.99.1. The native clipboard was validated through the real macOS APIs on a private pasteboard: PNG, simultaneous file and image representation, paths with spaces and accents, real transfer over SSH and pixel equality. The user's clipboard is not changed. The dashboard, form, compact view and SSH frame previews were inspected visually; native image display in the local emulator still has to be validated in that application.

## Structure

| Path | Responsibility |
| --- | --- |
| `src/main.rs`, `src/cli.rs` | Runtime entry point; argument definitions and dispatch to each mode |
| `src/agent.rs` | Persistent PTYs, private socket and replay on the remote side |
| `src/config.rs` | TOML options and the SSH alias index |
| `src/state.rs` | Session and tunnel history inside the vault file, instance lock |
| `src/vault.rs`, `src/vault/file.rs` | Keys, password slots and sealing; the layout of the vault file |
| `src/access.rs` | Asking for the password on the terminal: first password, unlock, change |
| `src/backup.rs`, `src/backup/` | Encrypted backup: `archive` (object format), `collect` (what goes in), `remote` (R2 client and TLS), `sync` (merge and conditional write), `restore`, `command` (`assh backup …`) |
| `src/tunnel.rs` | Supervision of forwards |
| `src/ui.rs`, `src/ui/dashboard.rs`, `src/ui/lock.rs` | Dashboard, session selection and layout; the lock view |
| `src/i18n.rs`, `src/i18n/` | Languages and the message catalog: one file per language |
| `src/hints.rs` | Layout of the key hints shared by both footers |
| `src/terminal/` | `direct` (transparent terminal, shortcuts, pastes), `session` (SSH/PTY client and background preview), `status` (session state as data), `footer` (persistent help and reserved rows), `scroll` (local history and mouse), `idle` (the lock deadline and what counts as input), `parser`, `async_io` (readiness-driven descriptors) |
| `src/remote/` | `ssh` (OpenSSH arguments, quoting, backoff), `bootstrap` (platform detection and rootless installation), `transfer` (deploy, binary transfer, clipboard paste), `upload` (an upload that follows the server's count), `mux` (the connection uploads share) |
| `src/platform/` | `clipboard` (native macOS pasteboard), `x11_clipboard` (reading the clipboard on Linux), `share` (delivering uploads to the session user on Linux) |
| `tests/it/` | Integration tests that drive the real binary |
| `site/` | The assh.space website (SvelteKit) and its deploy scripts; not part of the Rust build |

Next steps: split the local supervisor from the TUI with IPC; split local panes; graphical replay beyond the history limit; remote file selection from the interface; writing to the clipboard on Linux and configurable health probes.

## Contributing

See [CONTRIBUTING.md](../CONTRIBUTING.md) for the workflow and [AGENTS.md](../AGENTS.md) for the rules that coding agents and humans both follow. Report vulnerabilities as described in [SECURITY.md](../SECURITY.md).

## License

[MIT](../LICENSE)
