<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>O workspace SSH que faltava para você e seus agentes.</b><br>
  Feito sobre o seu SSH, não no lugar dele.
</p>

<p align="center">
  <a href="https://assh.space/pt-br">Site</a> ·
  <a href="../guide.md">Guia</a> ·
  <a href="https://github.com/julianosig/assh/releases/latest">Download</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> ·
  Português (Brasil) ·
  <a href="es.md">Español</a> ·
  <a href="zh-CN.md">简体中文</a> ·
  <a href="hi.md">हिन्दी</a> ·
  <a href="fr.md">Français</a> ·
  <a href="de.md">Deutsch</a> ·
  <a href="ja.md">日本語</a> ·
  <a href="ru.md">Русский</a> ·
  <a href="id.md">Bahasa Indonesia</a> ·
  <a href="ko.md">한국어</a>
</p>

## O que resolve

| A dor | Com o ASSH |
| --- | --- |
| O Wi-Fi cai e a sessão morre, levando junto o trabalho do seu agente. | Terminais e agentes continuam rodando no servidor. A aba volta onde estava. |
| Dez servidores, dez agentes, dez janelas. | Uma janela, uma aba para cada. `Ctrl+B` e um número. |
| Seu agente roda num servidor e não vê o seu print. | Copie e aperte `Ctrl+B` `p`: o print vai para o servidor e o caminho cai no prompt. |
| Seu agente subiu um servidor de desenvolvimento que você não consegue abrir. | Aperte `Ctrl+B` `t` e digite a porta: ela abre no seu computador. |
| `scp` toda vez que precisa de um arquivo. | Cole arquivos com `Ctrl+B` `p`. Traga de volta com `Ctrl+B` `g`. |
| Chaves espalhadas e um notebook que pode sumir. | Backups criptografados das suas chaves SSH e configurações, e bloqueio quando você sai. |

Sem tmux, sem root e nada para configurar no servidor.

## Instalar

```sh
curl -fsSL https://assh.space/install.sh | sh
```

macOS (Apple Silicon) ou Linux x86_64. Instala em `~/.local/bin` sem
sudo. Você só precisa do OpenSSH.

## Usar

```sh
assh
```

Escolha um servidor do seu `~/.ssh/config` e aperte **Enter**. Na
primeira vez, você escolhe uma senha que protege as abas salvas.

Dentro de uma sessão, aperte `Ctrl+B`, solte e depois:

| Tecla | O que faz |
| --- | --- |
| `d` | Volta ao painel (a sessão continua rodando) |
| `0`–`99` | Vai para essa aba |
| `p` | Cola arquivos ou um print no servidor |
| `g` | Baixa um arquivo do servidor |
| `t` | Abre uma porta do servidor no seu computador |
| `q` | Sai (as sessões continuam rodando) |

O rodapé sempre mostra as teclas que funcionam naquele momento.

## Saiba mais

- [Guia](../guide.md): todas as teclas, portas, backups e configurações (em inglês)
- [Changelog](../../CHANGELOG.md) · [Como contribuir](../../CONTRIBUTING.md) · [Segurança](../../SECURITY.md)

## Licença

[MIT](../../LICENSE)
