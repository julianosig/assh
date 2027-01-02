# ASSH guide

ASSH is the missing SSH workspace for you and your agents. It runs on top of
the SSH you already use and fixes what SSH never did:

- **The connection drops, the work goes on.** Shells and agents keep running
  on the server. Their tabs come back where they were.
- **Every server and agent in one window,** one tab each.
- **Files and screenshots go up with one key,** and their path lands in the
  prompt, ready for you or your agent.
- **Ports open with one key,** so you can see the dev server your agent just
  started.
- **Your setup stays safe:** tabs and credentials in an encrypted vault, and
  optional encrypted backups of your SSH keys and settings.

The [README](../README.md) is the short version. Website: <https://assh.space>.

## Install

```sh
curl -fsSL https://assh.space/install.sh | sh
```

It works on macOS (Apple Silicon) and Linux x86_64, installs `assh` into
`~/.local/bin` without sudo and checks the download against the release's
`SHA256SUMS`. Your computer only needs OpenSSH. The Linux binary is static,
so it runs on any distribution.

**On the server there is nothing to install.** The first time you connect,
ASSH copies itself to `~/.local/bin/assh` over SSH and runs there as your
user: no root, no tmux, no system service and no open port. From a Mac it
serves Linux x86_64 servers; from Linux, servers like the computer itself.
Other servers get a message naming their system.

Use keys or ssh-agent: the copy, ports, file transfers and the checks before
a session opens log in without asking. The terminal itself accepts a typed
password, but a password-only server may stop at those checks. When you
update ASSH, the server's copy is updated on the next connection, from
0.1.0 on and for servers ASSH carries an agent for; sessions already open
there keep running. Older copies need `assh deploy`.

A server is never taken back to an older ASSH. When its copy is newer
than your computer's, because another computer of yours updated it, ASSH
stops on that server: a box names it, both versions and the install
command that updates your computer, and `Enter` closes it. The tab stays
saved and is not tried again until you open it after updating; its shell
goes on running on the server. This is checked when a tab opens and
every time it reconnects. `assh deploy` likewise refuses a binary older
than the copy on the server, though it replaces one that cannot tell its
version. Set `auto_install = false` in the settings to turn the
automatic copy and these checks off; `assh deploy HOST --binary FILE`
then copies by hand.

## First run

```sh
assh
```

ASSH starts with its name and asks for the password. You choose one of at
least 12 characters the first time. It seals your saved tabs,
ports and backup settings. **There is no recovery:** forget it and you lose
them. `assh password` changes it.

The dashboard has the ASSH name and the word workspace on top, when the
window has at least 24 rows, and three columns under it: the servers in your `~/.ssh/config`
(including `Include` files; patterns such as `Host *.company` are skipped),
your sessions, and your ports, sorted by server. Under a hundred columns
the sessions sit under the servers. Each column's title says which row is
selected out of how many (`3/15`, or `0/0` when empty), and its keys sit
under it. Pick a server and press **Enter**.

`←` and `→` move between the columns, `↑` and `↓` within one; an arrow
marks the selected row of the column you are in. Each port shows its local
port in blue before its name. The mouse wheel moves like `↑` and `↓`; to
select text while the dashboard is open, hold your terminal's bypass key
(Option in iTerm2) or turn off View → Allow Mouse Reporting in
Terminal.app.

| Key | In the dashboard |
| --- | --- |
| `←` / `→` | Move between servers, sessions and ports |
| `↑` / `↓` | Select in that column |
| `Enter` | On a server, a new session there, or one already open there; on a session, open it |
| `Tab`, `0`–`99` | Open a saved session |
| `t` | Open a port of the selected server |
| `Space` | Pause or resume the selected port (in the ports column) |
| `x` | Remove that port, one added with `t` (in the ports column) |
| `r` | Reconnect the saved sessions |
| `h` | Reload the servers from `~/.ssh/config` |
| `b` | Back up now |
| `l` | Switch language |
| `q` | Quit |

## Sessions that keep running

Each session is a tab. Its shell runs on the server, so closing the laptop,
losing the Wi-Fi or quitting ASSH only drops the connection: whatever runs in
the shell, an agent included, keeps going. Reopen ASSH and the tabs attach
again, showing the screen as it is now, with the last 2000 lines that
scrolled off it (up to 1 MiB) in the history you scroll back through. The
server sends them as text, so reattaching is quick and nothing a program
asked the terminal or copied to the clipboard back then happens again.
`clear` empties that history too. A
line longer than the window comes back as one line, laid out for the
window you reattach from. Switching between tabs works the same way: a
full-screen program left open in one comes back with its scroll region,
saved cursor, cursor shape and keyboard settings, and the next tab never gets the keys
in the form that program had asked for.

