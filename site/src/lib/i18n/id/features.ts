import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in Indonesian. */
export const features: Dictionary['features'] = {
	eyebrow: 'SSH + ASSH',
	title: 'Tetap pakai SSH. Tambahkan yang tak pernah ia punya.',
	pause: 'Jeda',
	play: 'Putar',
	rows: [
		{
			name: 'Sesi dan server',
			items: [
				{
					motif: 'cycle',
					title: 'Sesi yang bertahan',
					text: 'SSH putus bersama Wi-Fi. ASSH menjaga shell tetap jalan dan mengembalikan tabnya.'
				},
				{
					motif: 'install',
					title: 'Tanpa pengaturan',
					text: 'Terpasang sendiri di server lewat SSH. Tanpa tmux, tanpa root.'
				},
				{
					motif: 'tabs',
					title: 'Semua server dalam tab',
					text: 'Satu jendela, tab bernomor: Ctrl+B lalu nomornya.'
				},
				{
					motif: 'gauge',
					title: 'Beban server real-time',
					text: 'CPU, memori, dan disk server Linux, langsung di footer.'
				},
				{
					motif: 'language',
					title: 'Inggris dan Portugis',
					text: 'Tekan l untuk berganti; pilihan Anda disimpan.'
				}
			]
		},
		{
			name: 'File dan port',
			items: [
				{
					motif: 'upload',
					title: 'Tempel file',
					text: 'Salin file, tekan Ctrl+B p: file sampai di server, path-nya sudah diketik.'
				},
				{
					motif: 'image',
					title: 'Tempel screenshot',
					text: 'Gambar di clipboard diunggah sebagai PNG.'
				},
				{
					motif: 'progress',
					title: 'Pantau sampai tiba',
					text: 'Bilah progres menunjukkan berapa yang sudah diterima server.'
				},
				{
					motif: 'folder',
					title: 'Jelajahi dan unduh',
					text: 'Ctrl+B g menelusuri folder server dan menyimpan file-nya.'
				},
				{
					motif: 'port',
					title: 'Port dengan satu tombol',
					text: 'Tekan t dan ketik port-nya; jika terpakai, pindah ke berikutnya.'
				},
				{
					motif: 'terminal',
					title: 'Terminal Anda tetap utuh',
					text: 'Warna, mouse, tautan, dan gambar lewat apa adanya.'
				}
			]
		},
		{
			name: 'Aman sejak awal',
			items: [
				{
					motif: 'vault',
					title: 'Brankas terenkripsi',
					text: 'Tab dan rahasia disegel dengan XChaCha20-Poly1305 dan Argon2id.'
				},
				{
					motif: 'shield',
					title: 'Pasca-kuantum',
					text: 'Pertukaran kunci OpenSSH 9+, dan brankas yang hanya memakai kunci simetris.'
				},
				{
					motif: 'lock',
					title: 'Terkunci sendiri',
					text: 'Setelah lima menit tanpa aktivitas. Sesi tetap berjalan.'
				},
				{
					motif: 'cloud',
					title: 'Backup terenkripsi',
					text: 'Disegel di mesin Anda sebelum dikirim ke Cloudflare R2.'
				},
				{
					motif: 'socket',
					title: 'Tanpa port terbuka',
					text: 'Agen mendengarkan di socket privat, sebagai user Anda.'
				}
			]
		}
	]
};
