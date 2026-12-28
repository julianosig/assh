---
name: assh
description: Install and use ASSH, the SSH workspace where shells and agents keep running on the server when the connection drops. Use when a user wants persistent remote terminals, many servers in tabs, to paste files or screenshots to a server, or to open a server port locally.
---

# ASSH

ASSH runs on top of the user's OpenSSH and `~/.ssh/config`. Sessions live on
the server, so a dropped connection or a sleeping laptop stops nothing.

## Install

macOS (Apple Silicon) or Linux x86_64, into `~/.local/bin`, without sudo; the
script checks the download against the release's SHA256SUMS:

```sh
curl -fsSL https://assh.space/install.sh | sh
```

Servers need no install: on the first connection ASSH copies itself to
`~/.local/bin/assh` over SSH and runs as the user, with no root and no open
port. From a Mac it sets up Linux x86_64 servers; from Linux, servers like
the computer itself. That copy and the checks before a session opens need
key or ssh-agent login: a password-only server may stop there.

## Use

- `assh` opens the dashboard. The first run asks the user to choose a password
  (12+ characters, no recovery); never choose or type it for them.
- `assh c HOST` opens a session; `assh c --last` reopens the last tab.
- Inside a session: `Ctrl+B`, release, then `d` dashboard, `0`-`99` tab,
  `p` paste files or a screenshot to the server (the path is typed into the
  prompt), `g` download a file, `t` open a server port on this computer,
  `q` quit with sessions still running.
- `assh upload HOST FILE` prints the server path; `assh download HOST PATH`
  saves into `~/Downloads/assh`.
- On the server, `~/.local/bin/assh agent list` lists sessions.

The full guide: https://github.com/julianosig/assh/blob/main/docs/guide.md
