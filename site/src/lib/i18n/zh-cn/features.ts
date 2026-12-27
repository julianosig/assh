import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Simplified Chinese. */
export const features: Dictionary['features'] = {
	eyebrow: 'SSH + ASSH',
	title: '保留 SSH，补上它从未有过的。',
	pause: '暂停',
	play: '播放',
	rows: [
		{
			name: '会话与服务器',
			items: [
				{
					motif: 'cycle',
					title: '不会断的会话',
					text: 'Wi-Fi 一断，SSH 就断。ASSH 让 shell 继续运行，并把标签页找回来。'
				},
				{
					motif: 'install',
					title: '无需配置',
					text: '它通过 SSH 自行安装到服务器上。不用 tmux，不用 root。'
				},
				{
					motif: 'tabs',
					title: '所有服务器，尽在标签页',
					text: '一个窗口，编号标签页：Ctrl+B 加数字。'
				},
				{
					motif: 'gauge',
					title: '实时服务器负载',
					text: 'Linux 服务器的 CPU、内存和磁盘，实时显示在底栏。'
				},
				{
					motif: 'language',
					title: '英语和葡萄牙语',
					text: '按 l 切换，选择会被记住。'
				}
			]
		},
		{
			name: '文件与端口',
			items: [
				{
					motif: 'upload',
					title: '粘贴文件',
					text: '复制文件，按 Ctrl+B p：文件落到服务器上，路径已替你输入。'
				},
				{
					motif: 'image',
					title: '粘贴截图',
					text: '剪贴板里的图片以 PNG 上传。'
				},
				{
					motif: 'progress',
					title: '看着它到达',
					text: '进度条显示服务器已收到多少。'
				},
				{
					motif: 'folder',
					title: '浏览并下载',
					text: 'Ctrl+B g 浏览服务器的文件夹并保存文件。'
				},
				{
					motif: 'port',
					title: '一键开端口',
					text: '按 t 输入端口；端口被占用就顺延到下一个。'
				},
				{
					motif: 'terminal',
					title: '终端原封不动',
					text: '颜色、鼠标、链接和图片都原样透传。'
				}
			]
		},
		{
			name: '默认安全',
			items: [
				{
					motif: 'vault',
					title: '加密保险库',
					text: '标签页和机密信息用 XChaCha20-Poly1305 与 Argon2id 封存。'
				},
				{
					motif: 'shield',
					title: '抗量子',
					text: 'OpenSSH 9+ 的密钥交换，加上只用对称密钥的保险库。'
				},
				{
					motif: 'lock',
					title: '自动锁定',
					text: '闲置五分钟后锁定。会话照常运行。'
				},
				{
					motif: 'cloud',
					title: '加密备份',
					text: '先在你的机器上封存，再送往 Cloudflare R2。'
				},
				{
					motif: 'socket',
					title: '不开放端口',
					text: '代理以你的用户身份，只监听私有套接字。'
				}
			]
		}
	]
};
