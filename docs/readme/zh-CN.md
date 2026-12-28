<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>你和你的智能体一直缺少的 SSH 工作区。</b><br>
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

## 它解决的问题

| 痛点 | 用 ASSH |
| --- | --- |
| Wi-Fi 一断，会话就没了，智能体的工作也跟着没了。 | shell 和智能体在服务器上继续运行。标签页回到原处。 |
| 十台服务器，十个智能体，十个窗口。 | 一个窗口，各占一个标签页。`Ctrl+B` 加数字。 |
| 智能体跑在服务器上，看不到你的截图。 | 复制截图，按 `Ctrl+B` `p`：截图传到服务器，路径直接填进提示符。 |
| 智能体启动了一个开发服务器，你却打不开。 | 按 `Ctrl+B` `t`，输入端口：它会在你的电脑上打开。 |
| 每次要个文件都得 `scp`。 | 用 `Ctrl+B` `p` 粘贴文件，用 `Ctrl+B` `g` 拿回来。 |
| 密钥四处散落，笔记本还可能丢。 | SSH 密钥和设置的加密备份，以及离开即锁定。 |

不用 tmux，不用 root，服务器上什么都不用配置。

## 安装

```sh
curl -fsSL https://assh.space/install.sh | sh
```

支持 macOS（Apple Silicon）或 Linux x86_64。安装到 `~/.local/bin`，
不需要 sudo。你只需要 OpenSSH。

## 使用

```sh
assh
```

从你的 `~/.ssh/config` 里选一台服务器，按 **Enter**。第一次使用时，
你需要设置一个密码，用来保护你保存的标签页。

在会话中按下 `Ctrl+B`，松开，然后按：

| 按键 | 作用 |
| --- | --- |
| `d` | 返回仪表盘（会话继续运行） |
| `0`–`99` | 跳到对应标签页 |
| `p` | 把文件或截图粘贴到服务器 |
| `g` | 从服务器下载文件 |
| `t` | 在你的电脑上打开服务器的端口 |
| `q` | 退出（会话继续运行） |

底栏始终显示当前可用的按键。

## 了解更多

- [指南](../guide.md)：所有按键、端口、备份和设置
  （完整指南为英文。）
- [更新日志](../../CHANGELOG.md) · [参与贡献](../../CONTRIBUTING.md) · [安全](../../SECURITY.md)

## 许可证

[MIT](../../LICENSE)
