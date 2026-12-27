import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Brazilian Portuguese. */
export const features: Dictionary['features'] = {
	eyebrow: 'SSH + ASSH',
	title: 'Fique com o SSH. Ganhe o que ele nunca teve.',
	pause: 'Pausar',
	play: 'Continuar',
	rows: [
		{
			name: 'Sessões e servidores',
			items: [
				{
					motif: 'cycle',
					title: 'Sessões que sobrevivem',
					text: 'O SSH cai junto com o Wi-Fi. O ASSH mantém o shell rodando e traz a aba de volta.'
				},
				{
					motif: 'install',
					title: 'Nada para configurar',
					text: 'Ele se instala no servidor pelo SSH. Sem tmux, sem root.'
				},
				{
					motif: 'tabs',
					title: 'Todos os servidores em abas',
					text: 'Uma janela, abas numeradas: Ctrl+B e o número.'
				},
				{
					motif: 'gauge',
					title: 'Carga do servidor ao vivo',
					text: 'CPU, memória e disco de servidores Linux, ao vivo no rodapé.'
				},
				{
					motif: 'language',
					title: 'Português e inglês',
					text: 'Aperte l para trocar; a escolha fica salva.'
				}
			]
		},
		{
			name: 'Arquivos e portas',
			items: [
				{
					motif: 'upload',
					title: 'Cole arquivos',
					text: 'Copie um arquivo e aperte Ctrl+B p: ele chega no servidor com o caminho digitado.'
				},
				{
					motif: 'image',
					title: 'Cole capturas de tela',
					text: 'Imagens da área de transferência sobem como PNG.'
				},
				{
					motif: 'progress',
					title: 'Veja chegando',
					text: 'Uma barra mostra quanto o servidor já recebeu.'
				},
				{
					motif: 'folder',
					title: 'Navegue e baixe',
					text: 'Ctrl+B g percorre as pastas do servidor e salva o arquivo.'
				},
				{
					motif: 'port',
					title: 'Portas com uma tecla',
					text: 'Aperte t e digite a porta; se estiver ocupada, ele usa a próxima.'
				},
				{
					motif: 'terminal',
					title: 'Seu terminal, intacto',
					text: 'Cores, mouse, links e imagens passam direto.'
				}
			]
		},
		{
			name: 'Seguro por padrão',
			items: [
				{
					motif: 'vault',
					title: 'Cofre cifrado',
					text: 'Abas e segredos selados com XChaCha20-Poly1305 e Argon2id.'
				},
				{
					motif: 'shield',
					title: 'Pós-quântico',
					text: 'Troca de chaves do OpenSSH 9+ e um cofre só com chaves simétricas.'
				},
				{
					motif: 'lock',
					title: 'Bloqueia sozinho',
					text: 'Após cinco minutos parado. As sessões seguem rodando.'
				},
				{
					motif: 'cloud',
					title: 'Backups cifrados',
					text: 'Selados na sua máquina antes do Cloudflare R2.'
				},
				{
					motif: 'socket',
					title: 'Nenhuma porta aberta',
					text: 'O agente escuta só num socket privado, como o seu usuário.'
				}
			]
		}
	]
};
