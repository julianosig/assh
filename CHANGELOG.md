# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.7] - 2027-01-02

### Added

- After `Ctrl+B` in a tab, the left and right arrows choose among the
  open tabs without opening them; `Enter` opens the one chosen and `Esc`
  gives up. The footer names it, as the tabs may be hidden. On the
  dashboard they open the first tab, or going back the last. A number
  after `Ctrl+B` still opens its tab at once.
- The file browser (`Ctrl+B` `g`) lists and downloads as the user the tab
  runs as after `su` or `sudo su -`, not the user SSH logged in as, and
  starts in that user's folder. Logged in as root, or with sudo that
  needs no password, it just does; when sudo wants your login user's
  password a box asks for it, once per tab, and `Esc` shows your login
  user's files. When that user cannot become the other one, a box says
  why. The agent and the client of this version must match, which assh
  sees to when it connects.
- A computer with an older assh than a server's stops on that server
  with a box that names both versions and the command that updates it,
  instead of a line of text and endless retries. The server's version is
  asked again on every reconnection, so a tab notices when another
  computer updated the server meanwhile.

### Fixed

- `Ctrl+B` and the left arrow, or `[`, on the dashboard opened the tab
  before the last instead of the last.
- A file pasted with `Ctrl+B` `p` after `sudo su - other` was left where
  only the SSH login user could read it: `sudo` runs `su` on a terminal
  of its own, which assh did not look into. It is now shared with the
  user the tab runs as, and that tab's user, not the one of whichever
  tab was typed in last.

### Changed

- `assh deploy` refuses a binary older than the agent on the server, so
  nothing takes a server back to an older version.
- The shortcuts left the footer for a box in the middle of the screen
  that shows while `Ctrl+B` waits for its key, one per line, with what
  each does in a few words; `Esc` closes it without reaching the
  program. The footer is now the status row alone, on the terminal's own
  background, giving the shell two more rows.
- In a tab, the server's CPU, memory and disk sit above the status row,
  a blank row apart from the shell, and the status row is the last.
- The dashboard's footer is set apart by a blank row instead of a line,
  and its keys after `Ctrl+B`, like the box, offer the arrows to change
  tabs; `[` and `]` still work.

## [0.1.6] - 2026-12-29

### Changed

- Reattaching to a session no longer replays up to 16 MiB of its raw
  output. The server sends the screen as it is and the last 2000 lines
  that scrolled off it, so it is quicker over a slow link, and questions
  to the terminal or copies to the clipboard from back then no longer
  run again. The history no longer stops for good after 16 MiB: the
  newest lines are kept. Margins, the kitty keyboard's flags and focus
  reports a program set come back too.
- In a shared session, the larger window keeps the lines that scroll by
  in its history, as the smaller one does, and hears the bell too.
- A line longer than the window that scrolled off comes back as one line
  when a session is reattached, laid out for the new window's width,
  instead of cut where the old one wrapped it.
- A window on a slow link that falls behind a shell printing a lot is no
  longer disconnected: it catches up with the screen drawn whole. It
  falls behind once it is a few screens behind, so `Ctrl+C` on a long
  output shows the prompt in a moment instead of after all of it.
- Leaving a tab where a program turned on the kitty keyboard's modes or
  focus reports turns them off, so the next tab and the dashboard get
  plain keys. The shell and a full-screen program each keep their own
  keyboard flags, as the protocol has them for the two screens.
- Coming back to a tab sets again what its screen keeps to itself: the
  scroll margins, the cursor a program saved, its keyboard flags and
  focus reports, and a sequence the output had stopped in the middle
  of, so a full-screen program left open goes on drawing in the right
  place. Renaming a tab or browsing files reads plain keys even while a
  program asked for the kitty keyboard's.
- Shortcuts work while a program uses the kitty keyboard's encoding, as
  Neovim does in terminals that have it: Ctrl+B, the key after it and a
  tab's number are read in that encoding too, and the keys let go in
  between are ignored, also those let go once another tab opened.
- `clear`, which clears the scrollback too, now clears the history the
  server keeps for reattaching and that of a larger window in a shared
  session: what was cleared no longer comes back.
- A long line copied from a tab's history or in selection mode is copied
  as one line: the view keeps where the terminal had wrapped it.
