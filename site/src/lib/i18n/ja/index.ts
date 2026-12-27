import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const ja: Dictionary = {
	htmlLang: 'ja',
	ogLocale: 'ja_JP',
	languageName: '日本語',
	meta: {
		title: 'ASSH：ずっと欲しかった SSH ワークスペース',
		description:
			'SSH を置き換えるのではなく、その上に構築。接続が切れても生き残るセッション、サーバーへ直接貼り付けるファイル、キーひとつで開くポート。鍵も ~/.ssh/config もそのまま。サーバーに root は不要です。'
	},
	nav: {
		skip: '本文へスキップ',
		home: 'ASSH ホーム',
		primary: 'メイン',
		features: '機能',
		install: 'インストール',
		docs: 'ドキュメント',
		language: '言語'
	},
	hero: {
		before: 'ずっと欲しかった',
		accent: 'SSH ワークスペース',
		lead: 'しかも',
		words: ['安全。', '途切れない。', '耐量子。', 'オープンソース。', '無料。'],
		summary:
			'SSH を置き換えず、その上に構築。鍵も ~/.ssh/config もそのまま。そこに、生き残るセッション、貼り付けるだけのファイル、キーひとつのポートを。',
		badges: [
			{ icon: 'license', strong: 'オープンソース', rest: 'MIT' },
			{ icon: 'terminal', strong: 'あなたの OpenSSH', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: 'root 不要', rest: 'サーバー側' }
		]
	},
	install: {
		heading: 'インストール',
		caption: 'macOS（Apple Silicon）と Linux x86_64 · ~/.local/bin にインストール、sudo 不要',
		source: 'GitHub でソースを見る',
		copy: 'コピー',
		copied: 'コピーしました',
		failed: 'コピーできませんでした'
	},
	features,
	footer: {
		product: 'プロダクト',
		developers: '開発者',
		project: 'プロジェクト',
		language: '言語',
		labels: {
			features: '機能',
			install: 'インストール',
			docs: 'ドキュメント',
			releases: 'リリース',
			changelog: '変更履歴',
			repo: 'GitHub',
			license: 'MIT ライセンス',
			issues: 'Issue'
		}
	}
};
