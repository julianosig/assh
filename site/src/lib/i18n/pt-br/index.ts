import type { Dictionary } from '../types.ts';
import { sections } from './sections.ts';

export const ptBr = {
	htmlLang: 'pt-BR',
	ogLocale: 'pt_BR',
	languageName: 'Português',
	meta: {
		title: 'assh: terminais SSH que sobrevivem a um notebook fechado',
		description:
			'Um workspace SSH em um único binário Rust: abas que reconectam, arquivos colados direto no shell remoto, portas espelhadas com uma tecla e um cofre selado. Sem root, sem sudo e sem tmux no servidor.'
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
		before: 'Terminais SSH que sobrevivem a',
		words: [
			'um notebook fechado',
			'um Wi-Fi que caiu',
			'um restart do cliente',
			'uma troca de rede'
		],
		badges: [
			{ strong: 'Código aberto', rest: 'MIT' },
			{ strong: 'Sem root', rest: 'sem sudo, sem tmux' },
			{ strong: 'Cofre selado', rest: 'XChaCha20 + Argon2id' }
		],
		summary:
			'O assh mantém seus shells rodando no servidor, reconecta cada aba quando você volta, cola arquivos direto no prompt remoto e espelha portas com uma tecla. Um só binário é o cliente e o agente que ele instala por você.'
	},
	install: {
		heading: 'Instalar',
		targets: 'macOS arm64 · Linux x86_64',
		tabs: { macos: 'macOS', linux: 'Linux', source: 'Código' },
		notes: {
			macos:
				'O cliente macOS leva um agente Linux estático e o instala sozinho nos seus servidores.',
			linux:
				'Binário estático: roda em qualquer distribuição com OpenSSH. Os hosts vêm do ~/.ssh/config.',
			source:
				'Precisa de Rust. Para levar o agente Linux dentro do build macOS, use scripts/package-macos.sh (Zig).'
		},
		copy: 'Copiar',
		copied: 'Copiado',
		failed: 'Não copiou'
	},
	requirements: {
		client: 'Cliente',
		server: 'Servidor',
		clientItems: ['macOS arm64', 'Linux x86_64', 'OpenSSH'],
		serverItems: ['Linux x86_64', 'Login SSH', 'Sem root'],
		builtWith: 'Feito com'
	},
	sections,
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
		},
		rights: 'Código aberto sob a licença MIT.'
	}
} satisfies Dictionary;
