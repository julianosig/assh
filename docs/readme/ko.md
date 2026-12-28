<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>나와 내 에이전트를 위한, 그동안 없던 SSH 워크스페이스.</b><br>
  SSH를 대신하지 않고, 그 위에 만들었습니다.
</p>

<p align="center">
  <a href="https://assh.space/ko">웹사이트</a> ·
  <a href="../guide.md">가이드</a> ·
  <a href="https://github.com/julianosig/assh/releases/latest">다운로드</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> ·
  <a href="pt-BR.md">Português (Brasil)</a> ·
  <a href="es.md">Español</a> ·
  <a href="zh-CN.md">简体中文</a> ·
  <a href="hi.md">हिन्दी</a> ·
  <a href="fr.md">Français</a> ·
  <a href="de.md">Deutsch</a> ·
  <a href="ja.md">日本語</a> ·
  <a href="ru.md">Русский</a> ·
  <a href="id.md">Bahasa Indonesia</a> ·
  한국어
</p>

## 해결하는 문제

| 불편함 | ASSH와 함께라면 |
| --- | --- |
| Wi-Fi가 끊기면 세션이 죽고, 에이전트가 하던 작업도 함께 날아갑니다. | 셸과 에이전트는 서버에서 계속 실행됩니다. 탭은 있던 자리로 돌아옵니다. |
| 서버 10대, 에이전트 10개, 창 10개. | 창 하나에 각각 탭 하나. `Ctrl+B`와 숫자. |
| 에이전트는 서버에서 돌고 있어 내 스크린숏을 볼 수 없습니다. | 복사하고 `Ctrl+B` `p`: 서버로 올라가고 경로가 프롬프트에 입력됩니다. |
| 에이전트가 띄운 개발 서버를 열 수 없습니다. | `Ctrl+B` `t`를 누르고 포트를 입력하면 내 컴퓨터에서 열립니다. |
| 파일이 필요할 때마다 `scp`. | `Ctrl+B` `p`로 파일을 붙여 넣고, `Ctrl+B` `g`로 가져옵니다. |
| 여기저기 흩어진 키, 그리고 잃어버릴 수도 있는 노트북. | SSH 키와 설정의 암호화 백업, 그리고 자리를 비우면 잠금. |

tmux도, root도, 서버에서 설정할 것도 없습니다.

## 설치

```sh
curl -fsSL https://assh.space/install.sh | sh
```

macOS(Apple Silicon) 또는 Linux x86_64. sudo 없이 `~/.local/bin`에
설치됩니다. 필요한 것은 OpenSSH뿐입니다.

## 사용법

```sh
assh
```

`~/.ssh/config`에서 서버를 고르고 **Enter**를 누르세요. 처음에는 저장된
탭을 보호할 비밀번호를 정합니다.

세션 안에서 `Ctrl+B`를 눌렀다 떼고, 다음 키를 누르세요.

| 키 | 동작 |
| --- | --- |
| `d` | 대시보드로 돌아가기 (세션은 계속 실행) |
| `0`–`99` | 해당 탭으로 이동 |
| `p` | 파일이나 스크린숏을 서버에 붙여 넣기 |
| `g` | 서버에서 파일 다운로드 |
| `t` | 서버 포트를 내 컴퓨터에서 열기 |
| `q` | 종료 (세션은 계속 실행) |

하단 바에 지금 쓸 수 있는 키가 항상 표시됩니다.

## 더 알아보기

- [가이드](../guide.md): 모든 키, 포트, 백업, 설정
  (전체 가이드는 영어로 되어 있습니다.)
- [변경 내역](../../CHANGELOG.md) · [기여하기](../../CONTRIBUTING.md) · [보안](../../SECURITY.md)

## 라이선스

[MIT](../../LICENSE)