- In a shared session, of two windows the shell's size only one answers
  what a program asks the terminal, so it no longer gets two answers,
  the second typed into it; the other window is drawn from the screen.
- A port's connection no longer has the terminal: a jump host asking
  for a password cannot write over the dashboard or take its keys.
- A shell that ended on the server no longer keeps its terminal, its
  screen and up to 1 MiB of history in the agent until it restarts: only
  its place in the list stays.
- A program that turned autowrap off keeps it off when its tab comes
  back, after a dialog, after the history view and when the session is
  reattached; leaving the tab turns it on again for the next.
- Leaving a tab sets the cursor's shape back to the terminal's own, so a
  bar cursor from an editor no longer shows in the next tab's shell; the
  editor's comes back with its tab.
- Boxes that programs such as ncdu, dialog and whiptail draw with the
  terminal's line drawing set come back as lines, not letters, when a
  tab or a session comes back and in the larger window of a shared
  session; the tab bar and the footer are no longer drawn in that set.
- `reset` and `tput init` in a tab no longer let the shell's output
  scroll over the footer, and the screen kept for coming back to the tab
  takes the reset too.
- Making a window shorter and then taller again, or closing the smaller
  window of a shared session, shows the lines that went off the top
  again instead of blank rows.
- The file browser and the upload box follow the window when it changes
  size, instead of staying laid out for the size it had.
- Leaving the history view of a tab sets again the modes a program
  changed while it was open, such as the kitty keyboard's flags or
  bracketed paste, whose output the view held back.
- In a shared session, the larger window no longer shows half of an
  update a program makes in one go (synchronized output), so
  full-screen programs that use it no longer flicker there.

### Fixed

- In a shared session, the larger window could show some output twice
  as a program left the alternate screen, or stay on the wrong screen
  after a resize, and text a program copied to the clipboard did not
  reach it.

## [0.1.5] - 2026-12-28

### Fixed

- A large paste into a program that was printing and not reading its
  input could freeze the session on the server for everyone on it, and
  the agent with it: the keys were written while holding what the
  program's output needed. They now wait apart, holding up only the
  terminal pasting.
- Output that piled up while the window was busy, after a burst, came in
  a few pieces every tenth of a second, so the last lines could take
  seconds to appear. It now goes out at once.
- A shared session still drew a full-screen program such as Claude Code
  out of place, its prompt hidden, in the larger of two windows: it got
  the output meant for the shell's smaller size. A window larger than
  the shell is now drawn from the shell's screen, as tmux and zellij do,
  so both show the same. The agent on the server must restart to get it.
- The last lines ssh printed as it failed could be missing from the
  message about it.

## [0.1.4] - 2026-12-28

### Fixed

- A session open on two terminals of different sizes flickered and, in a
  full-screen program such as Claude Code, drew its last lines out of
  view on one of them: it took the size of whichever terminal typed, and
  every key sent the size again. It now takes the fewest rows and the
  fewest columns of the terminals on it, the size is sent only when a
  window changes, and every terminal is drawn again when the size
  changes. An agent already running on a server keeps the old way until
  it restarts.

## [0.1.3] - 2026-12-28

### Added

- While Enter on a server asks it for its open sessions, a box in the
  middle of the screen turns at once to show the wait, and says when the
  server is first getting this version of ASSH, which takes longest.
  Before, only the notice row at the bottom said so, and it looked stuck.

### Changed

- Each row of the list of open sessions is shorter: how long ago it
  started (`54d ago`), a bullet that is green while someone is on it, its
  title or `unnamed`, and its name in grey. A shell that was once a tab
  on this computer shows, and opens with, the title it had then.
- When a server cannot even be logged in to or set up, such as one that
  refuses the SSH key, the list of open sessions no longer offers a new
  one, which would fail the same way: Enter asks the server again.
- A tunnel no longer shows how often it reconnected under its row; the
  second row appears only to say why it failed.

## [0.1.2] - 2026-12-28

### Added

- Enter on a server lists the sessions already open there that are not
  among your tabs, so someone with the same login on that server can open
  yours and you both see and type in one terminal. With none, Enter opens
  a new session as before; `n` always does. If the server cannot be
  asked, the list says why and offers only a new session.

### Fixed

- A command typed right after the window was resized, or its font
  changed, ran in a shell of the old size, so its lines came out broken
  at the wrong width: the new size reached the server only after the
  keys. The size now goes ahead of them.
