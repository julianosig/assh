import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Spanish. */
export const features: Dictionary['features'] = {
	eyebrow: 'SSH + ASSH',
	title: 'Quédate con SSH. Suma lo que nunca tuvo.',
	pause: 'Pausar',
	play: 'Reproducir',
	rows: [
		{
			name: 'Sesiones y servidores',
			items: [
				{
					motif: 'cycle',
					title: 'Sesiones que sobreviven',
					text: 'SSH se cae con el Wi-Fi. ASSH mantiene la shell en marcha y te devuelve la pestaña.'
				},
				{
					motif: 'install',
					title: 'Nada que configurar',
					text: 'Se instala solo en el servidor por SSH. Sin tmux, sin root.'
				},
				{
					motif: 'tabs',
					title: 'Todos tus servidores en pestañas',
					text: 'Una ventana, pestañas numeradas: Ctrl+B y un número.'
				},
				{
					motif: 'gauge',
					title: 'Carga del servidor en vivo',
					text: 'CPU, memoria y disco de servidores Linux, en vivo en la barra inferior.'
				},
				{
					motif: 'language',
					title: 'Inglés y portugués',
					text: 'Pulsa l para cambiar; la elección se guarda.'
				}
			]
		},
		{
			name: 'Archivos y puertos',
			items: [
				{
					motif: 'upload',
					title: 'Pega archivos',
					text: 'Copia un archivo y pulsa Ctrl+B p: llega al servidor con la ruta ya escrita.'
				},
				{
					motif: 'image',
					title: 'Pega capturas',
					text: 'Las imágenes del portapapeles suben como PNG.'
				},
				{
					motif: 'progress',
					title: 'Míralo llegar',
					text: 'Una barra muestra cuánto ha recibido el servidor.'
				},
				{
					motif: 'folder',
					title: 'Explora y descarga',
					text: 'Ctrl+B g recorre las carpetas del servidor y guarda el archivo.'
				},
				{
					motif: 'port',
					title: 'Puertos con una tecla',
					text: 'Pulsa t y escribe el puerto; si está ocupado, pasa al siguiente.'
				},
				{
					motif: 'terminal',
					title: 'Tu terminal, intacta',
					text: 'Colores, ratón, enlaces e imágenes pasan tal cual.'
				}
			]
		},
		{
			name: 'Seguro por defecto',
			items: [
				{
					motif: 'vault',
					title: 'Bóveda cifrada',
					text: 'Pestañas y secretos sellados con XChaCha20-Poly1305 y Argon2id.'
				},
				{
					motif: 'shield',
					title: 'Poscuántico',
					text: 'Intercambio de claves de OpenSSH 9+ y una bóveda solo con claves simétricas.'
				},
				{
					motif: 'lock',
					title: 'Se bloquea solo',
					text: 'Tras cinco minutos de inactividad. Las sesiones siguen en marcha.'
				},
				{
					motif: 'cloud',
					title: 'Copias cifradas',
					text: 'Selladas en tu equipo antes de llegar a Cloudflare R2.'
				},
				{
					motif: 'socket',
					title: 'Sin puertos abiertos',
					text: 'El agente escucha en un socket privado, como tu usuario.'
				}
			]
		}
	]
};
