<p align="center">
  <img src="site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>The missing SSH workspace.</b><br>
  Built on your SSH, not instead of it.
</p>

<p align="center">
  <a href="https://assh.space">Website</a> ·
  <a href="docs/guide.md">Guide</a> ·
  <a href="https://github.com/julianosig/assh/releases/latest">Download</a>
</p>

<p align="center">
  English ·
  <a href="docs/readme/pt-BR.md">Português (Brasil)</a> ·
  <a href="docs/readme/es.md">Español</a> ·
  <a href="docs/readme/zh-CN.md">简体中文</a> ·
  <a href="docs/readme/hi.md">हिन्दी</a> ·
  <a href="docs/readme/fr.md">Français</a> ·
  <a href="docs/readme/de.md">Deutsch</a> ·
  <a href="docs/readme/ja.md">日本語</a> ·
  <a href="docs/readme/ru.md">Русский</a> ·
  <a href="docs/readme/id.md">Bahasa Indonesia</a> ·
  <a href="docs/readme/ko.md">한국어</a>
</p>

## Install

```sh
curl -fsSL https://assh.space/install.sh | sh
```

Works on macOS (Apple Silicon) and Linux x86_64. It installs into
`~/.local/bin` without sudo and checks the download before using it.
All you need is OpenSSH.

## Use

```sh
assh
```

Pick a server from your `~/.ssh/config` and press **Enter**. That's it:
the first time, ASSH sets itself up on the server, with no root and
nothing to configure.

On the first run you choose a password. It protects your saved tabs.

## What you get

- **Sessions that survive.** The Wi-Fi drops or the laptop sleeps, and
  the shell keeps running. The tab comes back where you left it.
- **Every server in tabs.** One window for all of them.
- **Paste files and images.** Copy a file or a screenshot and it goes
  straight to the server.
- **Download with a file browser.** Browse the server's folders and pick
  a file.
- **Ports with one key.** Press `t`, type the port and it opens on your
  computer.
- **Safe by default.** An encrypted vault, a lock after five idle
  minutes and optional encrypted backups.

## Keys

Inside a session, press `Ctrl+B`, let go, then:

| Key | What it does |
| --- | --- |
| `d` | Back to the dashboard (the session keeps running) |
| `0`–`99` | Go to that tab |
| `[` / `]` | Previous / next tab |
| `p` | Paste files or an image to the server |
| `g` | Download a file from the server |
| `t` | Open a port of this server on your computer |
| `q` | Quit (sessions keep running) |

You don't need to memorize them: the footer always shows the keys that
work right now.

## Learn more

- [Guide](docs/guide.md): every key, tunnels, backups, settings and commands
- [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

## License

[MIT](LICENSE)
