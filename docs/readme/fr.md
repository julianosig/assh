<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>Le workspace SSH qui manquait.</b><br>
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

## Installation

```sh
curl -fsSL https://assh.space/install.sh | sh
```

Fonctionne sur macOS (Apple Silicon) et Linux x86_64. Il s'installe dans
`~/.local/bin` sans sudo et vérifie le téléchargement avant de l'utiliser.
Il vous faut seulement OpenSSH.

## Utilisation

```sh
assh
```

Choisissez un serveur de votre `~/.ssh/config` et appuyez sur **Enter**.
C'est tout : la première fois, ASSH s'installe tout seul sur le serveur,
sans root et sans rien à configurer.

Au premier lancement, vous choisissez un mot de passe. Il protège vos
onglets enregistrés.

## Ce que vous obtenez

- **Des sessions qui survivent.** Le Wi-Fi tombe ou le portable se met en
  veille, et le shell continue de tourner. L'onglet revient là où vous
  l'aviez laissé.
- **Tous vos serveurs en onglets.** Une seule fenêtre pour tous.
- **Collez fichiers et images.** Copiez un fichier ou une capture d'écran,
  il part directement sur le serveur.
- **Téléchargez avec un explorateur de fichiers.** Parcourez les dossiers
  du serveur et choisissez un fichier.
- **Des ports en une touche.** Appuyez sur `t`, tapez le port et il s'ouvre
  sur votre ordinateur.
- **Sûr par défaut.** Un coffre chiffré, un verrouillage après cinq minutes
  d'inactivité et des sauvegardes chiffrées en option.

## Touches

Dans une session, appuyez sur `Ctrl+B`, relâchez, puis :

| Touche    | Action                                            |
| --------- | ------------------------------------------------- |
| `d`       | Retour au tableau de bord (la session continue)   |
| `0`–`99`  | Aller à cet onglet                                |
| `[` / `]` | Onglet précédent / suivant                        |
| `p`       | Coller des fichiers ou une image sur le serveur   |
| `g`       | Télécharger un fichier depuis le serveur          |
| `t`       | Ouvrir un port de ce serveur sur votre ordinateur |
| `q`       | Quitter (les sessions continuent)                 |

Inutile de les retenir : la barre du bas affiche toujours les touches
disponibles à cet instant.

## En savoir plus

- [Guide](../guide.md) : toutes les touches, tunnels, sauvegardes, réglages et commandes
  - Le guide complet est en anglais.
- [Changelog](../../CHANGELOG.md) · [Contribuer](../../CONTRIBUTING.md) · [Sécurité](../../SECURITY.md)

## Licence

[MIT](../../LICENSE)