- A shell attached from two terminals of different sizes, such as the
  same tab open on two computers, was drawn at the size of whichever
  attached or resized last. It now takes the size of the terminal typing
  into it.

### Changed

- Whatever a server sends back to a command ASSH runs there is read up to
  4 MiB per stream; past that the command is stopped.

## [0.1.1] - 2026-12-28

### Changed

- A server with an older ASSH gets this version on the next connection,
  checked like a same-version update and with its open sessions kept, in
  place of the message that asked for `assh deploy`. A newer one there is
  never downgraded: the message says to update this computer instead.
- A cleaner dashboard on the terminal's own background, in three columns
  without lines between them: servers, sessions and tunnels, each with its
  keys under its title instead of in the footer, and each title counting
  the selected row out of all (`3/15`) (under a hundred columns
  the sessions sit under the servers). `←` and `→` move between the
  columns, `↑` and `↓` within one, and an arrow marks the selected row of
  the column you are in; `Space` and `x` act on a tunnel from its column.
  A session shows its number and title, red with `failed` when it cannot
  reconnect, amber while it is checked. A tunnel is one row: its local
  port in blue, its name and its state, sorted by server. The summary
  boxes, the sessions list, the selected-server block and the coloured
  selection bars are gone; the footer starts with its keys, and the
  startup tip is now one line under the tunnels' title. The name from the
  lock screen, about a third narrower and followed by the word workspace,
  heads the dashboard when the window has 24 rows or more, and the
  password prompt when ASSH starts. Leaving a tab says
  it was kept in the notice row.
- Inside a session the tabs on top look like the dashboard's: plain text
  on the terminal's background, the current one in bold, without the box
  and its `Tab 0 · 3 open` title; the shell gains a row.
- The mouse wheel moves through the dashboard's lists instead of scrolling
  the terminal's history past it.
- The README is now a short introduction: install, first use and the main
  keys. The full manual moved to `docs/guide.md`.
- Install with one line, `curl -fsSL https://assh.space/install.sh | sh`,
  which picks the build for the computer and checks its SHA-256.
- The website and the README are available in eleven languages: English,
  Brazilian Portuguese, Spanish, Simplified Chinese, Hindi, French, German,
  Japanese, Russian, Indonesian and Korean.
- The website, the README and the guide are rewritten short and plain,
  around the problems ASSH solves for you and your agents. Build, preview
  and live-test notes moved from the guide to `CONTRIBUTING.md`.

### Added

- The lock screen is a few centred lines with no box around them, under
  the ASSH name in two rows of block letters, the A in blue and SSH in the
  terminal's own text colour, when the terminal has room for it. One line
  asks for the password and says nothing appears while you type: the
  `LOCKED` title, the reminder that sessions keep running and the dots
  that counted the typed characters are gone.
- Every command that starts by asking for the password at a terminal
  shows the narrower ASSH name first, with the first prompt beside its
  second row (the first-password explanation goes under it instead).
- The website speaks to agents: three read-only WebMCP tools (install
  command, features, links), the page as Markdown in every language
  (`/index.md`), `/llms.txt`, an agent skill under
  `/.well-known/agent-skills/`, an API catalog and `Link` headers that point
  to them.

## [0.1.0] - 2026-12-27

### Added

- A website at <https://assh.space> in English and Brazilian Portuguese,
  with install commands for the release binaries; its source and deploy
  scripts live in `site/`.
- Uploading a pasted or dropped file shows a box in the middle of the
  attached terminal with the file's name, a bar and the percentage the
  server has received.
- `Ctrl+B`, `p` works in the Linux client: it reads the X11 clipboard,
  shared with Wayland desktops through XWayland, and uploads copied files
  and PNG images or pastes text.
- An access password: the dashboard, `connect` and `supervise` ask for it
  before anything is read or started, and `assh password` changes it.
- Automatic lock after `auto_lock_seconds` (300) without input, in the
  dashboard and in the attached terminal. Tunnels and sessions keep running.
- `assh backup setup | sync | status | restore | rekey`: an encrypted backup
  to Cloudflare R2 of the configuration, saved tabs and mirrors, `ssh_config`
  and the private keys it names. Several installations with different
  passwords share one backup. It runs whenever the password is entered and
  with `b` in the dashboard. Connections use TLS 1.3 with the post-quantum
  key exchange X25519MLKEM768, or classical X25519 where an endpoint refuses
  it; `assh backup status` says which. A proxy from the environment is
  used, except for an endpoint on this machine, which is reached directly.
