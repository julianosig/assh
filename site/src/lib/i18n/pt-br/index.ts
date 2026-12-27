import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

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
