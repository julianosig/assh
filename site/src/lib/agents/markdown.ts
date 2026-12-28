import type { Facts } from './facts.ts';

/** The page as Markdown: what an agent reads instead of the HTML. */
export function markdown(f: Facts): string {
	const features = f.features.flatMap(({ group, items }) => [
		`### ${group}`,
		'',
		...items.map(({ title, text }) => `- **${title}** ${text}`),
		''
	]);
	return [
		`# ${f.title}`,
		'',
		`> ${f.summary}`,
		'',
		'## Install',
		'',
		'```sh',
		f.install.command,
		'```',
		'',
		f.install.systems,
		'',
		'## Features',
		'',
		...features,
		'## Links',
		'',
		...Object.entries(f.links).map(([name, url]) => `- [${name}](${url})`),
		'',
		'## Languages',
		'',
		...f.languages.map(
			({ language, page, markdown }) => `- [${language}](${page}) ([Markdown](${markdown}))`
		),
		''
	].join('\n');
}
