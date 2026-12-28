<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>あなたとエージェントのための、ずっと欲しかった SSH ワークスペース。</b><br>
  SSH を置き換えるのではなく、その上に構築。
</p>

<p align="center">
  <a href="https://assh.space/ja">ウェブサイト</a> ·
  <a href="../guide.md">ガイド</a> ·
  <a href="https://github.com/julianosig/assh/releases/latest">ダウンロード</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> ·
  <a href="pt-BR.md">Português (Brasil)</a> ·
  <a href="es.md">Español</a> ·
  <a href="zh-CN.md">简体中文</a> ·
  <a href="hi.md">हिन्दी</a> ·
  <a href="fr.md">Français</a> ·
  <a href="de.md">Deutsch</a> ·
  日本語 ·
  <a href="ru.md">Русский</a> ·
  <a href="id.md">Bahasa Indonesia</a> ·
  <a href="ko.md">한국어</a>
</p>

## 解決すること

| よくある悩み | ASSH なら |
| --- | --- |
| Wi-Fi が切れるとセッションが落ち、エージェントの作業も消える。 | シェルもエージェントもサーバーで動き続けます。タブは元の場所に戻ります。 |
| サーバー 10 台、エージェント 10 個、ウィンドウ 10 枚。 | ウィンドウひとつに、それぞれのタブ。`Ctrl+B` と数字で切り替え。 |
| エージェントはサーバーで動いていて、あなたのスクリーンショットが見えない。 | コピーして `Ctrl+B` `p`：サーバーに届き、パスがプロンプトに入ります。 |
| エージェントが起動した開発サーバーを開けない。 | `Ctrl+B` `t` を押してポートを入力：あなたのコンピューターで開きます。 |
| ファイルが必要になるたびに `scp`。 | `Ctrl+B` `p` でファイルを貼り付け、`Ctrl+B` `g` で手元へ。 |
| 鍵はあちこちに散らばり、ノート PC はなくすかもしれない。 | SSH 鍵と設定の暗号化バックアップ、そして離席時のロック。 |

tmux も root も不要、サーバー側の設定も一切いりません。

## インストール

```sh
curl -fsSL https://assh.space/install.sh | sh
```

macOS（Apple Silicon）または Linux x86_64。sudo なしで `~/.local/bin` に
インストールします。必要なのは OpenSSH だけです。

## 使い方

```sh
assh
```

`~/.ssh/config` からサーバーを選んで **Enter** を押します。初回は、
保存したタブを守るパスワードを決めます。

セッション中に `Ctrl+B` を押して離し、続けて次のキーを押します。

| キー | 動作 |
| --- | --- |
| `d` | ダッシュボードに戻る（セッションは動き続けます） |
| `0`–`99` | そのタブへ移動 |
| `p` | ファイルやスクリーンショットをサーバーに貼り付け |
| `g` | サーバーからファイルをダウンロード |
| `t` | サーバーのポートをあなたのコンピューターで開く |
| `q` | 終了（セッションは動き続けます） |

フッターには、いま使えるキーが常に表示されます。

## さらに詳しく

- [ガイド](../guide.md)：すべてのキー、ポート、バックアップ、設定
  （ガイドの全文は英語です。）
- [変更履歴](../../CHANGELOG.md) · [コントリビュート](../../CONTRIBUTING.md) · [セキュリティ](../../SECURITY.md)

## ライセンス

[MIT](../../LICENSE)
