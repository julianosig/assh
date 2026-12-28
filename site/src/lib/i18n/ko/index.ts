import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const ko: Dictionary = {
	htmlLang: 'ko',
	ogLocale: 'ko_KR',
	languageName: '한국어',
	meta: {
		title: 'ASSH: 나와 내 에이전트를 위한, 그동안 없던 SSH 워크스페이스',
		description:
			'연결이 끊겨도 셸과 에이전트는 계속 실행됩니다. 서버마다 탭 하나, 서버에 바로 붙여 넣는 스크린숏, 키 하나로 여는 포트. 내 SSH 위에 만들었습니다. 서버에 root가 필요 없습니다.'
	},
	nav: {
		skip: '본문으로 건너뛰기',
		home: 'ASSH 홈',
		language: '언어'
	},
	hero: {
		title: '그동안 없던 SSH 워크스페이스',
		lead: '이제 ',
		emphasis: '나와 내 에이전트를 위해.',
		summary:
			'연결이 끊기면 세션도, 에이전트의 작업도 함께 사라집니다. 이제 그만. ASSH와 함께라면 셸과 에이전트가 돌아올 때까지 서버에서 계속 실행됩니다.',
		badges: [
			{ icon: 'license', strong: '오픈 소스', rest: 'MIT' },
			{ icon: 'terminal', strong: '내 OpenSSH', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: 'root 불필요', rest: '서버 측' }
		]
	},
	install: {
		heading: '설치',
		caption: 'macOS(Apple Silicon)와 Linux x86_64 · ~/.local/bin에 설치, sudo 불필요',
		source: 'GitHub에서 소스 보기',
		copy: '복사',
		copied: '복사됨',
		failed: '복사 실패'
	},
	features,
	footer: {
		product: '제품',
		developers: '개발자',
		project: '프로젝트',
		language: '언어',
		labels: {
			features: '기능',
			install: '설치',
			docs: '문서',
			releases: '릴리스',
			changelog: '변경 내역',
			repo: 'GitHub',
			license: 'MIT 라이선스',
			issues: '이슈'
		}
	}
};
