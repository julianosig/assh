import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Indonesian: each one a pain it removes. */
export const features: Dictionary['features'] = {
	eyebrow: 'Masalah yang diatasi',
	title: 'Tetap pakai SSH. Tambahkan yang tak pernah ia punya.',
	pause: 'Jeda',
	play: 'Putar',
	rows: [
		{
			name: 'Saat koneksi putus',
			items: [
				{
					motif: 'cycle',
					title: 'Wi-Fi putus. Kerja jalan terus.',
					text: 'Shell dan agen tetap berjalan di server. Tab kembali ke posisi semula.'
				},
				{
					motif: 'tabs',
					title: 'Satu tab per agen',
					text: 'Semua server dan semua agen dalam satu jendela. Ctrl+B lalu nomornya.'
				},
				{
					motif: 'gauge',
					title: 'Lihat apa yang membebani server',
					text: 'CPU, memori, dan disk secara real-time di footer.'
				},
				{
					motif: 'install',
					title: 'Tanpa pengaturan',
					text: 'Tanpa tmux, tanpa root. ASSH memasang dirinya sendiri lewat SSH.'
				},
				{
					motif: 'terminal',
					title: 'Terminal Anda tetap utuh',
					text: 'Warna, mouse, tautan, dan gambar lewat apa adanya.'
				}
			]
		},
		{
			name: 'File dan port',
			items: [
				{
					motif: 'image',
					title: 'Tunjukkan screenshot ke agen',
					text: 'Salin, tekan Ctrl+B p. Path-nya langsung muncul di prompt.'
				},
				{
					motif: 'upload',
					title: 'Tempel file, lupakan scp',
					text: 'File yang disalin masuk ke server, path-nya sudah diketik.'
				},
				{
					motif: 'folder',
					title: 'Ambil file kembali',
					text: 'Ctrl+B g: jelajahi server lalu unduh.'
				},
				{
					motif: 'port',
					title: 'Buka yang dijalankan agen',
					text: 'Tekan Ctrl+B t dan port-nya: langsung terbuka di komputer Anda.'
				}
			]
		},
		{
			name: 'Aman sejak awal',
			items: [
				{
					motif: 'vault',
					title: 'Brankas terenkripsi',
					text: 'Tab dan rahasia disegel dengan kata sandi Anda.'
				},
				{
					motif: 'shield',
					title: 'Pasca-kuantum',
					text: 'Brankas dan backup memakai enkripsi tahan kuantum.'
				},
				{
					motif: 'lock',
					title: 'Terkunci saat Anda pergi',
					text: 'Setelah lima menit tanpa aktivitas. Agen Anda tetap berjalan.'
				},
				{
					motif: 'cloud',
					title: 'Laptop hilang, data tetap aman',
					text: 'Backup terenkripsi untuk kunci dan tab di bucket R2 Anda.'
				},
				{
					motif: 'socket',
					title: 'Tanpa port terbuka',
					text: 'Berjalan sebagai user Anda, di socket privat.'
				}
			]
		}
	]
};
