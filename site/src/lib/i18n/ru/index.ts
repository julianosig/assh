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
		title: 'Рабочая среда для SSH,',
		lead: 'которой не хватало ',
		emphasis: 'вам и вашим агентам.',
		summary:
			'tmux держит живым один shell на одном сервере. ASSH держит каждую сессию на каждом сервере, сам переподключается, кладёт ваши скриншоты в промпт агента и открывает его порты на вашем компьютере. На сервер ничего ставить не нужно.',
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
