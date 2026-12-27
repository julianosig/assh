<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>Der SSH-Workspace, der noch fehlte.</b><br>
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

## Installation

```sh
curl -fsSL https://assh.space/install.sh | sh
```

Läuft auf macOS (Apple Silicon) und Linux x86_64. Installiert ohne sudo
nach `~/.local/bin` und prüft den Download vor der Verwendung.
Du brauchst nur OpenSSH.

## Benutzung

```sh
assh
```

Wähle einen Server aus deiner `~/.ssh/config` und drücke **Enter**. Das war's:
Beim ersten Mal richtet sich ASSH selbst auf dem Server ein, ohne root und
ohne dass du etwas konfigurieren musst.

Beim ersten Start legst du ein Passwort fest. Es schützt deine gespeicherten
Tabs.

## Was du bekommst

- **Sessions, die überleben.** Das WLAN bricht ab oder der Laptop schläft
  ein, und die Shell läuft weiter. Der Tab kommt genau dort zurück, wo du
  aufgehört hast.
- **Alle Server in Tabs.** Ein Fenster für alle.
- **Dateien und Bilder einfügen.** Kopiere eine Datei oder einen Screenshot,
  und sie landet direkt auf dem Server.
- **Download mit Dateibrowser.** Durchsuche die Ordner des Servers und wähle
  eine Datei.
- **Ports mit einer Taste.** Drücke `t`, gib den Port ein, und er öffnet sich
  auf deinem Rechner.
- **Sicher ab Werk.** Ein verschlüsselter Tresor, Sperre nach fünf Minuten
  Leerlauf und optionale verschlüsselte Backups.

## Tasten

Drücke in einer Session `Ctrl+B`, lass los, dann:

| Taste     | Funktion                                            |
| --------- | --------------------------------------------------- |
| `d`       | Zurück zum Dashboard (die Session läuft weiter)     |
| `0`–`99`  | Zu diesem Tab wechseln                              |
| `[` / `]` | Vorheriger / nächster Tab                           |
| `p`       | Dateien oder ein Bild auf den Server einfügen       |
| `g`       | Eine Datei vom Server herunterladen                 |
| `t`       | Einen Port dieses Servers auf deinem Rechner öffnen |
| `q`       | Beenden (Sessions laufen weiter)                    |

Auswendig lernen musst du sie nicht: Die Fußzeile zeigt immer die Tasten,
die gerade funktionieren.

## Mehr erfahren

- [Anleitung](../guide.md): alle Tasten, Tunnel, Backups, Einstellungen und Befehle
  - Die vollständige Anleitung ist auf Englisch.
- [Changelog](../../CHANGELOG.md) · [Mitwirken](../../CONTRIBUTING.md) · [Sicherheit](../../SECURITY.md)

## Lizenz

[MIT](../../LICENSE)
