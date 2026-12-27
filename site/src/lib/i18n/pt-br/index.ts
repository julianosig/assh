import type { Dictionary } from '../types.ts';

export const ptBr = {
	htmlLang: 'pt-BR',
	ogLocale: 'pt_BR',
	languageName: 'Português',
	meta: {
		title: 'ASSH: o workspace SSH que faltava',
		description:
			'Feito sobre o seu SSH, não no lugar dele: sessões que sobrevivem a quedas de conexão, arquivos colados direto no servidor e portas com uma tecla. As mesmas chaves, o mesmo ~/.ssh/config. Sem root nos servidores.'
	},
	nav: {
		skip: 'Pular para o conteúdo',
		home: 'Início do ASSH',
		primary: 'Principal',
		features: 'Recursos',
		install: 'Instalar',
		docs: 'Docs',
		language: 'Idioma'
	},
	hero: {
		before: 'O',
		accent: 'workspace SSH',
		lead: 'que faltava:',
		words: ['seguro.', 'persistente.', 'pós-quântico.', 'open source.', 'gratuito.'],
		summary:
			'Feito sobre o seu SSH, não no lugar dele. As mesmas chaves, o mesmo ~/.ssh/config. E mais: sessões que sobrevivem, arquivos colados e portas com uma tecla.',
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
		eyebrow: 'SSH + ASSH',
		title: 'Fique com o SSH. Ganhe o que ele nunca teve.',
		before: 'SSH',
		after: '+ ASSH',
		items: [
			{
				icon: 'unplug',
				title: 'Sessões que sobrevivem',
				before: 'Conecta você ao servidor.',
				after: 'Mantém a sessão viva quando a conexão cai.'
			},
			{
				icon: 'server',
				title: 'Nada para configurar',
				before: 'Abre um shell em qualquer servidor.',
				after: 'Faz ele durar, sem tmux e sem root.'
			},
			{
				icon: 'window',
				title: 'Uma janela, todos os servidores',
				before: 'Uma conexão por terminal.',
				after: 'Todos os servidores em abas numeradas: Ctrl+B e o número.'
			},
			{
				icon: 'paste',
				title: 'Cole arquivos e imagens',
				before: 'Leva o que você digita.',
				after: 'Leva também o que você copia: Ctrl+B p envia.'
			},
			{
				icon: 'download',
				title: 'Navegue e baixe',
				before: 'Roda comandos no servidor.',
				after: 'Navega nas pastas do servidor: Ctrl+B g baixa.'
			},
			{
				icon: 'network',
				title: 'Portas com uma tecla',
				before: 'Encaminha portas com -L.',
				after: 'Aperte t e digite a porta; ele lembra.'
			}
		]
	},
	security: {
		eyebrow: 'Seguro por padrão',
		title: 'Seus segredos ficam selados',
		items: [
			{ icon: 'vault', title: 'Cofre cifrado', text: 'XChaCha20-Poly1305 com chave Argon2id.' },
			{
				icon: 'quantum',
				title: 'Pós-quântico',
				text: 'Com OpenSSH 9+ nas duas pontas, a troca de chaves é pós-quântica; o cofre usa só chaves simétricas de 256 bits.'
			},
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
