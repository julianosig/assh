<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>ずっと欲しかった SSH ワークスペース。</b><br>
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

## インストール

```sh
curl -fsSL https://assh.space/install.sh | sh
```

macOS（Apple Silicon）と Linux x86_64 で動作します。sudo なしで
`~/.local/bin` にインストールし、使う前にダウンロードを検証します。
必要なのは OpenSSH だけです。

## 使い方

```sh
assh
```

`~/.ssh/config` からサーバーを選んで **Enter** を押すだけ。
初回は ASSH がサーバーに自分自身をセットアップします。root も設定も不要です。

初回起動時にパスワードを決めます。保存したタブはこのパスワードで守られます。

## できること

- **生き残るセッション。** Wi-Fi が切れても、ノート PC がスリープしても、
  シェルは動き続けます。タブは離れたときの状態に戻ります。
- **すべてのサーバーをタブで。** ひとつのウィンドウにまとめて。
- **ファイルや画像を貼り付け。** ファイルやスクリーンショットをコピーすれば、
  そのままサーバーへ届きます。
- **ファイルブラウザーでダウンロード。** サーバーのフォルダーをたどって
  ファイルを選ぶだけ。
- **キーひとつでポート。** `t` を押してポートを入力すると、
  あなたのコンピューターで開きます。
- **最初から安全。** 暗号化された保管庫、5 分操作がなければロック、
  そして任意の暗号化バックアップ。

## キー操作

セッション中に `Ctrl+B` を押して離し、続けて次のキーを押します。

| キー      | 動作                                               |
| --------- | -------------------------------------------------- |
| `d`       | ダッシュボードに戻る（セッションは動き続けます）   |
| `0`–`99`  | そのタブへ移動                                     |
| `[` / `]` | 前 / 次のタブ                                      |
| `p`       | ファイルや画像をサーバーに貼り付け                 |
| `g`       | サーバーからファイルをダウンロード                 |
| `t`       | このサーバーのポートをあなたのコンピューターで開く |
| `q`       | 終了（セッションは動き続けます）                   |

覚える必要はありません。フッターに、いま使えるキーが常に表示されます。

## さらに詳しく

- [ガイド](../guide.md)：すべてのキー、トンネル、バックアップ、設定、コマンド
  （ガイドの全文は英語です。）
- [変更履歴](../../CHANGELOG.md) · [コントリビュート](../../CONTRIBUTING.md) · [セキュリティ](../../SECURITY.md)

## ライセンス

[MIT](../../LICENSE)
