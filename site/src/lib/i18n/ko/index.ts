import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const ko: Dictionary = {
	htmlLang: 'ko',
	ogLocale: 'ko_KR',
	languageName: '한국어',
	meta: {
		title: 'ASSH: 그동안 없던 SSH 워크스페이스',
		description:
			'SSH를 대신하지 않고, 그 위에 만들었습니다. 연결이 끊겨도 살아남는 세션, 서버에 바로 붙여 넣는 파일, 키 하나로 여는 포트. 키도 ~/.ssh/config도 그대로. 서버에 root가 필요 없습니다.'
	},
	nav: {
		skip: '본문으로 건너뛰기',
		home: 'ASSH 홈',
		primary: '주 메뉴',
		features: '기능',
		install: '설치',
		docs: '문서',
		language: '언어'
	},
	hero: {
		before: '그동안 없던',
		accent: 'SSH 워크스페이스',
		lead: '게다가',
		words: ['안전.', '끊김 없음.', '양자 내성.', '오픈 소스.', '무료.'],
		summary:
			'SSH를 대신하지 않고, 그 위에 만들었습니다. 키도 ~/.ssh/config도 그대로. 여기에 살아남는 세션, 붙여 넣는 파일, 키 하나로 여는 포트까지.',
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