- `exit` or `Ctrl+D` ends the shell and removes its tab.
- A tab that cannot reconnect is never removed. Its tab turns red and shows
  `failed`, it retries on its own, and `Ctrl+B` `r` retries now. Open it to
  see why it failed.
- Rebooting the server ends its sessions.
- `assh c --last` reopens the tab you used last; `assh c HOST --name NAME`
  opens a new one directly.
- On the server, `~/.local/bin/assh agent list` shows the sessions and
  `~/.local/bin/assh agent kill NAME` ends one.
- **Sharing a session.** Someone who logs in to the same server with the
  same user can open the shell you have open there: in their ASSH, Enter
  on that server lists the sessions already open on it that are not among
  their tabs, newest first: how long ago each started, a bullet that is
  green while someone is on it, its title and, in grey, its name on the
  server. The server keeps no title: a shell that was once a tab on this
  computer shows the title it had then, from the saved states that
  `assh recover` keeps, and opens as a tab with it; any other is
  `unnamed`. Choosing one opens it as a tab: you both see the
  same screen and both type into it. The shell takes the fewest rows
  and the fewest columns of the terminals on it, as zellij does, so each
  of you sees all of it and typing never resizes it; a larger window
  shows the shell's screen at its top left and leaves the rest empty.
  The terminal of the shell's size gets its output as it comes (of two
  that size, the one on the shell longest, so that a program's questions
  to the terminal get one answer); any other is drawn from the shell's
  screen, as tmux and zellij do, with what
  changed at most every 20 ms, so what a full-screen program draws lands
  in the same place on both. A program that updates its screen in one
  go, as many full-screen programs do, is drawn there once it is done (at most a
  quarter of a second later), so it does not flicker. What scrolls off the shell's screen goes
  to the larger window's history too, so both scroll back through the
  same lines. When no window is the shell's size, a
  program's questions to the terminal (which terminal, its colours) go
  to the one on the shell longest, so that one answer comes back, and
  the server answers where the cursor is itself. Keyboard and focus
  modes a program sets reach every window, and so does the bell. When the
  size changes, every terminal is drawn again, a taller screen taking back
  the lines that had gone off its top, and so is one on a slow link that fell
  behind, once it catches up: a window more than a few screens of
  output behind skips the rest, so `Ctrl+C` on a long output shows the
  prompt at once, and the lines skipped still go to its history. This needs the agent on the server to be 0.1.5 or later:
  one that was already running keeps its old behaviour until it
  restarts, which ends its sessions. `Ctrl+B` `x` closes only your tab, and the
  shell goes on for the other; `exit` or `Ctrl+D` ends it for both. A
  shell that ended between the list and the choice is not started again.
  While the server is asked, a box in the middle of the screen turns to
  show it is working, and says when the server is first getting this
  version of ASSH, which takes longest; `Esc` gives up waiting.
  If the server cannot be asked, the list says why. When ASSH could not
  even log in or set up there, as for a key the server refuses, a new
  session would fail the same way, so none is offered: Enter asks again,
  once you have fixed what failed. When only the list could not be read,
  it offers a new session; `n` on the dashboard always starts one without asking.
- Tabs gone by mistake? `assh recover` lists the last 20 saved states and
  `assh recover NUMBER` adds back the tabs and ports missing now. A tab gets
  its shell back only if that shell still runs. `assh password` deletes these
  saved states.

## Keys inside a session

Press `Ctrl+B`, let go, then a key. While ASSH waits for it, a box in the
middle of the screen lists the shortcuts, one per line; `Esc` closes it
without sending anything to the program:

| Key | What it does |
| --- | --- |
| `d` | Back to the dashboard; the session keeps running |
| `0`–`99` | Go to that tab |
| `[` / `]` | Previous / next tab |
| `←` / `→` | Choose a tab without opening it: more arrows move, `Enter` opens it, `Esc` gives up; nothing with only one tab. On the dashboard: open the first tab, or the last |
| `,` | Rename the tab |
| `p` | Paste files, a screenshot or text to the server |
| `g` | Download a file from the server |
| `t` | Open a port of this server on your computer |
| `m` | Select text to copy; `Esc` goes back |
| `h` | Hide or show the tabs at the top |
| `f` | Hide or show the footer |
| `r` | Reconnect |
| `q` | Quit; sessions keep running |

