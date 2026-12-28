import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const zhCn: Dictionary = {
	htmlLang: 'zh-CN',
	ogLocale: 'zh_CN',
	languageName: '简体中文',
	meta: {
		title: 'ASSH：你和你的智能体一直缺少的 SSH 工作区',
		description:
			'连接断了，你的 shell 和智能体照常运行。每台服务器一个标签页，截图直接粘贴到服务器，一键开启端口。构建在你的 SSH 之上。服务器上无需 root。'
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
		title: '一直缺少的 SSH 工作区',
		lead: '献给',
		emphasis: '你和你的智能体。',
		summary:
			'Wi-Fi 断了，笔记本休眠了：你的 shell 和智能体仍在服务器上运行。构建在你的 SSH 之上，而不是取而代之。',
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
