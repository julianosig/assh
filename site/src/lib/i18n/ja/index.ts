import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const ja: Dictionary = {
	htmlLang: 'ja',
	ogLocale: 'ja_JP',
	languageName: '日本語',
	meta: {
		title: 'ASSH：あなたとエージェントのための、ずっと欲しかった SSH ワークスペース',
		description:
			'接続が切れても、シェルとエージェントは動き続けます。サーバーごとにひとつのタブ、サーバーへ貼り付けるスクリーンショット、キーひとつで開くポート。あなたの SSH の上に構築。サーバーに root は不要です。'
	},
	nav: {
		skip: '本文へスキップ',
		home: 'ASSH ホーム',
		language: '言語'
	},
	hero: {
		title: '待望の SSH ワークスペース',
		lead: 'いま、',
		emphasis: 'あなたとエージェントのために。',
		summary:
			'接続が切れると、セッションもエージェントの作業も消えてしまう。もう終わりです。ASSH なら、シェルもエージェントもあなたが戻るまでサーバーで動き続けます。',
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
