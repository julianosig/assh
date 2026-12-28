<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>Le workspace SSH qui manquait pour vous et vos agents.</b><br>
  Construit sur votre SSH, pas à sa place.
</p>

<p align="center">
  <a href="https://assh.space/fr">Site web</a> ·
  <a href="../guide.md">Guide</a> ·
  <a href="https://github.com/julianosig/assh/releases/latest">Télécharger</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> ·
  <a href="pt-BR.md">Português (Brasil)</a> ·
  <a href="es.md">Español</a> ·
  <a href="zh-CN.md">简体中文</a> ·
  <a href="hi.md">हिन्दी</a> ·
  Français ·
  <a href="de.md">Deutsch</a> ·
  <a href="ja.md">日本語</a> ·
  <a href="ru.md">Русский</a> ·
  <a href="id.md">Bahasa Indonesia</a> ·
  <a href="ko.md">한국어</a>
</p>

## Ce que ça résout

| Le problème | Avec ASSH |
| --- | --- |
| Le Wi-Fi tombe et la session meurt, avec le travail de votre agent. | Shells et agents continuent de tourner sur le serveur. L'onglet revient là où il était. |
| Dix serveurs, dix agents, dix fenêtres. | Une fenêtre, un onglet pour chacun. `Ctrl+B` et un numéro. |
| Votre agent tourne sur un serveur et ne voit pas votre capture d'écran. | Copiez-la et appuyez sur `Ctrl+B` `p` : elle part sur le serveur et son chemin arrive dans le prompt. |
| Votre agent a lancé un serveur de développement que vous ne pouvez pas ouvrir. | Appuyez sur `Ctrl+B` `t` et tapez le port : il s'ouvre sur votre ordinateur. |
| `scp` chaque fois qu'il vous faut un fichier. | Collez des fichiers avec `Ctrl+B` `p`. Récupérez-les avec `Ctrl+B` `g`. |
| Des clés éparpillées, et un portable que vous pourriez perdre. | Des sauvegardes chiffrées de vos clés SSH et de vos réglages, et un verrouillage quand vous vous éloignez. |

Sans tmux, sans root et rien à configurer sur le serveur.

## Installation

```sh
curl -fsSL https://assh.space/install.sh | sh
```

macOS (Apple Silicon) ou Linux x86_64. Il s'installe dans `~/.local/bin`
sans sudo. Il vous faut seulement OpenSSH.

## Utilisation

```sh
assh
```

Choisissez un serveur de votre `~/.ssh/config` et appuyez sur **Enter**.
La première fois, vous choisissez un mot de passe qui protège vos onglets
enregistrés.

Dans une session, appuyez sur `Ctrl+B`, relâchez, puis :

| Touche | Action |
| --- | --- |
| `d` | Retour au tableau de bord (la session continue) |
| `0`–`99` | Aller à cet onglet |
| `p` | Coller des fichiers ou une capture d'écran sur le serveur |
| `g` | Télécharger un fichier depuis le serveur |
| `t` | Ouvrir un port du serveur sur votre ordinateur |
| `q` | Quitter (les sessions continuent) |

La barre du bas affiche toujours les touches disponibles à cet instant.

## En savoir plus

- [Guide](../guide.md) : toutes les touches, ports, sauvegardes et réglages
  - Le guide complet est en anglais.
- [Changelog](../../CHANGELOG.md) · [Contribuer](../../CONTRIBUTING.md) · [Sécurité](../../SECURITY.md)

## Licence

[MIT](../../LICENSE)
