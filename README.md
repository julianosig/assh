<p align="center">
  <img src="site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>The missing SSH workspace for you and your agents.</b><br>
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

## What it fixes

| The pain | With ASSH |
| --- | --- |
| The Wi-Fi drops and the session dies, along with your agent's work. | Shells and agents keep running on the server. The tab comes back where it was. |
| Ten servers, ten agents, ten windows. | One window, one tab each. `Ctrl+B` and a number. |
| Your agent runs on a server and can't see your screenshot. | Copy it and press `Ctrl+B` `p`: it goes to the server and its path lands in the prompt. |
| Your agent started a dev server you can't open. | Press `Ctrl+B` `t` and type the port: it opens on your computer. |
| `scp` every time you need a file. | Paste files with `Ctrl+B` `p`. Get them back with `Ctrl+B` `g`. |
| Keys spread around, and a laptop you might lose. | Encrypted backups of your SSH keys and settings, and a lock when you walk away. |

No tmux, no root and nothing to configure on the server.

## Install

```sh
curl -fsSL https://assh.space/install.sh | sh
```

macOS (Apple Silicon) or Linux x86_64. It installs into `~/.local/bin`
without sudo. All you need is OpenSSH.

## Use

```sh
assh
```

Pick a server from your `~/.ssh/config` and press **Enter**. The first
time, you choose a password that protects your saved tabs.

Inside a session, press `Ctrl+B`, let go, then:

| Key | What it does |
| --- | --- |
| `d` | Back to the dashboard (the session keeps running) |
| `0`–`99` | Go to that tab |
| `p` | Paste files or a screenshot to the server |
| `g` | Download a file from the server |
| `t` | Open a server port on your computer |
| `q` | Quit (sessions keep running) |

A box in the middle of the screen lists every shortcut while ASSH waits
for the key; `Esc` closes it.

## Learn more

- [Guide](docs/guide.md): every key, ports, backups and settings
- [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

## License

[MIT](LICENSE)
