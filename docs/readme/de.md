<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>Der SSH-Workspace, der dir und deinen Agenten noch fehlte.</b><br>
  Baut auf deinem SSH auf, statt es zu ersetzen.
</p>

<p align="center">
  <a href="https://assh.space/de">Website</a> ·
  <a href="../guide.md">Anleitung</a> ·
  <a href="https://github.com/julianosig/assh/releases/latest">Download</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> ·
  <a href="pt-BR.md">Português (Brasil)</a> ·
  <a href="es.md">Español</a> ·
  <a href="zh-CN.md">简体中文</a> ·
  <a href="hi.md">हिन्दी</a> ·
  <a href="fr.md">Français</a> ·
  Deutsch ·
  <a href="ja.md">日本語</a> ·
  <a href="ru.md">Русский</a> ·
  <a href="id.md">Bahasa Indonesia</a> ·
  <a href="ko.md">한국어</a>
</p>

## Was es löst

| Das Problem | Mit ASSH |
| --- | --- |
| Das WLAN bricht ab, die Session stirbt und mit ihr die Arbeit deines Agenten. | Shells und Agenten laufen auf dem Server weiter. Der Tab kommt zurück, wo er war. |
| Zehn Server, zehn Agenten, zehn Fenster. | Ein Fenster, ein Tab für jeden. `Ctrl+B` und eine Zahl. |
| Dein Agent läuft auf einem Server und sieht deinen Screenshot nicht. | Kopiere ihn und drücke `Ctrl+B` `p`: Er geht auf den Server, und sein Pfad landet im Prompt. |
| Dein Agent hat einen Dev-Server gestartet, den du nicht öffnen kannst. | Drücke `Ctrl+B` `t` und gib den Port ein: Er öffnet sich auf deinem Rechner. |
| `scp`, jedes Mal, wenn du eine Datei brauchst. | Dateien mit `Ctrl+B` `p` einfügen. Mit `Ctrl+B` `g` zurückholen. |
| Schlüssel überall verstreut und ein Laptop, den du verlieren könntest. | Verschlüsselte Backups deiner SSH-Schlüssel und Einstellungen und eine Sperre, wenn du weggehst. |

Kein tmux, kein root und nichts auf dem Server einzurichten.

## Installation

```sh
curl -fsSL https://assh.space/install.sh | sh
```

macOS (Apple Silicon) oder Linux x86_64. Installiert ohne sudo nach
`~/.local/bin`. Du brauchst nur OpenSSH.

## Benutzung

```sh
assh
```

Wähle einen Server aus deiner `~/.ssh/config` und drücke **Enter**. Beim
ersten Mal legst du ein Passwort fest, das deine gespeicherten Tabs schützt.

Drücke in einer Session `Ctrl+B`, lass los, dann:

| Taste | Funktion |
| --- | --- |
| `d` | Zurück zum Dashboard (die Session läuft weiter) |
| `0`–`99` | Zu diesem Tab wechseln |
| `p` | Dateien oder einen Screenshot auf den Server einfügen |
| `g` | Eine Datei vom Server herunterladen |
| `t` | Einen Port des Servers auf deinem Rechner öffnen |
| `q` | Beenden (Sessions laufen weiter) |

Die Fußzeile zeigt immer die Tasten, die gerade funktionieren.

## Mehr erfahren

- [Anleitung](../guide.md): alle Tasten, Ports, Backups und Einstellungen
  - Die vollständige Anleitung ist auf Englisch.
- [Changelog](../../CHANGELOG.md) · [Mitwirken](../../CONTRIBUTING.md) · [Sicherheit](../../SECURITY.md)

## Lizenz

[MIT](../../LICENSE)
