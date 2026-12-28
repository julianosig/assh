import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const id: Dictionary = {
	htmlLang: 'id',
	ogLocale: 'id_ID',
	languageName: 'Bahasa Indonesia',
	meta: {
		title: 'ASSH: workspace SSH yang dinanti, untuk Anda dan agen Anda',
		description:
			'Shell dan agen Anda tetap berjalan saat koneksi putus. Satu tab per server, screenshot ditempel langsung ke server, port dibuka dengan satu tombol. Dibangun di atas SSH Anda. Tanpa root di server.'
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
		title: 'Workspace SSH yang dinanti',
		lead: 'untuk ',
		emphasis: 'Anda dan agen Anda.',
		summary:
			'Wi-Fi putus, laptop tertidur: shell dan agen Anda tetap berjalan di server. Dibangun di atas SSH Anda, bukan menggantikannya.',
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
