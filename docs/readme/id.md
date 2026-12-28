<p align="center">
  <img src="../../site/static/favicon.svg" width="80" height="80" alt="">
</p>

<h1 align="center">ASSH</h1>

<p align="center">
  <b>Workspace SSH yang dinanti, untuk Anda dan agen Anda.</b><br>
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

## Masalah yang diatasi

| Masalahnya | Dengan ASSH |
| --- | --- |
| Wi-Fi putus dan sesi mati, bersama pekerjaan agen Anda. | Shell dan agen tetap berjalan di server. Tab kembali ke posisi semula. |
| Sepuluh server, sepuluh agen, sepuluh jendela. | Satu jendela, satu tab untuk masing-masing. `Ctrl+B` lalu nomornya. |
| Agen Anda berjalan di server dan tidak bisa melihat screenshot Anda. | Salin lalu tekan `Ctrl+B` `p`: screenshot terkirim ke server dan path-nya muncul di prompt. |
| Agen Anda menjalankan server dev yang tidak bisa Anda buka. | Tekan `Ctrl+B` `t` dan ketik port-nya: port itu terbuka di komputer Anda. |
| `scp` setiap kali butuh file. | Tempel file dengan `Ctrl+B` `p`. Ambil kembali dengan `Ctrl+B` `g`. |
| Kunci tersebar di mana-mana, dan laptop yang bisa saja hilang. | Backup terenkripsi untuk kunci SSH dan pengaturan Anda, dan terkunci saat Anda pergi. |

Tanpa tmux, tanpa root, dan tidak ada yang perlu dikonfigurasi di server.

## Instalasi

```sh
curl -fsSL https://assh.space/install.sh | sh
```

macOS (Apple Silicon) atau Linux x86_64. Terpasang di `~/.local/bin`
tanpa sudo. Yang Anda perlukan hanya OpenSSH.

## Penggunaan

```sh
assh
```

Pilih server dari `~/.ssh/config` Anda dan tekan **Enter**. Pada kali
pertama, Anda memilih kata sandi yang melindungi tab yang tersimpan.

Di dalam sesi, tekan `Ctrl+B`, lepaskan, lalu:

| Tombol | Fungsinya |
| --- | --- |
| `d` | Kembali ke dashboard (sesi tetap berjalan) |
| `0`–`99` | Pindah ke tab itu |
| `p` | Tempel file atau screenshot ke server |
| `g` | Unduh file dari server |
| `t` | Buka port server di komputer Anda |
| `q` | Keluar (sesi tetap berjalan) |

Footer selalu menampilkan tombol yang bisa dipakai saat itu.

## Selengkapnya

- [Panduan](../guide.md): semua tombol, port, backup, dan pengaturan  
  Panduan lengkap tersedia dalam bahasa Inggris.
- [Catatan perubahan](../../CHANGELOG.md) · [Berkontribusi](../../CONTRIBUTING.md) · [Keamanan](../../SECURITY.md)

## Lisensi

[MIT](../../LICENSE)
