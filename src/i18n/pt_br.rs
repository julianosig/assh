use super::Lang;
use super::catalog::{
    Access, Backup, Cli, Keys, Lock, Messages, OsMessages, Shortcuts, Status, Term, Text, Ui,
};

pub static TEXT: Text = Text {
    lang: Lang::PtBr,
    name: "Português (Brasil)",
    keys: Keys {
        space: "Espaço",
        select: "selecionar",
        columns: "colunas",
        open_ssh: "abrir SSH",
        mirror_port: "espelhar porta",
        reload: "recarregar",
        on_pause: "ligar/pausar",
        remove: "remover",
        open: "abrir",
        next: "próxima",
        reconnect: "reconectar",
        quit: "sair",
        unlock: "desbloquear",
        backup: "backup",
        cancel: "cancelar",
        dashboard: "painel",
        new_session: "nova sessão",
        retry: "tentar de novo",
        open_tab: "abrir aba",
        choose_tab: "primeira/última aba",
        tunnel: "túnel",
        tabs: "abas",
        on_off: "liga",
        language: "idioma",
    },
    ui: Ui {
        hosts_title: "HOSTS",
        servers_title: "SERVIDORES",
        tunnels_title: "TÚNEIS",
        sessions_title: "SESSÕES",
        listening: "ouvindo",
        no_alias: "Nenhum alias encontrado.",
        check_ssh_config: "Confira ~/.ssh/config",
        mirror_a_port: "Espelhe uma porta",
        mirror_how: "Selecione um host e pressione t.",
        mirror_restored: "Seus túneis voltam ao reabrir.",
        paused: "pausado",
        sessions_empty: "Nenhuma aba ainda: Enter num servidor abre uma.",
        badge_failed: "falha",
        prefix_title: "PREFIXO",
        opening_title: "ABRINDO",
        failed_tab_title: "NÃO ABERTA",
        prefix_notice: "Esc cancela o prefixo",
        idle_notice: "Estado salvo automaticamente · Ctrl+B dentro do SSH abre os comandos locais",
        compact_title: "WORKSPACE COMPACTO",
        no_hosts: "sem hosts",
        tunnel_label: "Túnel",
        counts: |tunnels, sessions| format!("{tunnels} túneis · {sessions} sessões"),
        enlarge: "Amplie para 60×20 para ver os painéis.",
        mirror_port_title: "ESPELHAR PORTA",
        port_example: "ex.: 5432",
        port_on_server: "Porta no servidor:",
        port_rule: "Depois você escolhe a porta neste computador.",
        port_saved: "Salvo automaticamente para a próxima abertura.",
        port_local: "Porta neste computador:",
        port_local_rule: "Se estiver ocupada, usa a próxima livre acima dela.",
        port_continue: "continuar",
        open_and_save: "abrir e salvar",
        tunnels_note: "Túneis são mantidos enquanto este processo estiver aberto.",
        workspace_word: "workspace",
        shells_title: "SESSÕES ABERTAS",
        shells_looking: |host: &str| format!("Procurando sessões abertas em {host}…"),
        shells_updating: |host: &str| format!("Atualizando o ASSH em {host}…"),
        shells_updating_note: "O servidor recebe esta versão uma vez; depois as sessões aparecem.",
        shells_failed: "Não deu para perguntar ao servidor quais sessões estão abertas lá:",
        shells_new: "Nova sessão",
        shells_note: "Entre numa e vocês dois veem e digitam no mesmo terminal.",
        shells_age: |minutes: Option<u64>| match minutes {
            None => "antes".into(),
            Some(0) => "agora".into(),
            Some(m) if m < 60 => format!("há {m}min"),
            Some(m) if m < 24 * 60 => format!("há {}h", m / 60),
            Some(m) => format!("há {}d", m / (24 * 60)),
        },
        shells_unnamed: "sem nome",
        sessions_more: |count| format!("+{count} outras"),
        shells_ended: |count| {
            if count == 1 {
                "Shell remoto encerrado. Aba removida da lista de retomada.".into()
            } else {
                format!("{count} shells remotos encerrados. Abas removidas da lista de retomada.")
            }
        },
        mirror_saved: "Espelhamento salvo. A porta ativa aparece na lista e será restaurada ao reabrir.",
        tab_removed: "Aba removida do histórico; a sessão remota foi preservada.",
        port_invalid: "Informe uma porta entre 1 e 65535.",
        ssh_input: |error: &str| format!("Entrada SSH: {error}"),
        aliases_reloaded: "Aliases SSH recarregados.",
        resume_failed_tab: |tab, code, detail: &str| {
            format!("Falha ao retomar a aba {tab} (código {code}): {detail}")
        },
        language_changed: |name: &str| format!("Idioma: {name}. Salvo para a próxima abertura."),
        language_not_saved: |error: &str| {
            format!("O idioma mudou, mas não foi possível salvá-lo: {error}")
        },
        layout_not_saved: |error: &str| {
            format!("O layout mudou, mas não foi possível salvá-lo: {error}")
        },
        last_not_saved: |error: &str| {
            format!("Não foi possível lembrar esta aba como a última: {error}")
        },
        tab_number: |digits: &str| {
            format!("Aba {digits}▏ · abre em instantes, ou Enter · Esc cancela")
        },
        no_such_tab: |digits: &str| format!("Não existe a aba {digits}"),
        tabs_changed: "As abas mudaram enquanto você digitava; digite o número de novo",
    },
    status: Status {
        waiting: "aguardando",
        paused: "pausado",
        connecting: "conectando",
        authenticated: "SSH autenticado",
        listening_on: |port| format!("ativo em 127.0.0.1:{port}"),
        retry_in: |seconds| format!("reconecta em {seconds}s"),
        port_unavailable: "porta local indisponível",
        spawn_failed: "falha ao iniciar ssh",
        ssh_exited: |status: &str| format!("ssh terminou: {status}"),
        ports_unavailable: |detail: &str| {
            format!("Não foi possível abrir as portas locais ({detail})")
        },
        checking: "verificando sessão no servidor… · Esc cancela",
        ended_on_server: "encerrada no servidor",
        running: "SSH em execução",
        session_retry_in: |seconds| {
            format!("reconecta em {seconds}s · Ctrl+B, r para tentar agora")
        },
        saved: "aba salva · o número para retomar",
        saved_connected: "aba salva · conexão SSH preservada",
        restore_paused: "restauração pausada · r para conectar",
        check_failed: |error: &str| format!("Falha ao verificar: {error}"),
        resume_failed: |code, detail: &str| match code {
            Some(code) => format!("Falha ao retomar (código {code}): {detail}"),
            None => format!("Falha ao retomar: {detail}"),
        },
    },
    term: Term {
        metrics_cpu: "CPU",
        metrics_memory: "RAM",
        metrics_disk: "DISCO",
        prefix_hint: "Ctrl+B → atalhos",
        prefix_active: "PREFIXO ATIVO",
        pick_hint: "Enter abre · Esc cancela",
        shortcuts: Shortcuts {
            title: "Atalhos",
            dashboard: "Voltar ao painel",
            pick: "Escolher uma aba, Enter abre",
            open: "Ir para uma aba pelo número",
            rename: "Renomear esta aba",
            header: "Mostrar ou esconder as abas no topo",
            footer: "Mostrar ou esconder a barra de baixo",
            paste: "Colar arquivos, imagens ou texto copiados",
            download: "Baixar um arquivo do servidor",
            tunnel: "Abrir uma porta do servidor neste computador",
            select: "Selecionar e copiar texto",
            reconnect: "Conectar de novo",
            quit: "Sair (as sessões continuam)",
            prefix: "Enviar Ctrl+B ao servidor",
            close: "Fechar",
        },
        active: "SSH ativo",
        resumed: "SSH ativo · sessão retomada",
        reconnecting: "reconectando…",
        reconnecting_retry: "reconectando… r tenta agora",
        failure: |error: &str| format!("falha: {error}"),
        clipboard_sent: "clipboard enviado",
        file_saved: |path: &str, copied: bool| {
            if copied {
                format!("salvo em {path} · copiado ao clipboard")
            } else {
                format!("salvo em {path}")
            }
        },
        transfer_busy: "outra transferência em andamento",
        screen_busy: "a tela está sendo desenhada; tente de novo",
        transfer_error: |error: &str| format!("erro na transferência: {error}"),
        transferring_clipboard: "transferindo clipboard… · atalhos disponíveis",
        upload_box_title: |name: &str| format!("Enviando {name}"),
        upload_box_amount: |done: &str, total: &str| format!("{done} de {total}"),
        downloading: "baixando arquivo… · atalhos disponíveis",
        uploading: "enviando arquivos… · atalhos disponíveis",
        name_saved: "nome salvo",
        rename_error: |error: &str| format!("erro ao renomear: {error}"),
        unknown_shortcut: "Atalho desconhecido. Veja as teclas abaixo.",
        paste_too_large: "Colagem grande demais para enviar: foi descartada.",
        tab_name_prompt: |current: &str| format!("Nome da aba (atual: {current}): "),
        tab_number: |digits: &str| {
            format!("Aba {digits}▏ · abre em instantes, ou Enter · Esc cancela")
        },
        no_such_tab: |digits: &str| format!("Não existe a aba {digits}"),
        browse_input: "Caminho ou filtro: ",
        browse_hints: "↑↓ mover · Enter abrir ou baixar · ← voltar · Esc fechar",
        browse_loading: "carregando…",
        browse_empty: "pasta vazia",
        browse_no_match: "nada corresponde · Enter tenta como caminho",
        browse_truncated: |count: usize| format!("mostrando as primeiras {count} entradas"),
        browse_missing: "não encontrado",
        browse_denied: "permissão negada",
        browse_unsupported: "não é arquivo nem pasta",
        browse_failed: "não foi possível ler",
        browse_unavailable: "as pastas deste servidor não podem ser listadas · digite um caminho e Enter",
        gate_password_title: "Senha do sudo",
        gate_password_text: |user: &str, login: &str| {
            format!(
                "Esta aba roda como {user}. Para mostrar e baixar os arquivos de {user}, o assh usa o sudo de {login}, o usuário do login SSH."
            )
        },
        gate_password_field: "Senha do sudo:",
        gate_password_wrong: "Senha incorreta, tente de novo.",
        gate_password_hint: |login: &str| {
            format!("Enter confirma · Esc mostra os arquivos de {login}")
        },
        gate_denied_title: "Sem permissão",
        gate_denied_text: |user: &str, login: &str| {
            format!(
                "Esta aba roda como {user}, mas {login}, o usuário do login SSH, só vira {user} como root ou com sudo, e não tem nenhum dos dois. A lista mostra o que {login} consegue ler."
            )
        },
        gate_denied_hint: "Enter OK",
        outdated_title: "Atualize o assh",
        outdated_text: |host: &str, theirs: &str, ours: &str| {
            format!(
                "{host} tem o assh {theirs}, mais novo que o {ours} deste computador. O assh parou nesse servidor, para que ele nunca volte a uma versão antiga. Atualize este computador e abra a aba de novo:"
            )
        },
        outdated_hint: "Enter OK",
        selection: "SELEÇÃO · arraste e copie no terminal · Esc volta ao vivo",
        history: |lines| {
            format!("HISTÓRICO · {lines} linhas acima · Esc ao vivo · Ctrl+B,m selecionar")
        },
    },
    msg: Messages {
        frame_too_large: "Frame excede 1 MiB",
        session_name_invalid: "Nome de sessão inválido",
        protocol_invalid: "Protocolo inválido",
        name_invalid: "Nome inválido",
        input_frame_invalid: "Frame de entrada inválido",
        agent_running: "Agente já está rodando",
        timing_not_positive: "Keep-alive, timeout, limite de reconexão e tempo de bloqueio automático devem ser maiores que zero",
        too_many_includes: "Mais de 256 arquivos Include SSH",
        mirror_invalid: "Espelhamento de porta inválido",
        no_last_tab: "Nenhuma aba salva foi usada ainda; informe um host",
        name_control_chars: "Nome não pode conter caracteres de controle",
        name_length: "Nome deve ter 1 a 80 caracteres, sem controles",
        saved_session_invalid: "Sessão salva inválida",
        state_dir_in_use: "Já existe um assh usando este diretório de estado",
        history_invalid: "Histórico inválido; o arquivo foi preservado",
        tunnel_history_invalid: "Histórico de túneis inválido; arquivo preservado",
        tunnel_duplicate: "Túnel duplicado no histórico",
        agent_response_invalid: "Resposta inválida do agente remoto",
        ssh_no_stdout: "SSH sem stdout",
        ssh_output_too_long: "O servidor enviou mais do que este cliente lê",
        ssh_no_stderr: "SSH sem stderr",
        ssh_no_stdin: "SSH sem stdin",
        remote_version_mismatch: "Binário remoto existente não corresponde à versão deste cliente; use deploy explicitamente para atualizar",
        server_no_os: "Servidor não informou seu sistema",
        server_no_arch: "Servidor não informou sua arquitetura",
        exe_dir_unavailable: "Diretório do executável indisponível",
        remote_version_newer: "O servidor tem um ASSH mais novo que este computador; atualize este: curl -fsSL https://assh.space/install.sh | sh",
        remote_version_unexpected: "Versão remota inesperada após instalação",
        host_invalid: "Host inválido",
        deploy_failed: "Deploy falhou: confirme o SO/arquitetura do binário e as permissões do usuário",
        deploy_older: "O servidor tem um assh mais novo que este binário: o deploy nunca o leva de volta a uma versão antiga",
        home_unavailable: "HOME indisponível",
        file_name_invalid: "Nome de arquivo inválido",
        regular_files_only: "Somente arquivos regulares",
        upload_response_invalid: "Resposta de upload inválida",
        upload_incomplete: "O envio não chegou inteiro",
        upload_changed: "O arquivo mudou durante o envio",
        upload_not_started: "O servidor não começou a receber o envio",
        browse_request_invalid: "Pedido inválido ao navegador de arquivos",
        browse_reply_invalid: "Resposta inválida do navegador de arquivos do servidor",
        download_failed: "Download falhou",
        remote_check_interrupted: "Verificação remota interrompida",
        terminal_keys_failed: "Não foi possível ler as teclas digitadas no terminal",
        ssh_input_closed: "Entrada SSH encerrada",
        deploy_done: "Binário instalado no usuário remoto, sem sudo.",
        runtime_not_private: |a: &str| {
            format!("Runtime precisa ser um diretório privado do usuário: {a}")
        },
        agent_not_started: |a: &str| format!("Agente não iniciou; consulte {a}"),
        config_invalid: |a: &str| format!("Configuração inválida: {a}"),
        ssh_config_missing: |a: &str| format!("Arquivo SSH não encontrado: {a}"),
        tunnel_invalid: |a: &str| format!("Túnel inválido ou nome duplicado: {a}"),
        ssh_include: |a: &str| format!("Include SSH: {a}"),
        ssh_line_invalid: |a: &str| format!("Linha SSH inválida em {a}"),
        sessions_query_failed: |a: &str| format!("Consulta das sessões remotas falhou: {a}"),
        remote_check_failed: |a: &str| format!("Verificação remota falhou: {a}"),
        no_bundled_agent: |a: &str, b: &str| {
            format!("Sem agente incluído para {a}/{b}; forneça um binário compatível via deploy")
        },
        client_without_agent: |a: &str, b: &str, c: &str| {
            format!(
                "Cliente sem agente incluído para {a}/{b}. Use o binário distribuído ou coloque {c} ao lado do executável"
            )
        },
        agent_update_directory: "O destino do agente no servidor é um diretório",
        agent_update_damaged: "O agente enviado ao servidor chegou danificado",
        agent_update_broken: "O agente enviado ao servidor não executa lá",
        agent_update_raced: "Outro computador atualizou o agente no servidor enquanto isso; conecte de novo",
        auto_install_failed: |a: &str| format!("Instalação automática falhou: {a}"),
        select_regular_file: |a: &str| format!("Selecione um arquivo regular: {a}"),
        upload_failed: |a: &str| format!("Upload falhou: {a}"),
        upload_stalled: |seconds: u64| format!("O envio parou: nada chegou em {seconds} s"),
        upload_agent_outdated: |host: &str| {
            format!(
                "Agente desatualizado no servidor: atualize com `assh deploy {host} --binary ARQUIVO`"
            )
        },
        vault_damaged: "O arquivo do cofre está danificado ou não é um cofre do assh; ele foi mantido como está",
        vault_locked: "O estado salvo está bloqueado",
        vault_too_large: "O estado salvo ficaria maior do que o assh consegue ler de volta; nada foi alterado",
        not_durable: "A alteração foi salva, mas não foi possível torná-la durável: uma queda de energia agora poderia desfazê-la",
        vault_seal_failed: "A criptografia falhou",
        vault_kdf_out_of_range: "O cofre pede parâmetros de derivação de senha fora da faixa aceita",
        vault_kdf_failed: "Não foi possível derivar a chave a partir da senha",
        random_unavailable: "O gerador de números aleatórios do sistema está indisponível",
        state_file_unreadable: |a: &str| format!("Não é um arquivo regular legível: {a}"),
        history_not_private: |a: &str| {
            format!("Não é um diretório privado deste usuário, nada foi mexido: {a}")
        },
        history_not_found: |n| {
            format!("Não há estado anterior número {n}; rode assh recover para ver a lista")
        },
    },
    access: Access {
        intro: |min| {
            format!(
                "O assh agora pede uma senha a cada abertura e mantém abas e túneis salvos criptografados com ela.\nEscolha uma com pelo menos {min} caracteres. Ela não pode ser recuperada: se for esquecida, o que ela protege é perdido."
            )
        },
        password: "Senha: ",
        new_password: "Nova senha: ",
        repeat_password: "Repita a senha: ",
        wrong: "Senha incorreta",
        mismatch: "As senhas não coincidem",
        too_short: |min| format!("Use pelo menos {min} caracteres"),
        too_long: "A senha é longa demais",
        repeated: "A senha não pode ser um único caractere repetido",
        unprintable: "A senha não pode conter tabulações nem outros caracteres de controle",
        required: "É preciso uma senha: rode o assh em um terminal, ou envie a senha como primeira linha da entrada padrão",
        cancelled: "Cancelado",
        too_many_attempts: "Muitas senhas incorretas",
        changed: "Senha alterada",
    },
    lock: Lock {
        type_password: "Digite sua senha. Nada aparece enquanto você digita.",
        type_password_short: "Senha (oculta):",
        backup_title: "BACKUP",
        backup_reason: "O backup precisa da sua senha. Nada aparece enquanto você digita.",
        backup_short: "Senha do backup:",
        checking: "Verificando…",
        discarding_title: "DESCARTANDO COLAGEM",
        discarding_reason: "Uma colagem começada no bloqueio é descartada até o fim.",
        discarding_count: |size: &str| format!("{size} descartados"),
        discarding_wait: "As teclas voltam a funcionar quando a colagem terminar.",
    },
    backup: Backup {
        damaged: "O objeto de backup está danificado ou não é um backup do assh; ele foi deixado como está",
        compress_failed: "Não foi possível comprimir o backup",
        too_large: "O backup ficaria maior do que o assh consegue ler de volta; o que está no bucket foi deixado como está",
        endpoint_invalid: "Informe o ID da conta Cloudflare (32 dígitos hexadecimais) ou a URL https:// do endpoint, sem caminho",
        bucket_invalid: "Nome de bucket inválido",
        account_invalid: "Bucket, nome do objeto, chave de acesso, segredo e nome da instalação devem ser preenchidos, sem caracteres de controle",
        server_refused: |status| {
            format!(
                "O armazenamento recusou a requisição (HTTP {status}); confira o bucket e a chave de acesso"
            )
        },
        server_no_version: "O armazenamento enviou o objeto sem versão (ETag)",
        connection_failed: |a: &str| format!("Não foi possível alcançar o armazenamento: {a}"),
        missing: "O objeto de backup que esta instalação usava sumiu do bucket. Rode `assh backup sync --recreate` para começá-lo de novo",
        rolled_back: |found, seen| {
            format!(
                "O backup no bucket é a versão {found}, mais antiga que a versão {seen} que esta instalação já viu: uma cópia antiga foi colocada de volta. Rode `assh backup sync --accept-older` para continuar a partir dela"
            )
        },
        not_ours: "O objeto no bucket não abre com a chave de backup desta instalação: é outro backup, ou a chave foi trocada em outra instalação. Rode `assh backup setup` para entrar nele com uma senha que o abra",
        contended: "Outras instalações continuaram gravando no backup; tente de novo em instantes",
        not_configured: "Nenhum backup configurado. Rode `assh backup setup`",
        interrupted: "A operação foi interrompida",
        setup_intro: "O backup é selado nesta máquina e guardado como um único objeto em um bucket do Cloudflare R2. Crie um token de API do R2 com leitura e escrita nesse bucket.",
        ask_endpoint: "ID da conta Cloudflare (ou URL do endpoint): ",
        ask_bucket: "Bucket: ",
        ask_object: |default| format!("Nome do objeto [{default}]: "),
        ask_access_key: "ID da chave de acesso: ",
        ask_secret: "Chave de acesso secreta: ",
        ask_label: |default| format!("Nome desta instalação [{default}]: "),
        ask_existing_password: "Já existe um backup ali. Senha de uma instalação que o abre: ",
        enrolled_new: "Não havia backup ali: esta instalação o inicia.",
        enrolled_joined: "Entrou no backup existente: a senha desta instalação agora também o abre.",
        created: |files| format!("Backup criado com {files} arquivos"),
        pushed: |files| format!("Backup atualizado: {files} arquivos no snapshot desta instalação"),
        unchanged: "Backup já está em dia",
        skipped: |path, reason| format!("  não incluído: {path} ({reason})"),
        skipped_outside_home: "fora do diretório pessoal; liste-o em [backup] include para permitir",
        skipped_outside_ssh: "citado no ssh_config mas fora de ~/.ssh; liste-o em [backup] include para permitir",
        skipped_not_regular: "não é um arquivo regular",
        skipped_too_large: "maior que 1 MiB",
        skipped_limit: "o limite do snapshot foi atingido",
        skipped_unresolvable: "só o OpenSSH sabe para onde este IdentityFile aponta",
        skipped_unreadable: "ausente ou ilegível",
        status_place: |endpoint, bucket, object| format!("Backup: {bucket}/{object} em {endpoint}"),
        status_installation: |label| format!("Esta instalação: {label}"),
        status_tls_post_quantum: "Transporte: TLS 1.3, troca de chaves pós-quântica (X25519MLKEM768)",
        status_tls_classical: "Transporte: TLS 1.3, troca de chaves clássica (X25519); o handshake pós-quântico foi recusado",
        status_never: "Último backup: nunca",
        status_last_sync: |when| format!("Último backup: {when}"),
        status_absent: "O bucket ainda não tem objeto de backup",
        status_object: |bytes, generation, passwords| {
            format!("No bucket: {bytes} bytes, versão {generation}, {passwords} senhas cadastradas")
        },
        status_row: |label, snapshots, files, when| {
            format!(
                "  {label}: {snapshots} snapshots, o mais recente em {when} com {files} arquivos"
            )
        },
        rekeyed: "O backup tem uma chave nova. Só a senha desta instalação o abre; rode `assh backup setup` nas outras para entrarem de novo",
        password_changed_note: "O próximo backup troca também a senha desta instalação no backup. Se a senha antiga pode ser conhecida por outra pessoa, rode também `assh backup rekey`.",
        no_snapshot: "O backup não tem esse snapshot",
        installation_unknown: |name| format!("Nenhuma instalação no backup se chama {name}"),
        installation_ambiguous: |name| {
            format!("Mais de uma instalação corresponde a {name}; use o nome completo")
        },
        restore_dir_exists: |dir| {
            format!(
                "Não foi possível criar {dir}: a restauração só grava em um diretório que ainda não existe"
            )
        },
        restore_parent_shared: |dir| {
            format!(
                "Outros usuários podem gravar em {dir}, então uma restauração ali poderia ser desviada; escolha um diretório seu"
            )
        },
        restored: |label, when, files, dir| {
            format!("Snapshot de {label} de {when}: {files} arquivos extraídos em {dir}")
        },
        restored_file: |staged, original| format!("  {staged}  (era {original})"),
        restore_note: "Nada fora desse diretório foi alterado. Mova você mesmo os arquivos que quiser para o lugar; chaves privadas precisam do modo 600.",
        restored_tabs: |tabs, mirrors| {
            format!("{tabs} abas e {mirrors} espelhos adicionados a esta instalação")
        },
        failed: |a: &str| format!("O backup falhou: {a}"),
        skipped_count: |n| format!("({n} arquivos não incluídos; `assh backup sync` os lista)"),
        started: "Fazendo backup…",
    },
    os: OsMessages {
        clipboard_no_files: "Clipboard sem arquivos",
        clipboard_no_image: "Clipboard sem imagem",
        clipboard_no_image_data: "Clipboard sem dados de imagem",
        clipboard_no_text: "Clipboard sem texto",
        url_invalid: "URL inválida",
        clipboard_rejected_url: "Clipboard rejeitou URL do arquivo",
        clipboard_rejected_image: "Clipboard rejeitou imagem",
        clipboard_rejected_content: "Clipboard rejeitou conteúdo",
        clipboard_rejected_png: "Clipboard rejeitou PNG",
        upload_chown: "chown do upload",
        upload_acl: "ACL do upload",
        share_linux_only: "Compartilhamento de upload disponível apenas no Linux",
        path_invalid: "Caminho inválido",
        clipboard_unsupported: "Clipboard disponível nos clientes macOS e Linux; use upload/download para arquivos",
        clipboard_empty: "O clipboard não tem texto, arquivo nem imagem",
        clipboard_no_display: "Sem clipboard gráfico aqui: abra o assh numa sessão gráfica (X11, ou Wayland com XWayland)",
        clipboard_timeout: "O programa dono do clipboard não o entregou a tempo",
        clipboard_too_large: "O conteúdo do clipboard é grande demais para colar",
        not_ssh_owner: |a: &str| format!("{a} não pertence ao usuário do SSH"),
        image_error: |a: &str| format!("Imagem: {a}"),
    },
    cli: Cli {
        about: "SSH workspace em Rust: terminais retomáveis e túneis supervisionados",
        config: "Configuração TOML (padrão: ~/.config/assh/config.toml)",
        state_dir: "Diretório de estado (padrão: ~/.local/state/assh)",
        lang: "Idioma da interface: en ou pt-BR (padrão: a escolha salva, depois o locale)",
        upload: "Envia um arquivo pelo SSH e imprime seu novo caminho remoto",
        download: "Baixa um arquivo remoto para ~/Downloads/assh",
        agent: "Agente remoto por usuário: inicia automaticamente ao anexar uma sessão",
        deploy: "Transfere o binário compatível com o servidor, sem sudo",
        connect: "Terminal com passagem direta de protocolos, sem emulação intermediária",
        connect_last: "Abre a aba usada por último em vez de um host",
        file: "Transferência binária pelo SSH, sem scp/sftp no servidor",
        dashboard: "Abre o dashboard (também é a ação padrão)",
        no_restore: "Abre o histórico sem reconectar sessões salvas automaticamente",
        hosts: "Lista aliases literais do ssh_config, sem conectar",
        check: "Valida configuração, descoberta de hosts e disponibilidade do OpenSSH",
        init: "Cria configuração de exemplo; não sobrescreve arquivos",
        supervise: "Supervisiona somente túneis, sem TUI. Use com um gerenciador de serviços",
        password: "Altera a senha de acesso",
        recover: "Lista os estados salvos guardados antes de remover abas ou espelhos, ou traz de volta os de um deles",
        recover_number: "O estado cujas abas e espelhos que faltam serão adicionados de volta",
        recover_no_vault: "Esta instalação ainda não tem senha, então não há nada a recuperar",
        recover_none: "Nenhum estado anterior guardado: nada foi removido desde que a senha foi definida",
        recover_entry: |number, when: &str, tabs, mirrors| {
            format!("{number}  {when}  {tabs} abas, {mirrors} espelhos")
        },
        recover_hint: "assh recover NÚMERO adiciona de volta as abas e espelhos desse estado que faltam agora; nada salvo é removido ou alterado",
        recover_done: |tabs, mirrors| {
            format!("{tabs} abas e {mirrors} espelhos adicionados de volta")
        },
        backup: "Backup criptografado desta instalação no Cloudflare R2",
        backup_setup: "Conecta esta instalação a um backup: inicia um novo, ou entra no que já está guardado ali com uma senha que o abra",
        backup_sync: "Faz o backup agora",
        backup_status: "Mostra onde o backup está e o que ele contém",
        backup_rekey: "Troca a chave do backup; só a senha desta instalação continua cadastrada até as outras entrarem de novo",
        recreate: "Inicia um novo objeto de backup quando o anterior sumiu",
        accept_older: "Aceita um objeto de backup mais antigo que o último visto",
        backup_restore: "Extrai um snapshot em um diretório novo, sem substituir nada",
        restore_from: "A instalação a restaurar, pelo nome (padrão: a que fez backup por último)",
        restore_snapshot: "Quão antigo: 1 é o snapshot mais recente",
        restore_to: "O diretório a criar (padrão: ~/assh-restore-HORA)",
        restore_tabs: "Também adiciona as abas e os espelhos do snapshot a esta instalação",
        help_command: "Mostra esta mensagem ou a ajuda do subcomando informado",
        help_flag: "Mostra a ajuda",
        version_flag: "Mostra a versão",
        usage: "Uso:",
        commands: "Comandos",
        arguments: "Argumentos",
        options: "Opções",
        unknown_command: |name: &str| format!("Comando desconhecido: {name}"),
        lang_unsupported: |value: &str, available: &str| {
            format!("idioma '{value}' não suportado (disponíveis: {available})")
        },
        config_not_found: |path: &str| format!("Arquivo de configuração não encontrado: {path}"),
        config_create_failed: |path: &str| {
            format!("Não foi possível criar {path} (arquivos existentes são preservados)")
        },
        config_created: |path: &str| {
            format!("Configuração criada em {path}. Edite os aliases antes de ativar túneis.")
        },
        openssh_missing: "OpenSSH não encontrado no PATH",
        ssh_version_failed: "ssh -V falhou",
        check_summary: |aliases, tunnels| {
            format!("Configuração válida · {aliases} aliases · {tunnels} túneis")
        },
        check_ssh_config: |path: &str| format!("Configuração SSH: {path}"),
        check_no_network: "Sem conexões de rede. O binário assh precisa estar disponível no servidor.",
    },
};
