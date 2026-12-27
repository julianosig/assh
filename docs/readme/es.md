<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>El workspace SSH que faltaba.</b><br>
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

## Instalación

```sh
curl -fsSL https://assh.space/install.sh | sh
```

Funciona en macOS (Apple Silicon) y Linux x86_64. Se instala en
`~/.local/bin` sin sudo y verifica la descarga antes de usarla.
Solo necesitas OpenSSH.

## Uso

```sh
assh
```

Elige un servidor de tu `~/.ssh/config` y pulsa **Enter**. Eso es todo:
la primera vez, ASSH se instala solo en el servidor, sin root y sin
nada que configurar.

En el primer arranque eliges una contraseña. Protege tus pestañas guardadas.

## Qué obtienes

- **Sesiones que sobreviven.** Se cae el Wi-Fi o el portátil se suspende,
  y la shell sigue en marcha. La pestaña vuelve donde la dejaste.
- **Todos tus servidores en pestañas.** Una sola ventana para todos.
- **Pega archivos e imágenes.** Copia un archivo o una captura y va
  directo al servidor.
- **Descarga con un explorador de archivos.** Recorre las carpetas del
  servidor y elige un archivo.
- **Puertos con una tecla.** Pulsa `t`, escribe el puerto y se abre en tu
  equipo.
- **Seguro por defecto.** Una bóveda cifrada, bloqueo tras cinco minutos
  de inactividad y copias de seguridad cifradas opcionales.

## Teclas

Dentro de una sesión, pulsa `Ctrl+B`, suelta y luego:

| Tecla     | Qué hace                                      |
| --------- | --------------------------------------------- |
| `d`       | Volver al panel (la sesión sigue en marcha)   |
| `0`–`99`  | Ir a esa pestaña                              |
| `[` / `]` | Pestaña anterior / siguiente                  |
| `p`       | Pegar archivos o una imagen en el servidor    |
| `g`       | Descargar un archivo del servidor             |
| `t`       | Abrir un puerto de este servidor en tu equipo |
| `q`       | Salir (las sesiones siguen en marcha)         |

No hace falta memorizarlas: la barra inferior siempre muestra las teclas
que funcionan en ese momento.

## Más información

- [Guía](../guide.md): todas las teclas, túneles, copias de seguridad, ajustes y comandos
  - La guía completa está en inglés.
- [Cambios](../../CHANGELOG.md) · [Contribuir](../../CONTRIBUTING.md) · [Seguridad](../../SECURITY.md)

## Licencia

[MIT](../../LICENSE)
