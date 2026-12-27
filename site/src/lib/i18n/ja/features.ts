import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Japanese. */
export const features: Dictionary['features'] = {
	eyebrow: 'SSH + ASSH',
	title: 'SSH はそのまま。足りなかったものを足す。',
	pause: '一時停止',
	play: '再生',
	rows: [
		{
			name: 'セッションとサーバー',
			items: [
				{
					motif: 'cycle',
					title: '生き残るセッション',
					text: 'Wi-Fi が切れると SSH も切れる。ASSH はシェルを動かし続け、タブを元に戻します。'
				},
				{
					motif: 'install',
					title: 'セットアップ不要',
					text: 'SSH 経由でサーバーに自動でインストール。tmux も root も不要です。'
				},
				{
					motif: 'tabs',
					title: '全サーバーをタブで',
					text: 'ウィンドウひとつに番号付きのタブ。Ctrl+B と数字で切り替え。'
				},
				{
					motif: 'gauge',
					title: 'サーバー負荷をライブで',
					text: 'Linux サーバーの CPU・メモリ・ディスクをフッターにリアルタイム表示。'
				},
				{
					motif: 'language',
					title: '英語とポルトガル語',
					text: 'l で切り替え。選んだ言語は保存されます。'
				}
			]
		},
		{
			name: 'ファイルとポート',
			items: [
				{
					motif: 'upload',
					title: 'ファイルを貼り付け',
					text: 'ファイルをコピーして Ctrl+B p。サーバーに届き、パスも入力済み。'
				},
				{
					motif: 'image',
					title: 'スクリーンショットも',
					text: 'クリップボードの画像は PNG でアップロード。'
				},
				{
					motif: 'progress',
					title: '届くまで見える',
					text: 'サーバーが受け取った量をバーで表示します。'
				},
				{
					motif: 'folder',
					title: '見て選んでダウンロード',
					text: 'Ctrl+B g でサーバーのフォルダーをたどり、ファイルを保存。'
				},
				{
					motif: 'port',
					title: 'キーひとつでポート',
					text: 't を押してポートを入力。使用中なら次の番号へ。'
				},
				{
					motif: 'terminal',
					title: 'ターミナルはそのまま',
					text: '色、マウス、リンク、画像もそのまま通ります。'
				}
			]
		},
		{
			name: '最初から安全',
			items: [
				{
					motif: 'vault',
					title: '暗号化された保管庫',
					text: 'タブと秘密情報を XChaCha20-Poly1305 と Argon2id で封印。'
				},
				{
					motif: 'shield',
					title: '耐量子',
					text: 'OpenSSH 9+ の鍵交換と、対称鍵だけの保管庫。'
				},
				{
					motif: 'lock',
					title: '自動でロック',
					text: '操作がなければ 5 分でロック。セッションは動き続けます。'
				},
				{
					motif: 'cloud',
					title: '暗号化バックアップ',
					text: 'Cloudflare R2 に送る前に、手元のマシンで封印します。'
				},
				{
					motif: 'socket',
					title: '開いたポートなし',
					text: 'エージェントはあなたのユーザーとして、プライベートなソケットだけで待ち受けます。'
				}
			]
		}
	]
};
