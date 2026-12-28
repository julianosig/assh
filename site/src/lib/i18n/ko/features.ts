import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Korean: each one a pain it removes. */
export const features: Dictionary['features'] = {
	eyebrow: '해결하는 문제',
	title: 'SSH는 그대로. 없던 것만 더합니다.',
	pause: '일시 정지',
	play: '재생',
	rows: [
		{
			name: '연결이 끊길 때',
			items: [
				{
					motif: 'cycle',
					title: 'Wi-Fi가 끊겨도 작업은 계속',
					text: '셸과 에이전트는 서버에서 계속 실행됩니다. 탭은 있던 자리로 돌아옵니다.'
				},
				{
					motif: 'tabs',
					title: '에이전트마다 탭 하나',
					text: '모든 서버와 에이전트를 창 하나에. Ctrl+B와 숫자.'
				},
				{
					motif: 'gauge',
					title: '무엇이 서버를 잡아먹는지',
					text: 'CPU, 메모리, 디스크를 하단 바에서 실시간으로.'
				},
				{
					motif: 'install',
					title: '설정할 것 없음',
					text: 'tmux도 root도 필요 없습니다. ASSH가 SSH로 알아서 설치됩니다.'
				},
				{
					motif: 'terminal',
					title: '터미널은 그대로',
					text: '색, 마우스, 링크, 이미지가 그대로 전달됩니다.'
				}
			]
		},
		{
			name: '파일과 포트',
			items: [
				{
					motif: 'image',
					title: '에이전트에게 스크린숏 보여 주기',
					text: '복사하고 Ctrl+B p. 경로가 프롬프트에 입력됩니다.'
				},
				{
					motif: 'upload',
					title: '파일은 붙여 넣기, scp는 그만',
					text: '복사한 파일이 서버로 가고, 경로까지 입력됩니다.'
				},
				{
					motif: 'folder',
					title: '파일 가져오기',
					text: 'Ctrl+B g: 서버를 둘러보고 다운로드.'
				},
				{
					motif: 'port',
					title: '에이전트가 띄운 서버 열기',
					text: 'Ctrl+B t를 누르고 포트를 입력하면 내 컴퓨터에서 열립니다.'
				}
			]
		},
		{
			name: '기본부터 안전',
			items: [
				{
					motif: 'vault',
					title: '암호화된 금고',
					text: '탭과 비밀 정보를 내 비밀번호로 봉인합니다.'
				},
				{
					motif: 'shield',
					title: '양자 내성',
					text: '금고와 백업에 양자 내성 암호를 씁니다.'
				},
				{
					motif: 'lock',
					title: '자리를 비우면 잠금',
					text: '5분 동안 입력이 없으면 잠깁니다. 에이전트는 계속 실행됩니다.'
				},
				{
					motif: 'cloud',
					title: '노트북을 잃어도 잃는 것 없음',
					text: '키와 탭을 암호화해 내 R2 버킷에 백업합니다.'
				},
				{
					motif: 'socket',
					title: '열린 포트 없음',
					text: '내 사용자 권한으로, 비공개 소켓에서 실행됩니다.'
				}
			]
		}
	]
};
