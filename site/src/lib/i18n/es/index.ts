import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const es: Dictionary = {
	htmlLang: 'es',
	ogLocale: 'es_ES',
	languageName: 'Español',
	meta: {
		title: 'ASSH: el workspace SSH que faltaba para ti y tus agentes',
		description:
			'Tus shells y agentes siguen en marcha cuando se cae la conexión. Una pestaña por servidor, capturas pegadas en el servidor, puertos abiertos con una tecla. Construido sobre tu SSH. Sin root en los servidores.'
	},
	nav: {
		skip: 'Saltar al contenido',
		home: 'Inicio de ASSH',
		language: 'Idioma'
	},
	hero: {
		title: 'El workspace SSH que faltaba',
		lead: 'para ',
		emphasis: 'ti y tus agentes.',
		summary:
			'tmux mantiene vivo un shell en un servidor. ASSH mantiene cada sesión en cada servidor, se reconecta solo, pone tus capturas en el prompt de tu agente y abre sus puertos en tu equipo. Nada que instalar en el servidor.',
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
