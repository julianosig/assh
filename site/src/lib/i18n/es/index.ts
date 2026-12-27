import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const es: Dictionary = {
	htmlLang: 'es',
	ogLocale: 'es_ES',
	languageName: 'Español',
	meta: {
		title: 'ASSH: el workspace SSH que faltaba',
		description:
			'Construido sobre tu SSH, no en su lugar: sesiones que sobreviven a los cortes, archivos pegados directo en el servidor y puertos con una tecla. Las mismas claves, el mismo ~/.ssh/config. Sin root en los servidores.'
	},
	nav: {
		skip: 'Saltar al contenido',
		home: 'Inicio de ASSH',
		primary: 'Principal',
		features: 'Funciones',
		install: 'Instalar',
		docs: 'Docs',
		language: 'Idioma'
	},
	hero: {
		before: 'El',
		accent: 'workspace SSH',
		lead: 'que faltaba:',
		words: ['seguro.', 'persistente.', 'poscuántico.', 'open source.', 'gratis.'],
		summary:
			'Construido sobre tu SSH, no en su lugar. Las mismas claves, el mismo ~/.ssh/config. Y además: sesiones que sobreviven, archivos que pegas y puertos con una tecla.',
		badges: [
			{ icon: 'license', strong: 'Código abierto', rest: 'MIT' },
			{ icon: 'terminal', strong: 'Tu OpenSSH', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: 'Sin root', rest: 'en los servidores' }
		]
	},
	install: {
		heading: 'Instalar',
		caption: 'macOS (Apple Silicon) y Linux x86_64 · se instala en ~/.local/bin, sin sudo',
		source: 'Código en GitHub',
		copy: 'Copiar',
		copied: 'Copiado',
		failed: 'No se pudo copiar'
	},
	features,
	footer: {
		product: 'Producto',
		developers: 'Desarrolladores',
		project: 'Proyecto',
		language: 'Idioma',
		labels: {
			features: 'Funciones',
			install: 'Instalar',
			docs: 'Documentación',
			releases: 'Versiones',
			changelog: 'Cambios',
			repo: 'GitHub',
			license: 'Licencia MIT',
			issues: 'Incidencias'
		}
	}
};
