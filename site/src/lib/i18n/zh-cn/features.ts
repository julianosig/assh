import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Simplified Chinese: each one a pain it removes. */
export const features: Dictionary['features'] = {
	eyebrow: '它解决的问题',
	title: '保留 SSH，补上它从未有过的。',
	pause: '暂停',
	play: '播放',
	rows: [
		{
			name: '连接断开时',
			items: [
				{
					motif: 'cycle',
					title: 'Wi-Fi 断了，工作照常。',
					text: 'shell 和智能体在服务器上继续运行。标签页回到原处。'
				},
				{
					motif: 'tabs',
					title: '每个智能体一个标签页',
					text: '所有服务器和智能体都在一个窗口里。Ctrl+B 加数字。'
				},
				{
					motif: 'gauge',
					title: '看清谁在占用服务器',
					text: 'CPU、内存和磁盘，实时显示在底栏。'
				},
				{
					motif: 'install',
					title: '无需配置',
					text: '不用 tmux，不用 root。ASSH 通过 SSH 自行安装。'
				},
				{
					motif: 'terminal',
					title: '终端原封不动',
					text: '颜色、鼠标、链接和图片都原样透传。'
				}
			]
		},
		{
			name: '文件与端口',
			items: [
				{
					motif: 'image',
					title: '给智能体看截图',
					text: '复制截图，按 Ctrl+B p。路径直接填进提示符。'
				},
				{
					motif: 'upload',
					title: '粘贴文件，告别 scp',
					text: '复制的文件直接传到服务器，路径已替你输入。'
				},
				{
					motif: 'folder',
					title: '把文件拿回来',
					text: 'Ctrl+B g：浏览服务器并下载。'
				},
				{
					motif: 'port',
					title: '打开智能体启动的服务',
					text: '按 Ctrl+B t 输入端口：它会在你的电脑上打开。'
				}
			]
		},
		{
			name: '默认安全',
			items: [
				{
					motif: 'vault',
					title: '加密保险库',
					text: '标签页和机密信息用你的密码封存。'
				},
				{
					motif: 'shield',
					title: '抗量子',
					text: '保险库和备份采用抗量子加密。'
				},
				{
					motif: 'lock',
					title: '离开即锁定',
					text: '闲置五分钟后锁定。智能体照常运行。'
				},
				{
					motif: 'cloud',
					title: '笔记本丢了，什么都不丢',
					text: '密钥和标签页加密备份到你的 R2 存储桶。'
				},
				{
					motif: 'socket',
					title: '不开放端口',
					text: '以你的用户身份运行，只用私有套接字。'
				}
			]
		}
	]
};
