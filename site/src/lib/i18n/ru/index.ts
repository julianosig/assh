import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const ru: Dictionary = {
	htmlLang: 'ru',
	ogLocale: 'ru_RU',
	languageName: 'Русский',
	meta: {
		title: 'ASSH: рабочая среда для SSH, которой не хватало',
		description:
			'Работает поверх вашего SSH, а не вместо него: сессии переживают обрывы связи, файлы вставляются прямо на сервер, порты открываются одной клавишей. Те же ключи, тот же ~/.ssh/config. Без root на серверах.'
	},
	nav: {
		skip: 'Перейти к содержимому',
		home: 'ASSH, главная',
		primary: 'Основное меню',
		features: 'Возможности',
		install: 'Установка',
		docs: 'Документация',
		language: 'Язык'
	},
	hero: {
		before: 'Рабочая среда',
		accent: 'для SSH,',
		lead: 'которой не хватало:',
		words: ['безопасная.', 'непрерывная.', 'постквантовая.', 'open source.', 'бесплатная.'],
		summary:
			'Работает поверх вашего SSH, а не вместо него. Те же ключи, тот же ~/.ssh/config. А ещё живучие сессии, вставка файлов и порты одной клавишей.',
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
