import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const ptBr = {
	htmlLang: 'pt-BR',
	ogLocale: 'pt_BR',
	languageName: 'Português',
	meta: {
		title: 'ASSH: o workspace SSH que faltava para você e seus agentes',
		description:
			'Seus terminais e agentes continuam rodando quando a conexão cai. Uma aba por servidor, prints colados no servidor, portas abertas com uma tecla. Feito sobre o seu SSH. Sem root nos servidores.'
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
		title: 'O workspace SSH que faltava',
		lead: 'para ',
		emphasis: 'você e seus agentes.',
		summary:
			'O Wi-Fi caiu, o notebook dormiu: seus terminais e agentes continuam rodando no servidor. Feito sobre o seu SSH, não no lugar dele.',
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
	features,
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
