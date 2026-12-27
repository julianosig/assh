import type { FeatureSection } from '../types.ts';

export const sections: FeatureSection[] = [
	{
		id: 'servers',
		eyebrow: 'Nos seus servidores',
		title: 'Nada para instalar à mão',
		lead: 'Um agente pequeno na sua pasta pessoal guarda os shells. Sem root, sem gerenciador de serviços, sem porta aberta.',
		cards: [
			{
				motif: 'terminal',
				title: 'Shells que ficam',
				text: 'Desconecte, feche o notebook, saia do assh: o shell continua rodando e a aba volta pelo nome.'
			},
			{
				motif: 'install',
				title: 'Instala sozinho',
				text: 'Na primeira conexão ele envia um agente estático para ~/.local/bin por SSH. Sem sudo.'
			},
			{
				motif: 'cycle',
				title: 'Atualiza sozinho',
				text: 'Quando o agente é da mesma versão mas de outro build, confere pelo SHA-256 e troca de forma atômica.'
			},
			{
				motif: 'socket',
				title: 'Nenhuma porta aberta',
				text: 'O agente fala por um socket Unix privado, com modo 0600, e nunca escuta em TCP.'
			},
			{
				motif: 'image',
				title: 'Replay na volta',
				text: 'Até 16 MiB de saída por sessão são repetidos quando você volta, gráficos incluídos.'
			},
			{
				motif: 'gauge',
				title: 'Carga ao vivo',
				text: 'CPU, memória e disco do servidor no rodapé, atualizados a cada dois segundos.'
			}
		]
	},
	{
		id: 'keyboard',
		eyebrow: 'No seu teclado',
		title: 'Ctrl+B e uma tecla',
		lead: 'Tudo o que você faz sempre está a um atalho, e o rodapé só mostra as teclas que funcionam agora.',
		cards: [
			{
				motif: 'tabs',
				title: 'Abas como no navegador',
				text: 'Todas as abas numa faixa no topo. Ctrl+B e um número de 0 a 99 vão direto para ela.'
			},
			{
				motif: 'upload',
				title: 'Cole arquivos e imagens',
				text: 'Ctrl+B p envia o que você copiou e digita o caminho remoto, já escapado, no shell.'
			},
			{
				motif: 'progress',
				title: 'Envio com progresso',
				text: 'Arquivos grandes mostram uma caixa de progresso e usam uma conexão SSH compartilhada.'
			},
			{
				motif: 'folder',
				title: 'Navegue e baixe',
				text: 'Ctrl+B g abre as pastas do servidor onde você está trabalhando. Enter salva o arquivo.'
			},
			{
				motif: 'port',
				title: 'Espelhe uma porta',
				text: 'Aperte t e digite a porta. Se ela estiver ocupada no seu computador, vai a próxima livre.'
			},
			{
				motif: 'language',
				title: 'Português e English',
				text: 'Aperte l no painel para trocar de idioma. Mensagens e ajuda acompanham.'
			}
		]
	},
	{
		id: 'security',
		eyebrow: 'Seguro por padrão',
		title: 'Selado antes de salvar',
		lead: 'Abas, espelhos e credenciais ficam cifrados no disco e nos seus backups.',
		cards: [
			{
				motif: 'vault',
				title: 'Cofre selado',
				text: 'XChaCha20-Poly1305 com uma chave que o Argon2id deriva da sua senha, 128 MiB por tentativa.'
			},
			{
				motif: 'lock',
				title: 'Bloqueia sozinho',
				text: 'Depois de cinco minutos parado a tela bloqueia. Túneis e sessões seguem rodando.'
			},
			{
				motif: 'cloud',
				title: 'Backups cifrados',
				text: 'Config, SSH config e chaves são selados na sua máquina antes de chegar ao Cloudflare R2.'
			},
			{
				motif: 'shield',
				title: 'Pós-quântico primeiro',
				text: 'Os backups oferecem primeiro a troca híbrida X25519MLKEM768 e caem para o TLS 1.3 clássico.'
			},
			{
				motif: 'cycle',
				title: 'Desfaça uma remoção',
				text: 'Cada remoção guarda o estado anterior. assh recover NÚMERO devolve as abas e espelhos que faltam.'
			},
			{
				motif: 'socket',
				title: 'Segredos em silêncio',
				text: 'Senhas nunca vão para argumentos, variáveis de ambiente, logs ou mensagens de erro.'
			}
		]
	}
];