- `assh recover`: a save that removes tabs or mirrors keeps the state it
  replaces (the newest 20), and `assh recover NUMBER` adds back what one of
  them has and is missing now. `assh password` deletes those copies.
- `[backup] include` in `config.toml` lists files outside the home directory
  that the backup may contain.
- The interface, error messages and command-line help in English and
  Brazilian Portuguese, chosen by `--lang`, `ASSH_LANG`, the dashboard's `l`
  key (saved in `settings.json`) or the locale.
- `assh help <command>...` prints the help of nested commands.
- `assh c` is a short name for `assh connect`.
- `Ctrl+B`, `g` opens a file browser over the attached terminal, in the
  folder you are working in, also inside a shell started with `su` when the
  SSH login is root: navigate, filter by typing, or type or paste
  a path, and Enter downloads the file into the folder assh was started
  from. A name already taken there gets a number before its extension
  (`setup.1.exe`). The server lists folders with the new
  `assh agent browse`; an agent without it still downloads a typed path.
- `Ctrl+B`, `h` hides or shows the attached terminal's tab frame and
  `Ctrl+B`, `f` its footer; both choices are remembered.
- The attached terminal's footer shows the server's CPU, memory and disk
  live, as coloured bars with human-readable numbers. They come from the new
  `assh agent metrics` over a separate SSH connection per server. The row
  takes one line from the shell.
- A server's agent of the same version but another build is replaced by
  the client's own on the first connection of each run, checked by SHA-256
  before it takes the old one's place; open sessions stay open.
- `assh connect --last` reopens the tab used most recently. A tab that
  fails to attach or whose shell ends does not take that place.
- MIT license, contribution guide, security policy and this changelog.
- `AGENTS.md` with the project conventions and a Codex review step
  (`scripts/review.sh`) before and after each change.

### Changed

- Uploads from the attached terminal share one SSH connection per server,
  opened when the tab attaches, instead of logging in again for every
  paste. A shared connection that stops answering is dropped and the file
  goes over a new connection, with nothing sent twice.
- Uploads need an agent that reports how much has arrived. One that assh
  cannot replace on its own refuses them with a message to update it with
  `assh deploy`.
- The README says how to use `assh-linux-x86_64` as the client on a Linux
  x86_64 computer, and what only the macOS client does.
- Mirroring a port with `t` asks, after the port on the server, for the
  port on this computer, suggesting the same one. If it is taken, the next
  free one above it is used, and asking for it again tries it again. A
  mirror given another local port is saved in a form that earlier versions
  refuse to open, or to merge from a backup.
- `Ctrl+B`, `g` saves into the folder assh was started from instead of
  `~/Downloads/assh`, and says where; `assh download` still uses
  `~/Downloads/assh`.
- **Breaking:** tabs are numbered from 0, and numbers go up to 99 instead
  of 9, in the dashboard and after `Ctrl+B`. With at most 10 tabs a digit
  opens its tab at once; with more, a number opens once no other digit
  follows for 0.6 s, or at once on Enter. An Enter typed right after a
  number that opened by itself is taken as its own and never reaches a
  shell; replies the terminal sends meanwhile do not change that. Keys
  typed right after the number, in the same burst, reach the tab it opens
  and no other: if that tab does not open at once, they are dropped.
- A mirror whose local port is taken keeps trying the ports above it, up to
  100 ports counting the original, instead of stopping after port + 1.
- **Breaking:** saved tabs and mirrors moved from `sessions.json` and
  `tunnels.json` into the sealed `vault` file. They are migrated when the
  first password is chosen and can no longer be read or edited by hand.
- **Breaking:** `assh supervise` needs the password: on a terminal it asks;
  otherwise it reads the first line of standard input.
- English is the default language; Portuguese follows the locale or an
  explicit choice.
- Both footers group keys by what they act on, in one key style, and list
  only the keys that work in the current state. The dashboard panels no
  longer repeat them on their borders.
- Subcommands no longer have their own `help` subcommand; use
  `assh help <command>` or `--help`.
