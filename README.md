# assh

Workspace SSH em Rust com dashboard TUI, sessões persistentes, transferência de arquivos e túneis supervisionados. O mesmo binário funciona como cliente e agente remoto. **Sem tmux, sudo, serviço de sistema ou instalação de Rust no servidor.**

## Começar

O computador precisa de OpenSSH. O cliente macOS distribuído inclui um agente Linux x86_64 estático: na primeira conexão detecta o sistema/arquitetura, envia o agente por SSH para `~/.local/bin/assh` e inicia a sessão, sem sudo ou deploy manual. Em destinos com o mesmo sistema e arquitetura do cliente, ele envia seu próprio executável. O cliente macOS tem integração nativa com clipboard de texto, arquivos e imagens.

```sh
./dist/assh-macos-arm64
# Selecione eveo e pressione Enter; a instalação ocorre quando necessário.

# Ou abra uma sessão diretamente:
./dist/assh-macos-arm64 connect eveo --name trabalho
```

A instalação usa um arquivo temporário com permissões privadas, verifica a execução e publica o arquivo completo sem sobrescrever um destino criado por outra conexão. Um agente já instalado com a mesma versão é reutilizado. Um executável existente com versão diferente exige atualização explícita, para preservar sessões e evitar substituições inesperadas. `auto_install = false` desativa esse comportamento.

A autenticação da instalação automática usa chave/ssh-agent. Não altera `~/.ssh/config`, a verificação de host keys ou as permissões do usuário. Plataformas sem agente incluído recebem uma mensagem com o sistema/arquitetura detectados; não são baixados executáveis de terceiros.

Para desenvolvimento, `cargo run -- init` cria o TOML com exemplos de túneis desativados. Um cliente compilado sem agente embutido pode usar `assh-linux-x86_64` ao lado do executável; builds de debug também procuram esse arquivo em `dist/`. O binário distribuído funciona sozinho. A instalação manual continua disponível:

```sh
assh deploy eveo --binary ./assh-linux-x86_64
```


O binário macOS não roda em Linux. Para compilar o servidor estático a partir do macOS:

```sh
rustup target add x86_64-unknown-linux-musl
cargo install cargo-zigbuild --locked
# Disponibilize Zig no PATH (por exemplo, a distribuição ziglang para Python).
PATH=/caminho/do/zig:$PATH sh scripts/package-macos.sh
```

O arquivo `rust-toolchain.toml` seleciona `stable`, com rustfmt e Clippy. `rustup update stable` atualiza esse canal. Última versão validada: Rust 1.99.1.

## Dashboard

O dashboard usa painéis inspirados no btop: servidores em ciano, túneis em verde e sessões em violeta. O host e o túnel selecionados ficam destacados; a lista de túneis mostra a porta local, o destino, pausas, erros e reconexões. O topo resume hosts do SSH config, portas locais ouvindo e sessões salvas. Esses indicadores não medem a saúde do serviço remoto.

Os atalhos ficam agrupados no rodapé. O layout se adapta a partir de 60×20; em janelas menores, uma visão compacta preserva o host selecionado e os comandos principais. Dentro do SSH, a aba ativa continua na moldura superior e os comandos locais permanecem no rodapé.

A primeira tela abre antes das conexões de rede. A verificação do agente e das sessões salvas ocorre em segundo plano, com preparação compartilhada entre abas do mesmo host. Enquanto isso, a aba mostra `verificando`; `Esc` cancela a abertura selecionada e `q` sai sem esperar um servidor lento. Entradas antigas que o agente confirma como encerradas são removidas automaticamente da lista e do histórico, sem tentar reanexá-las. Abas que falham ao verificar ou retomar são removidas do dashboard e do histórico; o motivo aparece no rodapé. Sessões em reconexão automática após queda do transporte continuam sendo supervisionadas.

O cliente usa Tokio para tarefas, processos SSH, preparação dos hosts, transferências, sinais e temporizadores. Os descritores dos PTYs e do terminal local usam `AsyncFd`, com leitura e escrita não bloqueantes; notificações acordam a interface quando chegam dados. Uploads e downloads ficam em tarefas canceláveis, mantendo os atalhos disponíveis. Durante uma colagem de arquivo, a entrada seguinte aguarda o caminho remoto para preservar a ordem do comando. Acesso ao clipboard e codificação de imagens usam o pool `spawn_blocking`. O agente remoto mantém seu backend de PTY independente; esta migração concentra o runtime async no cliente.

