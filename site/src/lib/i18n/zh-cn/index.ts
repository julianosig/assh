import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const zhCn: Dictionary = {
	htmlLang: 'zh-CN',
	ogLocale: 'zh_CN',
	languageName: '简体中文',
	meta: {
		title: 'ASSH：一直缺少的 SSH 工作区',
		description:
			'构建在你的 SSH 之上，而不是取而代之：断线也不丢的会话、直接粘贴到服务器的文件、一键开启的端口。同样的密钥，同样的 ~/.ssh/config。服务器上无需 root。'
	},
	nav: {
		skip: '跳到正文',
		home: 'ASSH 首页',
		primary: '主导航',
		features: '功能',
		install: '安装',
		docs: '文档',
		language: '语言'
	},
	hero: {
		before: '一直缺少的',
		accent: 'SSH 工作区',
		lead: '真正',
		words: ['安全。', '持久。', '抗量子。', '开源。', '免费。'],
		summary:
			'构建在你的 SSH 之上，而不是取而代之。同样的密钥，同样的 ~/.ssh/config。再加上：不会断的会话、粘贴即传的文件、一键开启的端口。',
		badges: [
			{ icon: 'license', strong: '开源', rest: 'MIT' },
			{ icon: 'terminal', strong: '你的 OpenSSH', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: '无需 root', rest: '服务器端' }
		]
	},
	install: {
		heading: '安装',
		caption: 'macOS（Apple Silicon）和 Linux x86_64 · 安装到 ~/.local/bin，无需 sudo',
		source: 'GitHub 上的源码',
		copy: '复制',
		copied: '已复制',
		failed: '复制失败'
	},
	features,
	footer: {
		product: '产品',
		developers: '开发者',
		project: '项目',
		language: '语言',
		labels: {
			features: '功能',
			install: '安装',
			docs: '文档',
			releases: '版本发布',
			changelog: '更新日志',
			repo: 'GitHub',
			license: 'MIT 许可证',
			issues: '问题反馈'
		}
	}
};