`Ctrl+B` twice sends `Ctrl+B` to the server. The shortcuts also work while
a program uses the kitty keyboard protocol, as Neovim does in terminals
that support it. The tabs sit on the top row as
on the dashboard, the current one in bold; hiding them with `h` gives their
two rows to the shell. The footer is one row on the terminal's own
background: the server, what is going on, and `Ctrl+B → shortcuts`.
Running `reset` or `tput init` in a tab keeps the tabs and the footer in
place: the shell's output never scrolls over them.

On Linux servers the footer also shows the server's CPU, memory and disk,
live, so you can see when an agent is eating the machine: on a row above
the status, a blank row apart from the shell. It needs key or
ssh-agent login; otherwise it shows dashes.

Your terminal is untouched: colors, the mouse, links and images pass straight
through. The mouse wheel scrolls the session's history; `Esc` returns to the
live screen. A long line selected there is copied as one line, as on the
live screen. The shell keeps running meanwhile: if a program changed the
terminal's modes, such as its keyboard settings, the tab is set up again
with them on the way back. In Terminal.app keep **View › Allow Mouse Reporting** on.

## Files

**Paste** with `Ctrl+B` `p`. Files you copied go to the server, and so does a
screenshot or any image, as PNG (on Linux, only a PNG counts as an image). Their paths are typed into the prompt, so an
agent can read them right away. Text is pasted as text. Dragging files into
the terminal uploads them too. A box shows how much the server has received,
centred in the window even after it changes size, and a file that
arrives incomplete is thrown away.

Uploads land in `~/.local/share/assh/uploads` on the server and stay until
you delete them. On Linux, if the tab runs as another user (after `su` or
`sudo su - other`), the file goes to `/tmp/assh-share-UID` instead, shared
with that user only; the typed path shows where it went.

**Download** with `Ctrl+B` `g`. It opens in the folder you are working in:
browse with the arrows, type to filter, or paste a path, then press Enter.
The list is laid out again when the window changes size.

It lists and downloads as the user the tab runs as. After `su - other` or
`sudo su - other` that is `other`, not the user SSH logged in as: the title
shows `other@host`. When you logged in as root, or your login user may use
sudo without a password, that just happens. When sudo wants a password, a
box asks for your login user's; it is kept in memory for that tab until it
reconnects or assh locks, and `Esc` shows your login user's files instead.
When your login user can become the other one neither way, a box says so,
and `Enter` shows what your login user can read. On the server the
browser then runs as that user, from a copy of assh in
`/tmp/assh-share-UID`; assh itself never runs as root for it unless you
logged in as root.
The file is saved in the folder you started ASSH from, with a number added if
the name is taken, and on a Mac it is also put on the clipboard.

From the command line: `assh upload HOST FILE` prints the server path, and
`assh download HOST PATH` saves into `~/Downloads/assh`.

On Linux, `Ctrl+B` `p` reads the desktop clipboard through X11 (XWayland on
GNOME and KDE). Over SSH, with no desktop, it says so.

## Ports

Your agent started a dev server on port 5173? Press `t` in the dashboard, or
`Ctrl+B` `t` in a session, type `5173` and press Enter twice. It opens at
`127.0.0.1:5173` on your computer. The second Enter accepts the same port on
your side; type another number to use that one instead.

- A busy port moves to the next free one.
- Ports are saved and reopen with ASSH. They stay up while ASSH is open and
  reconnect on their own.
- They connect in the background, with your keys or ssh-agent: nothing
  they start, a jump host included, can ask for a password on your
  terminal.
- The forward does not change the app: an HTTPS service still needs
  `https://`, and an app that redirects to another port sends the browser
  there.

Reverse and SOCKS forwards go in the settings file (see below).

## Password, lock and vault

- **Lock.** After five idle minutes (`auto_lock_seconds`), ASSH shows a lock
  screen: the ASSH name, when the terminal has room, a line asking for your
  password and the keys. Nothing appears as you type, not even dots.
  Sessions and ports keep running; nothing you type reaches a server until
  you unlock. `Ctrl+C` quits from there.
