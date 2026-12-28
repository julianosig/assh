import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Japanese: each one a pain it removes. */
export const features: Dictionary['features'] = {
	eyebrow: '解決すること',
	title: 'SSH はそのまま。足りなかったものを足す。',
	pause: '一時停止',
	play: '再生',
	rows: [
		{
			name: '接続が切れても',
			items: [
				{
					motif: 'cycle',
					title: 'Wi-Fi が切れても、作業は続く。',
					text: 'シェルもエージェントもサーバーで動き続け、タブは元の場所に戻ります。'
				},
				{
					motif: 'tabs',
					title: 'エージェントごとにタブ',
					text: 'すべてのサーバーとエージェントをひとつのウィンドウに。Ctrl+B と数字で切り替え。'
				},
				{
					motif: 'gauge',
					title: '何がサーバーを食っているか',
					text: 'CPU・メモリ・ディスクをフッターにリアルタイム表示。'
				},
				{
					motif: 'install',
					title: 'セットアップ不要',
					text: 'tmux も root も不要。ASSH が SSH 経由で自分をインストールします。'
				},
				{
					motif: 'terminal',
					title: 'ターミナルはそのまま',
					text: '色、マウス、リンク、画像もそのまま通ります。'
				}
			]
		},
		{
			name: 'ファイルとポート',
			items: [
				{
					motif: 'image',
					title: 'エージェントに画面を見せる',
					text: 'スクリーンショットをコピーして Ctrl+B p。パスがプロンプトに入ります。'
				},
				{
					motif: 'upload',
					title: '貼り付けるだけ、scp 不要',
					text: 'コピーしたファイルがサーバーへ届き、パスも入力済み。'
				},
				{
					motif: 'folder',
					title: 'ファイルを手元へ',
					text: 'Ctrl+B g でサーバーをたどってダウンロード。'
				},
				{
					motif: 'port',
					title: 'エージェントが起動したものを開く',
					text: 'Ctrl+B t を押してポートを入力。あなたのコンピューターで開きます。'
				}
			]
		},
		{
			name: '最初から安全',
			items: [
				{
					motif: 'vault',
					title: '暗号化された保管庫',
					text: 'タブと秘密情報をあなたのパスワードで封印。'
				},
				{
					motif: 'shield',
					title: '耐量子',
					text: '保管庫とバックアップは耐量子暗号で守られます。'
				},
				{
					motif: 'lock',
					title: '離席するとロック',
					text: '操作がなければ 5 分でロック。エージェントは動き続けます。'
				},
				{
					motif: 'cloud',
					title: 'ノート PC をなくしても大丈夫',
					text: '鍵とタブを暗号化して、あなたの R2 バケットにバックアップ。'
				},
				{
					motif: 'socket',
					title: '開いたポートなし',
					text: 'あなたのユーザーとして、プライベートなソケットで動きます。'
				}
			]
		}
	]
};