## Espelhar uma porta pela interface

O uso normal não exige criar nem editar configuração. No dashboard, selecione o host com `↑`/`↓`, pressione **`t`**, digite a porta e confirme com **Enter**. Dentro do SSH, **`Ctrl+B`, solte, `t`** abre o mesmo diálogo usando o host da sessão atual.

Por exemplo, ao informar `5432`, o assh tenta abrir `127.0.0.1:5432` no computador e encaminhar para `127.0.0.1:5432` visto pelo host selecionado. Se a porta local estiver indisponível, tenta `5433`. A lista mostra **Acesse: 127.0.0.1:PORTA**, o destino e o estado. Se ambas estiverem indisponíveis, mostra o erro e continua tentando com espera progressiva; não escolhe uma terceira porta.

O espelhamento fica salvo automaticamente. Ao reabrir, os túneis ligados são iniciados novamente e a última porta local escolhida é reutilizada quando disponível, mesmo que a porta original tenha ficado livre. Chaves/ssh-agent e o SSH config existente continuam sendo usados normalmente.

O túnel encaminha TCP e preserva o protocolo do serviço. Um serviço HTTPS continua exigindo `https://`; o espelhamento não altera redirecionamentos nem a URL pública da aplicação. Por exemplo, se `https://localhost:9444` responder com um redirecionamento para `https://localhost:9443`, o navegador usará a porta 9443. Nesse caso, libere essa porta e recrie o espelhamento nela, ou ajuste a URL externa da aplicação. Pausar e retomar reutiliza a porta alternativa já salva; remover com `x` e criar novamente com `t` permite escolher a original livre.

No dashboard, `←`/`→` selecionam um túnel, **Espaço** liga/pausa e **`x`** remove um espelhamento criado pela interface. Pausas e remoções também ficam salvas. Cadastrar novamente o mesmo host/porta seleciona e reativa o espelhamento existente, sem criar duplicatas. Sair do cliente encerra as conexões locais; reabrir restaura os espelhamentos salvos.

## Terminal e clipboard

Selecionar um servidor e pressionar `Enter` cria uma sessão e abre o **terminal direto**, com rodapé de ajuda sempre ativo. A saída original chega ao terminal local sem ser redesenhada célula a célula: cores, mouse, hyperlinks, OSC 52 e protocolos de imagem atravessam o SSH. O dashboard usa Ratatui; o terminal ativo usa passagem direta.

Uma moldura fixa no topo mostra o nome da aba, sua posição (por exemplo, “Aba 2 de 3”) e a lista de abas, destacando a atual. O rodapé usa três linhas organizadas por função: estado da conexão, navegação e ações. As teclas têm cores próprias e contraste em fundo escuro. Topo e rodapé são reservados fora da área útil do shell. A área do PTY remoto acompanha essa reserva e o redimensionamento da janela. Ao pressionar o prefixo, aparece `PREFIXO ATIVO`. O rodapé também é redesenhado após limpeza e troca de tela; não é inserido dentro de sequências fragmentadas de gráficos/clipboard.

Voltar ao dashboard e alternar abas mantém os transportes SSH abertos. As abas inativas continuam acompanhando a saída em segundo plano. Ao retomar, o cliente desenha uma única imagem textual do viewport atual e continua com a saída ao vivo; selecionar a aba já ativa não reconecta. Essa restauração textual não reconstrói imagens antigas: programas gráficos podem precisar redesenhar seu conteúdo. Os protocolos de imagem e clipboard ao vivo continuam sendo encaminhados diretamente. Reconectar o transporte ou reabrir o cliente ainda usa a restauração do agente descrita abaixo.

| Fluxo | Como usar |
| --- | --- |
| Copiar texto da tela | `Ctrl+B`, solte, `m`: congela a visualização e libera a seleção do terminal; arraste e copie com `Cmd+C` no Mac. `Esc` volta ao vivo |
| Colar texto | Atalho normal do terminal; bracketed paste é preservado |
| Colar arquivos copiados no Finder | `Ctrl+B`, solte, `p`: envia os arquivos e insere os caminhos remotos com escape de shell |
| Colar uma imagem do clipboard | `Ctrl+B`, `p`: codifica em PNG, envia e insere o caminho remoto |
| Arrastar/colar caminhos locais | Se o terminal produzir uma colagem protegida contendo apenas arquivos locais existentes, o assh faz o upload e substitui pelos caminhos remotos |
| Copiar arquivo do servidor para o Mac | `Ctrl+B`, `g`, informe o caminho remoto: baixa e coloca o arquivo no clipboard |
| Copiar imagem do servidor para o Mac | Mesmo atalho `g`: o clipboard recebe a representação de imagem e de arquivo |
| Copiar via OSC 52 | A sequência chega ao terminal local; ele aplica sua política de acesso ao clipboard |

