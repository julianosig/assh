import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const ru: Dictionary = {
	htmlLang: 'ru',
	ogLocale: 'ru_RU',
	languageName: 'Русский',
	meta: {
		title: 'ASSH: рабочая среда для SSH, которой не хватало вам и вашим агентам',
		description:
			'Ваши shell-сессии и агенты продолжают работать, когда обрывается связь. Вкладка на каждый сервер, скриншоты прямо на сервер, порты одной клавишей. Работает поверх вашего SSH. Без root на серверах.'
	},
	nav: {
		skip: 'Перейти к содержимому',
		home: 'ASSH, главная',
		language: 'Язык'
	},
	hero: {
		headline: [
			{ text: 'Зашифрованная ', mark: false },
			{ text: 'SSH-среда для агентов', mark: true }
		],
		summary:
			'Вставляйте скриншоты прямо в агентов на ваших серверах. Связь оборвалась, а они продолжают работать.',
		badges: [
			{ icon: 'license', strong: 'Открытый код', rest: 'MIT' },
			{ icon: 'terminal', strong: 'Ваш OpenSSH', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: 'Без root', rest: 'на серверах' }
		]
	},
	install: {
		heading: 'Установка',
		caption: 'macOS (Apple Silicon) и Linux x86_64 · ставится в ~/.local/bin, без sudo',
		source: 'Исходники на GitHub',
		copy: 'Копировать',
		copied: 'Скопировано',
		failed: 'Не скопировалось'
	},
	features,
	footer: {
		product: 'Продукт',
		developers: 'Разработчикам',
		project: 'Проект',
		language: 'Язык',
		labels: {
			features: 'Возможности',
			install: 'Установка',
			docs: 'Документация',
			releases: 'Релизы',
			changelog: 'Изменения',
			repo: 'GitHub',
			license: 'Лицензия MIT',
			issues: 'Задачи'
		}
	}
};
