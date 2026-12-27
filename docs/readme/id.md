<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>Workspace SSH yang selama ini dinanti.</b><br>
  Dibangun di atas SSH Anda, bukan menggantikannya.
</p>

<p align="center">
  <a href="https://assh.space/id">Situs web</a> ·
  <a href="../guide.md">Panduan</a> ·
  <a href="https://github.com/julianosig/assh/releases/latest">Unduh</a>
</p>

<p align="center">
  <a href="../../README.md">English</a> ·
  <a href="pt-BR.md">Português (Brasil)</a> ·
  <a href="es.md">Español</a> ·
  <a href="zh-CN.md">简体中文</a> ·
  <a href="hi.md">हिन्दी</a> ·
  <a href="fr.md">Français</a> ·
  <a href="de.md">Deutsch</a> ·
  <a href="ja.md">日本語</a> ·
  <a href="ru.md">Русский</a> ·
  Bahasa Indonesia ·
  <a href="ko.md">한국어</a>
</p>

## Instalasi

```sh
curl -fsSL https://assh.space/install.sh | sh
```

Berjalan di macOS (Apple Silicon) dan Linux x86_64. Terpasang di
`~/.local/bin` tanpa sudo dan memeriksa unduhan sebelum dipakai.
Yang Anda perlukan hanya OpenSSH.

## Penggunaan

```sh
assh
```

Pilih server dari `~/.ssh/config` Anda dan tekan **Enter**. Selesai:
pada kali pertama, ASSH memasang dirinya di server, tanpa root dan
tanpa perlu dikonfigurasi.

Saat pertama kali dijalankan, Anda memilih kata sandi. Kata sandi ini
melindungi tab yang tersimpan.

## Yang Anda dapatkan

- **Sesi yang bertahan.** Wi-Fi putus atau laptop tertidur, shell tetap
  berjalan. Tab kembali ke posisi terakhir Anda.
- **Semua server dalam tab.** Satu jendela untuk semuanya.
- **Tempel file dan gambar.** Salin file atau screenshot, dan langsung
  terkirim ke server.
- **Unduh lewat file browser.** Jelajahi folder server dan pilih file.
- **Port dengan satu tombol.** Tekan `t`, ketik port-nya, dan port itu
  terbuka di komputer Anda.
- **Aman sejak awal.** Brankas terenkripsi, terkunci setelah lima menit
  tanpa aktivitas, dan backup terenkripsi opsional.

## Tombol

Di dalam sesi, tekan `Ctrl+B`, lepaskan, lalu:

| Tombol    | Fungsinya                                  |
| --------- | ------------------------------------------ |
| `d`       | Kembali ke dashboard (sesi tetap berjalan) |
| `0`–`99`  | Pindah ke tab itu                          |
| `[` / `]` | Tab sebelumnya / berikutnya                |
| `p`       | Tempel file atau gambar ke server          |
| `g`       | Unduh file dari server                     |
| `t`       | Buka port server ini di komputer Anda      |
| `q`       | Keluar (sesi tetap berjalan)               |

Tidak perlu dihafal: footer selalu menampilkan tombol yang bisa dipakai
saat itu.

## Selengkapnya

- [Panduan](../guide.md): semua tombol, tunnel, backup, pengaturan, dan perintah  
  Panduan lengkap tersedia dalam bahasa Inggris.
- [Catatan perubahan](../../CHANGELOG.md) · [Berkontribusi](../../CONTRIBUTING.md) · [Keamanan](../../SECURITY.md)

## Lisensi

[MIT](../../LICENSE)