`Cmd+V` é tratado primeiro pelo aplicativo de terminal. Quando esse aplicativo só envia texto, ele não comunica uma imagem/arquivo do clipboard à TUI. O atalho `Ctrl+B`, `p` consulta o clipboard nativo diretamente; pode ser associado a uma tecla no terminal que permita enviar `NUL` seguido de `p`. O assh não monitora nem envia o clipboard automaticamente.

A roda do mouse atua somente na área do SSH, com topo e rodapé fixos. Se a aplicação remota captura mouse, o evento é encaminhado com as coordenadas ajustadas; caso contrário, o assh percorre o histórico textual da sessão. Em aplicações de tela alternativa sem captura de mouse, a roda envia setas para cima/baixo. `Esc` volta ao conteúdo ao vivo. A saída continua sendo recebida enquanto você consulta o histórico ou seleciona texto. No Terminal.app, mantenha **Visualizar > Permitir Relatórios do Mouse** habilitado (`Cmd+R` alterna essa opção); desabilitá-la impede que a roda chegue ao assh. Use `Ctrl+B`, `m` para selecionar sem alterar essa preferência global.

Imagens visuais exigem suporte do terminal local ao protocolo usado pelo programa remoto, como [Kitty Graphics](https://sw.kovidgoyal.net/kitty/graphics-protocol/) ou [iTerm2 Inline Images](https://iterm2.com/documentation-images.html). Preservar esses bytes elimina a barreira do emulador intermediário, mas não adiciona suporte gráfico a um terminal que não o possua. A renderização visual ainda precisa ser validada no aplicativo de terminal do usuário; os testes verificam a preservação dos bytes.

Arquivos enviados ficam em diretórios individuais de `~/.local/share/assh/uploads` no servidor. Downloads ficam em `~/Downloads/assh` no cliente. O envio preserva os bytes; não sincroniza permissões, diretórios ou metadados. Arquivos permanecem nesses destinos até serem removidos pelo usuário.

## Sessões sem root

O agente remoto é dono dos PTYs e shells. Desconectar o SSH ou fechar o cliente remove apenas a conexão; o shell continua no agente. Ao reabrir o app, os nomes salvos são reanexados. As abas são sessões independentes.

- Usa apenas um socket Unix privado, sem abrir porta TCP adicional.
- Runtime padrão: diretório temporário `assh-UID`, com permissões 0700; socket 0600. Verifica propriedade e rejeita diretórios inseguros.
- O agente inicia separado da sessão SSH, com `setsid`, sem gerenciador de serviços.
- Cada sessão guarda até 16 MiB de saída original em memória para replay, incluindo sequências gráficas. Após esse limite, a retomada usa um snapshot textual VT100; imagens antigas não são reconstruídas nesse caso. A transmissão ao vivo continua direta.
- `Ctrl+D` ou `exit` encerra o shell remoto e remove sua aba da lista de retomada, inclusive do histórico salvo. `Ctrl+B`, depois `d`, volta ao dashboard preservando a aba. Falhas ao verificar ou retomar removem a aba da lista e do histórico; quedas de transporte com reconexão em andamento continuam supervisionadas. Metadados de shells encerrados ainda podem aparecer em `agent list`; use `agent kill NOME` antes de reutilizar explicitamente esse mesmo identificador remoto.
- Reiniciar o servidor/agente encerra seus processos. Uma sessão SSH antiga criada fora do assh não é adotada retroativamente.

No servidor, é possível inspecionar e encerrar uma sessão específica:

```sh
~/.local/bin/assh agent list
~/.local/bin/assh agent kill NOME
```

O cliente guarda host, identificador remoto e título personalizado em `~/.local/state/assh/sessions.json`. Os espelhamentos criados pela interface ficam no estado interno `tunnels.json`, salvo automaticamente no mesmo diretório; nenhum desses arquivos precisa ser criado ou editado pelo usuário. A gravação é atômica e o diretório tem bloqueio de instância. Credenciais e conteúdo do terminal não são gravados nesse histórico.

## Atalhos

No terminal direto, pressione **`Ctrl+B`**, solte e pressione uma tecla abaixo:

| Tecla | Ação |
| --- | --- |
| `d` | Voltar ao dashboard, preservando o processo remoto |
| `t` | Espelhar uma porta do host atual; basta informar a porta |
| `[` | Aba anterior |
| `]` ou `/` | Próxima aba |
| `,` | Renomear a aba atual; Enter salva, Esc cancela |
| `1`–`9` | Abrir aba existente |
| `m` | Alternar seleção local para copiar texto; `Esc` volta ao vivo |
| `p` | Colar clipboard nativo do Mac: arquivos, imagem ou texto |
| `g` | Baixar caminho remoto e copiar ao clipboard do Mac |
| `r` | Reconectar a sessão atual |
| `q` | Sair do cliente, preservando o processo remoto |

`Ctrl+B` é o atalho indicado no rodapé. No macOS, `Ctrl+Space` pode ser capturado pela troca de fonte de entrada antes de chegar ao terminal; por isso ele não é indicado como atalho de uso. O aplicativo continua aceitando o prefixo NUL (`Ctrl+Space`/`Ctrl+@`) quando o terminal efetivamente o envia. Pressionar o mesmo prefixo duas vezes envia a tecla literal ao servidor (por exemplo, `Ctrl+B`, `Ctrl+B`). Atalhos desconhecidos após o prefixo mostram uma mensagem local e não são enviados ao shell. Fora do prefixo, as teclas continuam sendo enviadas ao servidor. Um `Escape` isolado é enviado após a curta espera necessária para reconhecer uma sequência de colagem.

Renomear altera apenas o título local e o salva imediatamente no histórico. O identificador e os processos da sessão remota são preservados. Nomes podem ter espaços e acentos, com até 80 caracteres.

No dashboard:

| Tecla | Ação |
| --- | --- |
| `↑` / `↓`, `j` / `k` | Selecionar servidor |
| `Enter`, `n` | Nova sessão no servidor selecionado |
| `Tab`, `1`–`9` | Abrir sessão existente |
| `t` | Espelhar uma porta do host selecionado |
| `←` / `→` | Selecionar túnel anterior / próximo |
| `Espaço` | Ligar/pausar o espelhamento; estado salvo automaticamente |
| `x` | Remover o espelhamento selecionado |
| `r` | Reconectar clientes das sessões salvas |
| `h` | Atualizar aliases SSH |
| `q` | Sair |

## Configuração e comandos

O TOML é opcional e serve para opções avançadas e túneis manuais (incluindo reversos e SOCKS). Consulte [config.example.toml](config.example.toml). Os aliases são descobertos automaticamente de `~/.ssh/config`, incluindo múltiplos nomes, comentários, aspas e arquivos `Include`. Padrões como `Host *.empresa` não viram entradas. O índice não avalia condições `Match` nem tokens/env em `Include`; o OpenSSH avalia as opções reais ao conectar.

```toml
ssh_config = "~/.ssh/config"
remote_binary = "~/.local/bin/assh"
auto_install = true
restore_sessions = true
keep_alive_seconds = 15
keep_alive_count = 3
connect_timeout_seconds = 10
reconnect_max_seconds = 60

[[tunnels]]
name = "postgres"
host = "eveo"
kind = "local"
forward = "127.0.0.1:5433:127.0.0.1:5432"
enabled = true
```

Túneis suportam `local`, `remote` e `dynamic`, com a mesma especificação de forward de `ssh -L`, `-R` e `-D`. Usam keep-alive, timeout, `ExitOnForwardFailure` e espera progressiva de reconexão. O dashboard distingue autenticação SSH da saúde do serviço de destino: não há sonda de aplicação nesta versão. Forwards no SSH config também afetam os túneis; concentre os forwards gerenciados no TOML para evitar duplicações.

A supervisão continua enquanto uma aba está no terminal direto. Sair do cliente encerra seus túneis locais. `assh supervise` executa a supervisão sem interface, para uso com um gerenciador de processos do usuário. TUI e supervisor ainda compartilham o bloqueio de instância, sem IPC entre eles.

O OpenSSH mantém sua autenticação e verificação de host keys. O terminal SSH permite autenticação interativa; a etapa de instalação automática, túneis, deploy e transferência de arquivos usam chaves/ssh-agent (`BatchMode=yes`). Nenhuma configuração de SSH é sobrescrita. O caminho remoto do binário e, opcionalmente, `remote_runtime` podem ser configurados. Alterações no TOML exigem reiniciar o cliente.

```sh
cargo install --path . --locked
assh hosts
assh check                        # Valida TOML/aliases e ssh -V, sem conectar
assh dashboard --no-restore        # Túneis habilitados continuam iniciando
assh connect eveo --name trabalho  # Abre direto; Ctrl+B,d acessa o dashboard
assh upload eveo ./imagem.png      # Imprime o caminho remoto criado
assh download eveo /caminho/remoto # Imprime o caminho local criado
```

## Verificação

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked

# Teste real opcional: exige um binário compilado para o servidor.
python3 scripts/test-real-ssh.py --host eveo \
  --binary dist/assh-macos-arm64 --native-clipboard
```

A suíte local verifica descoberta, persistência, frames, retomada do mesmo shell, saída OSC/Kitty, colagem fragmentada, teclado, renderização do dashboard e ciclo de vida de túneis. Os testes do rodapé verificam rolagem, tela alternativa, limpeza, restauração de cursor, quebra de linha, modo de origem e sequências fragmentadas de imagem/UTF-8. Não acessa servidores reais nem modifica o clipboard do usuário.

Para gerar prévias visuais da renderização real dos widgets, usando dados de demonstração:

```sh
ASSH_PREVIEW_DIR=dist/previews cargo test --locked dashboard::tests
# Requer Pillow e a fonte Menlo do macOS:
python3 scripts/render-previews.py dist/previews
```

As imagens incluem dashboard de 60×20 a 180×48, visão compacta de 40×14, estado vazio, formulário de porta e moldura SSH com rolagem e tabelas. São exportações das células do Ratatui e da saída ANSI da moldura SSH, não capturas do Terminal.app.

O teste real também confere o rodapé, o aviso de prefixo, a área útil ao redimensionar, a renomeação sem reconectar, a troca de abas usando `/`, a proteção contra atalhos desconhecidos e a persistência dos títulos ao reiniciar, a criação de espelhamento pela TUI com a porta original ocupada, a escolha de porta + 1, pausa/retomada e restauração desse mesmo endereço após reinício. Confirma que `Ctrl+D` encerra o shell e remove a aba do histórico, sem restaurá-la ao reiniciar, enquanto voltar ao dashboard preserva a outra sessão. Executa uma cópia isolada do cliente, sem agente auxiliar, contra um diretório remoto vazio e verifica a instalação automática sem root. Verifica o mesmo PID e ambiente de shell após queda do transporte, preservação de OSC 52/gráficos sem newline, túnel HTTP, upload/download de 1 MiB com todos os valores de bytes, upload ao colar um caminho local e restauração após reiniciar o app. Python remoto é usado apenas para o servidor HTTP do teste; o agente não depende dele. O teste não usa tmux, sudo nem compilador no servidor e limpa seus recursos ao terminar.

Validação em 2026-11-02 no alias `eveo`, UID 1000: esses cenários passaram com o agente nativo e Rust 1.99.1. O clipboard nativo foi validado pelas APIs reais do macOS em um pasteboard privado: PNG, representação de arquivo e imagem simultânea, caminhos com espaços/acentos, transferência real pelo SSH e igualdade de pixels. O clipboard do usuário não é alterado. As prévias do dashboard, formulário, visão compacta e moldura SSH foram inspecionadas visualmente; a exibição nativa de imagens no emulador local ainda exige validação nesse aplicativo.

## Estrutura

| Módulo | Responsabilidade |
| --- | --- |
| `bootstrap` | Detecção de plataforma e instalação automática sem root |
| `clipboard` | Pasteboard nativo macOS e testes em clipboard privado |
| `agent` | PTYs persistentes, socket privado e replay |
| `direct` | Terminal transparente, atalhos e colagens |
| `footer` | Ajuda persistente e reserva da área útil do terminal |
| `transfer` | Deploy, transferência binária e clipboard macOS |
| `config` | TOML e índice de aliases |
| `ssh` | OpenSSH e espera progressiva |
| `tunnel` | Supervisão de forwards |
| `session` | Cliente SSH/PTY e preview em segundo plano |
| `state` | Histórico e bloqueio de instância |
| `ui` | Dashboard e seleção de sessões |

Próximas etapas: separar o supervisor local da TUI com IPC; painéis locais divididos; replay gráfico além do limite de histórico; seleção de arquivos remotos por interface; clipboard nativo em outros sistemas e sondas de saúde configuráveis.
