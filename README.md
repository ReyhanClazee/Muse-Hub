<div align="center">

<img src="src-tauri/icons/icon.png" alt="Ikon Muse Hub" width="128" height="128">

# Muse Hub

**Semua akun Muse, satu tempat.**

Aplikasi Android dan Windows untuk mengelola beberapa akun Muse dalam satu tempat:
chat pribadi per akun, grup multi-akun, dan sesi login yang terpisah serta
terenkripsi di perangkat.

![Platform](https://img.shields.io/badge/platform-Android%20(arm64)%20%2B%20Windows%20(x64)-3DDC84)
![Versi](https://img.shields.io/badge/versi-0.9.30-blue)
![Lisensi](https://img.shields.io/badge/lisensi-Apache--2.0-blue)
![Status](https://img.shields.io/badge/status-pengembangan%20aktif-orange)

</div>

> **Status saat ini:** pengembangan aktif. Versi 0.9.30 menghadirkan desktop Windows Tahap 2 sebagai Pre-release, sementara Android tetap tersedia melalui rilis v0.9.28. Installer Windows belum code-signed dan belum diuji install di perangkat pengembang, jadi gunakan akun cadangan terlebih dahulu dan jangan langsung memakai akun utama.

## Unduh

- **Windows (x64), versi 0.9.30 (Pre-release):** [installer Muse Hub untuk Windows](https://github.com/ReyhanClazee/Muse-Hub/releases/tag/v0.9.30)
- **Android (arm64), versi 0.9.28:** [rilis Android Muse Hub](https://github.com/ReyhanClazee/Muse-Hub/releases/tag/v0.9.28)

> Installer Windows belum code-signed, sehingga Windows SmartScreen dapat menampilkan peringatan. Tes terlebih dahulu dengan akun cadangan, jangan langsung memakai akun utama. Pengembang belum menguji install versi desktop ini di perangkatnya sendiri.

## Desktop Windows (Tahap 2)

Versi desktop Windows 0.9.30 membawa pengalaman Muse Hub ke layar yang lebih lebar:

- **Tambah akun** dengan sesi login yang terpisah untuk setiap akun.
- **Grup multi-akun dengan 4 mode** untuk mengatur cara akun-akun menjawab.
- **Broadcast** untuk mengirim satu pesan ke beberapa akun sekaligus.
- **Aktivitas** untuk memantau proses yang sedang berjalan.
- **Beranda dengan persentase token yang jujur**, menampilkan sisa kuota apa adanya tanpa angka karangan.
- **Skill melalui chat** untuk memakai kemampuan tambahan langsung dari percakapan.
- **Keamanan yang secara bawaan mati** dan hanya aktif bila pengguna menyalakannya sendiri.

## Fitur

- **Banyak akun Muse, bebas ditambah** — nama, peran, avatar, dan warna
  tiap akun bisa diatur sendiri, tanpa preset peran.
- **Sesi terpisah per akun** — login tiap akun di ruang sesi WebView
  Multi-Profile tersendiri; cookie dan penyimpanan web tidak tercampur
  antar-akun.
- **Chat pribadi** — bubble rapat gaya aplikasi pesan modern, lampiran
  kamera/gambar/file, status kirim, dan coba lagi bila gagal.
- **Grup multi-akun** — mode diskusi paralel, estafet, dan komandan,
  dengan @mention ke semua atau akun tertentu.
- **Tugas** — daftar tugas aktif dan selesai dari data nyata aplikasi.
- **Kuota** — sisa kuota per akun dari data nyata; bila belum diketahui,
  ditampilkan apa adanya, tidak dikarang.
- **Kunci aplikasi opsional** — PIN 4–12 angka dan/atau sidik jari,
  bisa dinyalakan/dimatikan di Pengaturan.
- **Backup terenkripsi** — ekspor dan pulihkan data aplikasi dengan kata
  sandi (PBKDF2 + AES-256-GCM), tanpa cookie/token/sesi login.
- **Sapaan generik** — nama pengguna bisa diatur di Pengaturan;
  secara bawaan tidak memakai nama siapa pun.
- **Bahasa Indonesia, tema terang/gelap**, animasi halus yang menghormati
  pengaturan pengurangan animasi.

## Tangkapan layar

Tangkapan layar aplikasi akan ditambahkan setelah uji runtime di
perangkat selesai, supaya yang ditampilkan benar-benar hasil aplikasi
terbaru, bukan mockup.

## Keamanan & privasi

- Data akun, sesi, grup, dan riwayat chat disimpan **lokal di perangkat**
  dalam database terenkripsi AES-256-GCM; kunci data dibungkus kunci
  Android Keystore. Cookie fallback tersimpan terenkripsi, bukan teks
  biasa.
- Aplikasi **tidak meminta dan tidak menyimpan kata sandi Muse**; login
  dilakukan lewat alur resmi Muse di ruang sesi terpisah per akun.
- Pesan yang kamu kirim diteruskan ke Muse saat kamu menekan kirim —
  itu cara aplikasi ini bekerja. Di luar itu, tidak ada telemetri,
  iklan, sinkronisasi cloud, relay, atau remote control: modul-modul
  itu dihapus fisik dari kode, bukan sekadar dimatikan.
- Android Auto Backup dimatikan, jadi data aplikasi tidak ikut cadangan
  cloud. Konsekuensinya: ganti perangkat berarti login ulang.
- Kolom metadata tertentu (id dan pemilik record) masih tersimpan tanpa
  enkripsi di database lokal; isi payload-nya terenkripsi. Ini dicatat
  jujur sebagai batasan saat ini.
- PIN/biometrik adalah gerbang aplikasi, bukan pengikat kriptografis:
  kunci Keystore tidak auth-bound, jadi akses proses/root pada perangkat
  yang sudah terbuka dapat membaca vault tanpa PIN. Mengikat kunci ke
  autentikasi butuh redesign alur unlock (database dibuka setelah unlock)
  dan belum dilakukan.
- Tidak ada klaim "mustahil dibobol". Keamanan bergantung juga pada
  keamanan perangkat dan akun Muse kamu sendiri.

## Risiko protokol tidak resmi

Muse Hub berkomunikasi dengan Muse memakai protokol yang **tidak resmi**
(berbasis cookie sesi), bukan API publik yang didukung Meta. Protokol
itu bisa berubah atau diblokir sewaktu-waktu, dan penggunaan alat pihak
ketiga bisa berdampak pada akunmu. Gunakan dengan kesadaran risiko itu,
dan pertimbangkan memakai akun cadangan untuk pengujian.

## Membangun dari sumber

Prasyarat: Node.js 22+, Rust stable dengan target
`aarch64-linux-android`, JDK 17, Android SDK 36 + NDK, dan Tauri CLI 2.

```bash
npm install
npm run build            # frontend
npm run tauri -- android build --debug --target aarch64 --apk
```

APK debug arm64 dihasilkan di
`src-tauri/gen/android/app/build/outputs/apk/arm64/debug/`.
Package aplikasi: `com.clazepl.musehub` (minSdk 24, targetSdk 36).

Build rilis bertanda tangan membutuhkan keystore milikmu sendiri;
jangan pernah meng-commit keystore atau kata sandinya. Lihat
`.gitignore` dan `.env.example`.

### Tes

```bash
node scripts/test-chat-logic.mjs
rustc --test src-tauri/src/reply_text.rs -o /tmp/reply_text_test && /tmp/reply_text_test
rustc --test src-tauri/src/quota_sync.rs -o /tmp/quota_sync_test && /tmp/quota_sync_test
cargo check --manifest-path src-tauri/Cargo.toml --target aarch64-linux-android
```

## Struktur proyek

```text
src/                    Frontend TypeScript (semua layar, ikon SVG)
src-tauri/src/          Backend Rust (protokol Muse, sesi, enkripsi)
src-tauri/plugins/      Plugin Android Kotlin (sesi per akun, Keystore)
src-tauri/icons/        Ikon aplikasi (adaptive, legacy, monochrome)
src-tauri/gen/android/  Proyek Android (manifest, resource, Gradle)
scripts/                Sinkronisasi resource Android dan tes logika chat
```

## Kontribusi

Laporan bug dan usulan perbaikan diterima lewat issue. Untuk perubahan
kode: jaga perubahan sekecil mungkin, sertakan tes untuk logika baru,
jangan tambahkan telemetri/relay/sinkronisasi cloud, dan jangan pernah
meng-commit secret, cookie, token, atau keystore.

## Lisensi & atribusi

Muse Hub adalah karya turunan dari
[multi-agent-account-manager](https://github.com/ldjx7/multi-agent-account-manager),
dilisensikan di bawah **Apache License 2.0**. Teks lisensi lengkap ada di
[LICENSE](LICENSE) dan atribusi serta daftar perubahan ada di
[NOTICE](NOTICE). Nama, logo, dan sponsor penulis asli tidak dipakai.

Muse Hub bukan produk resmi Meta dan tidak berafiliasi dengan Meta.