- **The first password prompt** of a command (the workspace,
  `assh password`, `assh backup`, `assh recover`) sits beside the ASSH
  name, typed at a terminal; a retry gets a row of its own. Choosing the
  first password, the name comes on its own rows with the explanation
  under it. A password piped in sees none of it.
- **Vault.** Tabs, ports, the backup key and the R2 credentials live in one
  file, `~/.local/state/assh/vault`, sealed with XChaCha20-Poly1305 under a
  key that Argon2id derives from your password. The password itself is never
  stored.
- **Scripts.** Without a terminal, ASSH reads the password from the first line
  of standard input, as in `assh supervise < password-file`. It never takes it
  from an argument or an environment variable.
- `upload`, `download`, `deploy`, `hosts`, `check` and `init` need no
  password.

What it does **not** protect: `config.toml` and `~/.ssh` stay as they are on
disk (use full-disk encryption), anyone at your unlocked computer can run
`ssh`, malware running as you can read ASSH's memory while it is unlocked,
and a weak password can be guessed from a stolen copy of the vault or backup.

## Encrypted backups

Lose the laptop, keep your setup. A backup is one encrypted object in your
own Cloudflare R2 bucket.

```sh
assh backup setup      # Choose the bucket; start a backup or join one
assh backup sync       # Back up now
assh backup status     # What is there
assh backup restore    # Unpack the newest snapshot into a new folder
assh backup rekey      # New backup key, after a leak
```

- **What goes in:** `config.toml`, tabs and ports, the language, your
  `~/.ssh/config` with its includes, the keys it names and your default
  `~/.ssh/id_*` keys. Files outside `~/.ssh` go in only if you list them
  under `[backup] include`, and files over 1 MiB stay out. Some files can be
  skipped, so before relying on a backup, run `assh backup restore` and check
  that your keys are there.
- **Sealed before it leaves.** R2 never sees your files, names or keys.
- **Runs when you type your password:** at start, after unlocking, and with
  `b` in the dashboard. Up to 20 snapshots per computer.
- **Several computers** can share one backup, each with its own password.
- **Nothing is overwritten blindly,** and a restore writes into a new folder
  (`~/assh-restore-TIME`) without replacing anything. `--tabs` also brings
  back the tabs.
- **After a leak,** change the password, run `assh backup rekey` and rotate
  the R2 token. Copies taken earlier still open with the old password, and
  after a rekey your other computers join again with `assh backup setup`.

Create an R2 API token with read and write access to one bucket;
`assh backup setup` asks for it.

**Post-quantum.** The vault and the backup use only symmetric encryption with
256-bit keys, which quantum computers weaken but do not break. Backups travel
over TLS 1.3 with the hybrid post-quantum key exchange X25519MLKEM768; if R2
refuses it, ASSH falls back to classical X25519 without asking, and
`assh backup status` says which one was used. The object is sealed before it
leaves either way. None of
this helps against a weak password.

## Language

ASSH speaks English and Brazilian Portuguese. Press `l` in the dashboard to
switch; the choice is kept. `--lang pt-BR` or `ASSH_LANG` choose it for one
run, and otherwise your system locale decides.

## Settings and commands

Most people never need a settings file. For tuning, or tunnels written by
hand (`local`, `remote` and `dynamic`, like `ssh -L`, `-R` and `-D`), create
one with `assh init` and see [config.example.toml](../config.example.toml).
Restart ASSH after changing it.

```toml
auto_install = true
keep_alive_seconds = 15
reconnect_max_seconds = 60

[[tunnels]]
name = "postgres"
host = "devbox"
kind = "local"
forward = "127.0.0.1:5433:127.0.0.1:5432"
enabled = true
```

```sh
assh                       # Dashboard
assh c HOST                # Open a session directly
assh c --last              # Reopen the last tab
assh hosts                 # List servers
assh check                 # Check settings and ssh, without connecting
assh password              # Change the password
assh recover [NUMBER]      # Bring back lost tabs
assh supervise             # Keep the ports up without the interface
assh upload HOST FILE      # Send a file
assh download HOST PATH    # Fetch a file
assh help COMMAND          # Help for one command
```

## Contributing

See [CONTRIBUTING.md](../CONTRIBUTING.md) to build, test and change ASSH, and
[SECURITY.md](../SECURITY.md) to report a vulnerability.

## License

[MIT](../LICENSE)
