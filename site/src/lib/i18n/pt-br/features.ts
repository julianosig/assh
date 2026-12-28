import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Brazilian Portuguese: each one a pain it removes. */
export const features: Dictionary['features'] = {
	eyebrow: 'O que resolve',
	title: 'Fique com o SSH. Ganhe o que ele nunca teve.',
	pause: 'Pausar',
	play: 'Continuar',
	rows: [
		{
			name: 'Quando a conexão cai',
			items: [
				{
					motif: 'cycle',
					title: 'O Wi-Fi caiu. O trabalho segue.',
					text: 'Terminais e agentes continuam rodando no servidor. A aba volta onde estava.'
				},
				{
					motif: 'tabs',
					title: 'Uma aba por agente',
					text: 'Todos os servidores e agentes numa janela só. Ctrl+B e um número.'
				},
				{
					motif: 'gauge',
					title: 'Veja o que pesa no servidor',
					text: 'CPU, memória e disco ao vivo no rodapé.'
				},
				{
					motif: 'install',
					title: 'Nada para configurar',
					text: 'Sem tmux, sem root. O ASSH se instala sozinho pelo SSH.'
				},
				{
					motif: 'terminal',
					title: 'Seu terminal, intacto',
					text: 'Cores, mouse, links e imagens passam direto.'
				}
			]
		},
		{
			name: 'Arquivos e portas',
			items: [
				{
					motif: 'image',
					title: 'Mostre um print ao agente',
					text: 'Copie, aperte Ctrl+B p. O caminho cai no prompt.'
				},
				{
					motif: 'upload',
					title: 'Cole arquivos, esqueça o scp',
					text: 'Arquivos copiados vão para o servidor, com o caminho já digitado.'
				},
				{
					motif: 'folder',
					title: 'Traga arquivos de volta',
					text: 'Ctrl+B g: navegue no servidor e baixe.'
				},
				{
					motif: 'port',
					title: 'Abra o que o agente subiu',
					text: 'Aperte Ctrl+B t e a porta: ela abre no seu computador.'
				}
			]
		},
		{
			name: 'Seguro por padrão',
			items: [
				{
					motif: 'vault',
					title: 'Cofre criptografado',
					text: 'Abas e segredos lacrados com a sua senha.'
				},
				{
					motif: 'shield',
					title: 'Pós-quântico',
					text: 'Cofre e backups com criptografia resistente a computadores quânticos.'
				},
				{
					motif: 'lock',
					title: 'Tranca quando você sai',
					text: 'Depois de cinco minutos parado. Seus agentes continuam rodando.'
				},
				{
					motif: 'cloud',
					title: 'Perdeu o notebook, nada perdido',
					text: 'Backups criptografados de chaves e abas no seu bucket R2.'
				},
				{
					motif: 'socket',
					title: 'Nenhuma porta aberta',
					text: 'Roda como o seu usuário, num socket privado.'
				}
			]
		}
	]
};
