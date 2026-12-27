import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const id: Dictionary = {
	htmlLang: 'id',
	ogLocale: 'id_ID',
	languageName: 'Bahasa Indonesia',
	meta: {
		title: 'ASSH: workspace SSH yang selama ini dinanti',
		description:
			'Dibangun di atas SSH Anda, bukan menggantikannya: sesi yang bertahan saat koneksi putus, file yang ditempel langsung ke server, dan port dengan satu tombol. Kunci yang sama, ~/.ssh/config yang sama. Tanpa root di server.'
	},
	nav: {
		skip: 'Langsung ke konten',
		home: 'Beranda ASSH',
		primary: 'Menu utama',
		features: 'Fitur',
		install: 'Instal',
		docs: 'Dokumentasi',
		language: 'Bahasa'
	},
	hero: {
		before: 'Inilah',
		accent: 'workspace SSH',
		lead: 'yang dinanti:',
		words: ['aman.', 'persisten.', 'pasca-kuantum.', 'open source.', 'gratis.'],
		summary:
			'Dibangun di atas SSH Anda, bukan menggantikannya. Kunci yang sama, ~/.ssh/config yang sama. Plus sesi yang bertahan, file yang tinggal ditempel, dan port dengan satu tombol.',
		badges: [
			{ icon: 'license', strong: 'Open source', rest: 'MIT' },
			{ icon: 'terminal', strong: 'OpenSSH Anda', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: 'Tanpa root', rest: 'di server' }
		]
	},
	install: {
		heading: 'Instal',
		caption: 'macOS (Apple Silicon) dan Linux x86_64 · terpasang di ~/.local/bin, tanpa sudo',
		source: 'Kode sumber di GitHub',
		copy: 'Salin',
		copied: 'Tersalin',
		failed: 'Gagal menyalin'
	},
	features,
	footer: {
		product: 'Produk',
		developers: 'Developer',
		project: 'Proyek',
		language: 'Bahasa',
		labels: {
			features: 'Fitur',
			install: 'Instal',
			docs: 'Dokumentasi',
			releases: 'Rilis',
			changelog: 'Catatan perubahan',
			repo: 'GitHub',
			license: 'Lisensi MIT',
			issues: 'Issues'
		}
	}
};
