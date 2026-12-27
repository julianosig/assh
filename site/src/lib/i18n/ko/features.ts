import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Korean. */
export const features: Dictionary['features'] = {
	eyebrow: 'SSH + ASSH',
	title: 'SSH는 그대로. 없던 것만 더합니다.',
	pause: '일시 정지',
	play: '재생',
	rows: [
		{
			name: '세션과 서버',
			items: [
				{
					motif: 'cycle',
					title: '살아남는 세션',
					text: 'Wi-Fi가 끊기면 SSH도 끊깁니다. ASSH는 셸을 계속 실행하고 탭을 되살립니다.'
				},
				{
					motif: 'install',
					title: '설정할 것 없음',
					text: 'SSH로 서버에 알아서 설치됩니다. tmux도 root도 필요 없습니다.'
				},
				{
					motif: 'tabs',
					title: '모든 서버를 탭으로',
					text: '창 하나, 번호 붙은 탭: Ctrl+B와 숫자.'
				},
				{
					motif: 'gauge',
					title: '실시간 서버 부하',
					text: 'Linux 서버의 CPU, 메모리, 디스크를 하단 바에서 실시간으로.'
				},
				{
					motif: 'language',
					title: '영어와 포르투갈어',
					text: 'l을 눌러 전환하면 선택이 저장됩니다.'
				}
			]
		},
		{
			name: '파일과 포트',
			items: [
				{
					motif: 'upload',
					title: '파일 붙여 넣기',
					text: '파일을 복사하고 Ctrl+B p: 서버에 도착하고 경로까지 입력됩니다.'
				},
				{
					motif: 'image',
					title: '스크린숏 붙여 넣기',
					text: '클립보드의 이미지는 PNG로 올라갑니다.'
				},
				{
					motif: 'progress',
					title: '도착 과정이 보이게',
					text: '서버가 얼마나 받았는지 막대로 보여 줍니다.'
				},
				{
					motif: 'folder',
					title: '둘러보고 다운로드',
					text: 'Ctrl+B g로 서버 폴더를 둘러보고 파일을 저장합니다.'
				},
				{
					motif: 'port',
					title: '키 하나로 포트',
					text: 't를 누르고 포트를 입력하세요. 사용 중이면 다음 번호로.'
				},
				{
					motif: 'terminal',
					title: '터미널은 그대로',
					text: '색, 마우스, 링크, 이미지가 그대로 전달됩니다.'
				}
			]
		},
		{
			name: '기본부터 안전',
			items: [
				{
					motif: 'vault',
					title: '암호화된 금고',
					text: '탭과 비밀 정보를 XChaCha20-Poly1305와 Argon2id로 봉인합니다.'
				},
				{
					motif: 'shield',
					title: '양자 내성',
					text: 'OpenSSH 9+ 키 교환, 그리고 대칭 키만 쓰는 금고.'
				},
				{
					motif: 'lock',
					title: '자동 잠금',
					text: '5분 동안 입력이 없으면 잠깁니다. 세션은 계속 실행됩니다.'
				},
				{
					motif: 'cloud',
					title: '암호화된 백업',
					text: 'Cloudflare R2로 보내기 전에 내 컴퓨터에서 봉인합니다.'
				},
				{
					motif: 'socket',
					title: '열린 포트 없음',
					text: '에이전트는 내 사용자 권한으로 비공개 소켓에서만 대기합니다.'
				}
			]
		}
	]
};
