<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>El workspace SSH que faltaba para ti y tus agentes.</b><br>
  Construido sobre tu SSH, no en su lugar.
</p>

<p align="center">
  <a href="https://assh.space/es">Sitio web</a> ·
  <a href="../guide.md">Guía</a> ·
  <a href="https://github.com/julianosig/assh/releases/latest">Descargar</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> ·
  <a href="pt-BR.md">Português (Brasil)</a> ·
  Español ·
  <a href="zh-CN.md">简体中文</a> ·
  <a href="hi.md">हिन्दी</a> ·
  <a href="fr.md">Français</a> ·
  <a href="de.md">Deutsch</a> ·
  <a href="ja.md">日本語</a> ·
  <a href="ru.md">Русский</a> ·
  <a href="id.md">Bahasa Indonesia</a> ·
  <a href="ko.md">한국어</a>
</p>

## Qué resuelve

| El problema | Con ASSH |
| --- | --- |
| Se cae el Wi-Fi y la sesión muere, y con ella el trabajo de tu agente. | Shells y agentes siguen en marcha en el servidor. La pestaña vuelve donde estaba. |
| Diez servidores, diez agentes, diez ventanas. | Una ventana, una pestaña para cada uno. `Ctrl+B` y un número. |
| Tu agente corre en un servidor y no puede ver tu captura de pantalla. | Cópiala y pulsa `Ctrl+B` `p`: va al servidor y su ruta aparece en el prompt. |
| Tu agente levantó un servidor de desarrollo que no puedes abrir. | Pulsa `Ctrl+B` `t` y escribe el puerto: se abre en tu equipo. |
| `scp` cada vez que necesitas un archivo. | Pega archivos con `Ctrl+B` `p`. Recupéralos con `Ctrl+B` `g`. |
| Claves por todas partes y un portátil que podrías perder. | Copias de seguridad cifradas de tus claves SSH y tu configuración, y bloqueo cuando te alejas. |

Sin tmux, sin root y nada que configurar en el servidor.

## Instalación

```sh
curl -fsSL https://assh.space/install.sh | sh
```

macOS (Apple Silicon) o Linux x86_64. Se instala en `~/.local/bin` sin
sudo. Solo necesitas OpenSSH.

## Uso

```sh
assh
```

Elige un servidor de tu `~/.ssh/config` y pulsa **Enter**. La primera
vez, eliges una contraseña que protege tus pestañas guardadas.

Dentro de una sesión, pulsa `Ctrl+B`, suelta y luego:

| Tecla | Qué hace |
| --- | --- |
| `d` | Volver al panel (la sesión sigue en marcha) |
| `0`–`99` | Ir a esa pestaña |
| `p` | Pegar archivos o una captura en el servidor |
| `g` | Descargar un archivo del servidor |
| `t` | Abrir un puerto del servidor en tu equipo |
| `q` | Salir (las sesiones siguen en marcha) |

La barra inferior siempre muestra las teclas que funcionan en ese momento.

## Más información

- [Guía](../guide.md): todas las teclas, puertos, copias de seguridad y ajustes
  - La guía completa está en inglés.
- [Cambios](../../CHANGELOG.md) · [Contribuir](../../CONTRIBUTING.md) · [Seguridad](../../SECURITY.md)

## Licencia

[MIT](../../LICENSE)
