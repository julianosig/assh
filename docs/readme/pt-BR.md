<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>O workspace SSH que faltava.</b><br>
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

## Instalar

```sh
curl -fsSL https://assh.space/install.sh | sh
```

Funciona no macOS (Apple Silicon) e no Linux x86_64. Instala em
`~/.local/bin` sem sudo e confere o download antes de usar. Você só
precisa do OpenSSH.

## Usar

```sh
assh
```

Escolha um servidor do seu `~/.ssh/config` e aperte **Enter**. Pronto:
na primeira vez o ASSH se instala sozinho no servidor, sem root e sem
nada para configurar.

Na primeira execução você escolhe uma senha. Ela protege as suas abas
salvas.

## O que você ganha

- **Sessões que sobrevivem.** O Wi-Fi cai ou o notebook dorme, e o shell
  continua rodando. A aba volta de onde você parou.
- **Todos os servidores em abas.** Uma janela para todos eles.
- **Cole arquivos e imagens.** Copie um arquivo ou uma captura de tela e
  ele vai direto para o servidor.
- **Baixe navegando nas pastas.** Percorra as pastas do servidor e
  escolha um arquivo.
- **Portas com uma tecla.** Aperte `t`, digite a porta e ela abre no seu
  computador.
- **Seguro por padrão.** Um cofre cifrado, bloqueio após cinco minutos
  parado e backups cifrados opcionais.

## Teclas

Dentro de uma sessão, aperte `Ctrl+B`, solte e depois:

| Tecla     | O que faz                                       |
| --------- | ----------------------------------------------- |
| `d`       | Volta ao painel (a sessão continua rodando)     |
| `0`–`99`  | Vai para essa aba                               |
| `[` / `]` | Aba anterior / próxima                          |
| `p`       | Cola arquivos ou uma imagem no servidor         |
| `g`       | Baixa um arquivo do servidor                    |
| `t`       | Abre uma porta deste servidor no seu computador |
| `q`       | Sai (as sessões continuam rodando)              |

Não precisa decorar: o rodapé sempre mostra as teclas que funcionam
naquele momento.

## Saiba mais

- [Guia](../guide.md): todas as teclas, túneis, backups, configurações e
  comandos (em inglês)
- [Changelog](../../CHANGELOG.md) · [Como contribuir](../../CONTRIBUTING.md) · [Segurança](../../SECURITY.md)

## Licença

[MIT](../../LICENSE)
