import type { Dictionary } from '../types.ts';

export const ptBr = {
	htmlLang: 'pt-BR',
	ogLocale: 'pt_BR',
	languageName: 'Português',
	meta: {
		title: 'assh: ssh, evoluído',
		description:
			'O ssh que você já usa, evoluído: sessões que sobrevivem a quedas de conexão, arquivos colados direto no servidor e portas com uma tecla. Roda sobre o seu OpenSSH e ~/.ssh/config. Sem root nos servidores.'
	},
	nav: {
		skip: 'Pular para o conteúdo',
		home: 'Início do assh',
		primary: 'Principal',
		features: 'Recursos',
		install: 'Instalar',
		docs: 'Docs',
		language: 'Idioma'
	},
	hero: {
		before: 'ssh,',
		accent: 'evoluído.',
		summary:
			'O mesmo OpenSSH, o mesmo ~/.ssh/config. Agora as sessões sobrevivem a quedas, arquivos vão direto para o servidor e portas abrem com uma tecla.',
		badges: [
			{ icon: 'license', strong: 'Código aberto', rest: 'MIT' },
			{ icon: 'terminal', strong: 'Seu OpenSSH', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: 'Sem root', rest: 'nos servidores' }
		]
	},
	install: {
		heading: 'Instalar',
		caption: 'macOS (Apple Silicon) e Linux x86_64 · instala em ~/.local/bin, sem sudo',
		source: 'Código no GitHub',
		copy: 'Copiar',
		copied: 'Copiado',
		failed: 'Não copiou'
	},
	compare: {
		eyebrow: 'ssh vs assh',
		title: 'Tudo o que você já faz, sem a dor',
		before: 'ssh',
		after: 'assh',
		items: [
			{
				icon: 'unplug',
				title: 'Sessões que sobrevivem',
				before: 'O Wi-Fi cai e o shell morre junto.',
				after: 'O shell segue rodando e a aba volta sozinha.'
			},
			{
				icon: 'server',
				title: 'Nada para configurar',
				before: 'tmux ou screen em cada servidor, à mão.',
				after: 'Um agente vai sozinho por SSH. Sem root.'
			},
			{
				icon: 'window',
				title: 'Uma janela, todos os servidores',
				before: 'Uma janela de terminal por servidor.',
				after: 'Abas numeradas: Ctrl+B e o número.'
			},
			{
				icon: 'paste',
				title: 'Cole arquivos e imagens',
				before: 'scp em outra aba só para mandar um print.',
				after: 'Ctrl+B p envia e digita o caminho.'
			},
			{
				icon: 'download',
				title: 'Navegue e baixe',
				before: 'scp de volta, adivinhando o caminho.',
				after: 'Ctrl+B g navega nas pastas do servidor.'
			},
			{
				icon: 'network',
				title: 'Portas com uma tecla',
				before: 'ssh -L 5432:localhost:5432 de cabeça.',
				after: 'Aperte t e digite a porta. Ocupada? Vai a próxima.'
			}
		]
	},
	security: {
		eyebrow: 'Seguro por padrão',
		title: 'Seus segredos ficam selados',
		items: [
			{ icon: 'vault', title: 'Cofre cifrado', text: 'XChaCha20-Poly1305 com chave Argon2id.' },
			{
				icon: 'timer',
				title: 'Bloqueia sozinho',
				text: 'Após cinco minutos parado; as sessões seguem.'
			},
			{
				icon: 'backup',
				title: 'Backups cifrados',
				text: 'Selados na sua máquina antes do Cloudflare R2.'
			}
		]
	},
	footer: {
		product: 'Produto',
		developers: 'Desenvolvimento',
		project: 'Projeto',
		language: 'Idioma',
		labels: {
			features: 'Recursos',
			install: 'Instalar',
			docs: 'Documentação',
			releases: 'Versões',
			changelog: 'Mudanças',
			repo: 'GitHub',
			license: 'Licença MIT',
			issues: 'Problemas'
		}
	}
} satisfies Dictionary;
