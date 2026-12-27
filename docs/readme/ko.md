<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>그동안 없던 SSH 워크스페이스.</b><br>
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

## 설치

```sh
curl -fsSL https://assh.space/install.sh | sh
```

macOS(Apple Silicon)와 Linux x86_64에서 동작합니다. sudo 없이
`~/.local/bin`에 설치되며, 사용하기 전에 다운로드한 파일을 검증합니다.
필요한 것은 OpenSSH뿐입니다.

## 사용법

```sh
assh
```

`~/.ssh/config`에서 서버를 고르고 **Enter**를 누르세요. 그게 전부입니다.
처음 접속할 때 ASSH가 서버에 스스로 설치됩니다. root도, 설정도 필요 없습니다.

처음 실행할 때 비밀번호를 정합니다. 저장된 탭은 이 비밀번호로 보호됩니다.

## 주요 기능

- **살아남는 세션.** Wi-Fi가 끊기거나 노트북이 잠자기에 들어가도 셸은 계속
  실행됩니다. 탭은 떠났던 그 자리로 돌아옵니다.
- **모든 서버를 탭으로.** 창 하나에 전부.
- **파일과 이미지 붙여 넣기.** 파일이나 스크린숏을 복사하면 서버로 바로
  올라갑니다.
- **파일 탐색기로 다운로드.** 서버 폴더를 둘러보고 파일을 고르세요.
- **키 하나로 포트.** `t`를 누르고 포트를 입력하면 내 컴퓨터에서 열립니다.
- **기본부터 안전.** 암호화된 금고, 5분 동안 입력이 없으면 잠금, 그리고
  선택 가능한 암호화 백업.

## 단축키

세션 안에서 `Ctrl+B`를 눌렀다 떼고, 다음 키를 누르세요.

| 키        | 동작                                   |
| --------- | -------------------------------------- |
| `d`       | 대시보드로 돌아가기 (세션은 계속 실행) |
| `0`–`99`  | 해당 탭으로 이동                       |
| `[` / `]` | 이전 / 다음 탭                         |
| `p`       | 파일이나 이미지를 서버에 붙여 넣기     |
| `g`       | 서버에서 파일 다운로드                 |
| `t`       | 이 서버의 포트를 내 컴퓨터에서 열기    |
| `q`       | 종료 (세션은 계속 실행)                |

외울 필요는 없습니다. 하단 바에 지금 쓸 수 있는 키가 항상 표시됩니다.

## 더 알아보기

- [가이드](../guide.md): 모든 키, 터널, 백업, 설정, 명령어
  (전체 가이드는 영어로 되어 있습니다.)
- [변경 내역](../../CHANGELOG.md) · [기여하기](../../CONTRIBUTING.md) · [보안](../../SECURITY.md)

## 라이선스

[MIT](../../LICENSE)
