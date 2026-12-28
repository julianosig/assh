import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Spanish: each one a pain it removes. */
export const features: Dictionary['features'] = {
	eyebrow: 'Qué resuelve',
	title: 'Quédate con SSH. Suma lo que nunca tuvo.',
	pause: 'Pausar',
	play: 'Reproducir',
	rows: [
		{
			name: 'Cuando se cae la conexión',
			items: [
				{
					motif: 'cycle',
					title: 'Se cae el Wi-Fi. El trabajo sigue.',
					text: 'Shells y agentes siguen en marcha en el servidor. La pestaña vuelve donde estaba.'
				},
				{
					motif: 'tabs',
					title: 'Una pestaña por agente',
					text: 'Todos los servidores y agentes en una sola ventana. Ctrl+B y un número.'
				},
				{
					motif: 'gauge',
					title: 'Mira qué consume el servidor',
					text: 'CPU, memoria y disco en vivo en la barra inferior.'
				},
				{
					motif: 'install',
					title: 'Nada que configurar',
					text: 'Sin tmux, sin root. ASSH se instala solo por SSH.'
				},
				{
					motif: 'terminal',
					title: 'Tu terminal, intacta',
					text: 'Colores, ratón, enlaces e imágenes pasan tal cual.'
				}
			]
		},
		{
			name: 'Archivos y puertos',
			items: [
				{
					motif: 'image',
					title: 'Enséñale una captura a tu agente',
					text: 'Cópiala y pulsa Ctrl+B p. La ruta aparece en el prompt.'
				},
				{
					motif: 'upload',
					title: 'Pega archivos, olvídate de scp',
					text: 'Los archivos copiados van al servidor, con la ruta ya escrita.'
				},
				{
					motif: 'folder',
					title: 'Recupera tus archivos',
					text: 'Ctrl+B g: explora el servidor y descarga.'
				},
				{
					motif: 'port',
					title: 'Abre lo que lanzó tu agente',
					text: 'Pulsa Ctrl+B t y escribe el puerto: se abre en tu equipo.'
				}
			]
		},
		{
			name: 'Seguro por defecto',
			items: [
				{
					motif: 'vault',
					title: 'Bóveda cifrada',
					text: 'Pestañas y secretos sellados con tu contraseña.'
				},
				{
					motif: 'shield',
					title: 'Poscuántico',
					text: 'La bóveda y las copias usan cifrado resistente a la computación cuántica.'
				},
				{
					motif: 'lock',
					title: 'Se bloquea cuando te vas',
					text: 'Tras cinco minutos de inactividad. Tus agentes siguen en marcha.'
				},
				{
					motif: 'cloud',
					title: 'Portátil perdido, nada perdido',
					text: 'Copias cifradas de claves y pestañas en tu bucket R2.'
				},
				{
					motif: 'socket',
					title: 'Sin puertos abiertos',
					text: 'Se ejecuta como tu usuario, en un socket privado.'
				}
			]
		}
	]
};
