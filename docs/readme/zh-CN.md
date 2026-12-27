<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>一直缺少的 SSH 工作区。</b><br>
  构建在你的 SSH 之上，而不是取而代之。
</p>

<p align="center">
  <a href="https://assh.space/zh-cn">网站</a> ·
  <a href="../guide.md">指南</a> ·
  <a href="https://github.com/julianosig/assh/releases/latest">下载</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> ·
  <a href="pt-BR.md">Português (Brasil)</a> ·
  <a href="es.md">Español</a> ·
  简体中文 ·
  <a href="hi.md">हिन्दी</a> ·
  <a href="fr.md">Français</a> ·
  <a href="de.md">Deutsch</a> ·
  <a href="ja.md">日本語</a> ·
  <a href="ru.md">Русский</a> ·
  <a href="id.md">Bahasa Indonesia</a> ·
  <a href="ko.md">한국어</a>
</p>

## 安装

```sh
curl -fsSL https://assh.space/install.sh | sh
```

支持 macOS（Apple Silicon）和 Linux x86_64。它安装到 `~/.local/bin`，
不需要 sudo，并会在使用前校验下载的文件。你只需要 OpenSSH。

## 使用

```sh
assh
```

从你的 `~/.ssh/config` 里选一台服务器，按 **Enter**。就这么简单：
第一次连接时，ASSH 会自行在服务器上完成安装，不需要 root，也无需任何配置。

首次运行时你需要设置一个密码，用来保护你保存的标签页。

## 你能得到什么

- **不会断的会话。** Wi-Fi 断了或笔记本休眠了，shell 照常运行。
  标签页会回到你离开时的样子。
- **所有服务器，尽在标签页。** 一个窗口管理全部服务器。
- **粘贴文件和图片。** 复制一个文件或一张截图，它会直接传到服务器上。
- **用文件浏览器下载。** 浏览服务器上的文件夹，选一个文件即可。
- **一键开端口。** 按 `t`，输入端口，它就会在你的电脑上打开。
- **默认安全。** 加密保险库、闲置五分钟自动锁定，以及可选的加密备份。

## 快捷键

在会话中按下 `Ctrl+B`，松开，然后按：

| 按键      | 作用                                 |
| --------- | ------------------------------------ |
| `d`       | 返回仪表盘（会话继续运行）           |
| `0`–`99`  | 跳到对应标签页                       |
| `[` / `]` | 上一个 / 下一个标签页                |
| `p`       | 把文件或图片粘贴到服务器             |
| `g`       | 从服务器下载文件                     |
| `t`       | 在你的电脑上打开这台服务器的一个端口 |
| `q`       | 退出（会话继续运行）                 |

不必死记：底栏始终显示当前可用的按键。

## 了解更多

- [指南](../guide.md)：所有按键、隧道、备份、设置和命令
  （完整指南为英文。）
- [更新日志](../../CHANGELOG.md) · [参与贡献](../../CONTRIBUTING.md) · [安全](../../SECURITY.md)

## 许可证

[MIT](../../LICENSE)