- The README, the example configuration and the code comments are in English.
- The crate is a library with a thin binary, and modules are grouped into
  `terminal/`, `remote/`, `platform/` and `ui/`.
- Rust is pinned to 1.100.0; the minimum supported version is 1.89.
- Release builds use thin LTO, one codegen unit and stripped symbols.
- `toml` is updated to 1.2.1.

### Fixed

- An upload cut short by a lost connection is refused and removed by the
  server instead of being kept, truncated, as if it had succeeded.
- Text pasted with `Ctrl+B`, `p` can no longer end the shell's bracketed
  paste early and have the rest run as typed.
- `←` on the first tunnel selects the last one, as `→` on the last one
  already went back to the first.
- A download given up halfway, by a tab switch or the lock, no longer
  leaves a partial file behind, and the SSH it runs can no longer read the
  keyboard or write over the attached terminal.
- `Ctrl+B`, `g` while another transfer is under way says so at once instead
  of asking for a path it then ignores.
- A paste the terminal leaves unfinished no longer stops the dashboard,
  so it keeps watching the tabs and still locks on time. A paste that
  has begun as a tab opens goes on in that tab as one paste, so its lines
  never reach the shell as typed keys. A paste begun at the lock is
  dropped up to its end, however late that comes, and a notice with a
  moving bar and the amount dropped shows meanwhile. Any other paste that
  stops for two seconds without its end is dropped, in the dashboard and
  in a tab, so the keys typed next work.
- A paste into a tab larger than 64 MiB is dropped up to its end, with a
  notice, instead of reaching the shell as typed keys. A paste sent with
  `Ctrl+B` and a tab switch, or into the rename and download prompts,
  stays a paste: an Escape right after `Ctrl+B` no longer swallows the
  start of one, and a prompt takes a paste as text, its lines joined.
- Keys that arrive behind replies the terminal sends by itself, such as
  cursor positions, no longer wait in the dashboard to act later: an
  Enter there could open a tab when the dashboard came back, and a `q`
  typed with the password could quit it.
- The dashboard starts, and reads its keys from the terminal, when the
  password comes from a pipe; it failed with "Failed to initialize input
  reader" on macOS.
- A tab whose shell exited cleanly while its server could not be asked
  whether the shell ended keeps waiting for that answer across a restart,
  so a shell removed meanwhile with `agent kill` is not started anew.
- `Ctrl+B p` sends a copied PNG, such as a screenshot, as it is. It was
  decoded and encoded again with a fast encoder, which took time and often
  doubled the file, and so the upload. Other images are converted by macOS
  and keep their bit depth, and a paste cancelled before its upload ends
  leaves no copy of the image in the temporary directory.
- A tab that failed to open stays selected and opens by itself once it
  reconnects, but not while a `Ctrl+B` sequence, a tab number or the
  mirror port question is still being typed. Its footer lists only the
  keys that act on it. A paste in the meantime never
  reaches a shell: the port question takes it only if it is a whole port.
- A tab whose check or resume fails is no longer deleted with its title:
  it stays, marked `failed` with the reason, and is tried again with a
  backoff. A passing failure at start, such as a network that is not up
  yet, used to empty the whole list although the remote shells lived on.
  A tab whose attachment ends cleanly is removed only once the server's
  inventory confirms that its shell ended.
- A mirror whose local port `ssh` cannot open moves on to the next free
  port instead of retrying the same one, and the reason `ssh` gives is no
  longer lost when it exits quickly.
- The tab list above an attached terminal shows every tab, as a browser
  does, instead of only the current one and its neighbours. Long names are
  shortened before any tab is hidden, and hidden tabs are counted.
- A saved change survives a power loss once the save returns: the state
  directory is synced after the atomic rename.
- State files are written through an exclusively created temporary file,
  so a file or link planted in the state directory is never followed.

### Removed

- The `fs2` dependency; file locking uses the standard library.

[Unreleased]: https://github.com/julianosig/assh/compare/v0.1.7...HEAD
[0.1.7]: https://github.com/julianosig/assh/compare/v0.1.6...v0.1.7
[0.1.6]: https://github.com/julianosig/assh/compare/v0.1.5...v0.1.6
[0.1.5]: https://github.com/julianosig/assh/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/julianosig/assh/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/julianosig/assh/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/julianosig/assh/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/julianosig/assh/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/julianosig/assh/releases/tag/v0.1.0
