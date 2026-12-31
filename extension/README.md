# Muse Hub Bridge (ekstensi browser)

Ekstensi Manifest V3 buatan sendiri yang menghubungkan browser ke
extension bridge lokal Muse Hub. **Default mati**: tidak ada jaringan,
alarm, atau content script yang berjalan sampai pengguna menyalakannya
dari popup. Tidak membaca cookie, tanpa telemetri, tanpa sync.

Target browser Chromium (Chrome/Edge/Brave). Firefox tidak didukung:
service worker MV3 di manifest ini bukan pola Firefox.

## Cara kerja singkat

- Bridge Muse Hub mendengarkan di `127.0.0.1` dengan **port acak** dan
  **token acak sekali pakai** (lihat `src-tauri/src/tahap3.rs`). Port dan
  token awal tampil di Muse Hub setelah bridge diaktifkan di sana.
- Heartbeat ekstensi adalah `GET http://127.0.0.1:<port>/health` dengan
  header `x-muse-token`. Token **sekali pakai** dan kedaluwarsa 10 menit:
  balasan sukses
  `{"ok":true,"service":"extension-bridge","nextToken":"...","tokenExpiresAt":...}`
  membawa token berikutnya, yang disimpan ekstensi menggantikan token lama
  agar heartbeat berikutnya tetap diterima. Token salah/kedaluwarsa/bekas
  dibalas HTTP 401.
- Heartbeat berjalan **tiap 1 menit** (batas minimum `chrome.alarms`)
  hanya selama pengguna menyalakannya di popup, plus satu cek saat
  dinyalakan dan saat popup dibuka dalam keadaan menyala.
- Status di popup jujur dari hasil cek terakhir, lengkap dengan jam
  terakhir dicek:
  - **Mati** — heartbeat tidak berjalan, ekstensi tidak menghubungi
    Muse Hub sama sekali.
  - **Belum terhubung** — heartbeat menyala tetapi bridge tidak
    menjawab / balasannya tidak dikenal.
  - **Terhubung** — cek terakhir diterima Muse Hub.
- Token disimpan hanya di `chrome.storage.local` perangkat ini (bukan
  sync). Bila token ditolak (401, mis. Muse Hub dimulai ulang sehingga
  port dan token berganti), token **dihapus otomatis** dan heartbeat
  dimatikan; tempel port + token baru untuk menyalakan lagi. Ada juga
  tombol **Hapus token tersimpan** dan **Matikan heartbeat** di popup.
- Tombol **Lihat judul & alamat tab ini** adalah satu-satunya aksi
  halaman: content script (`content.js`, tidak didaftarkan di manifest)
  hanya disuntikkan saat tombol itu ditekan, memakai izin `activeTab`.
  Hasilnya hanya tampil di popup — tidak dikirim ke Muse Hub atau
  jaringan mana pun (backend memang tidak punya endpoint untuk itu),
  dan cookie tidak dibaca.

## Izin (minimal)

| Izin | Alasan |
|---|---|
| `host_permissions: http://127.0.0.1/*` | Satu-satunya host yang boleh dihubungi: bridge loopback Muse Hub. Port acak, jadi port tidak dikunci di manifest. |
| `storage` | Menyimpan port, token, dan status di `chrome.storage.local`. |
| `alarms` | Heartbeat berkala dari service worker MV3. |
| `activeTab` | Akses tab aktif hanya sesudah pengguna membuka popup dan menekan tombol aksi tab. |
| `scripting` | Menyuntikkan `content.js` atas aksi eksplisit itu. Tanpa izin ini content script harus didaftarkan di manifest dan berjalan sendiri — itu yang dihindari. |

Tidak ada izin `cookies`, `tabs`, `history`, `<all_urls>`, dan tidak
ada `content_scripts` di manifest.

## Pasang lokal (muat unpacked)

1. Di Muse Hub, aktifkan **extension bridge**, lalu catat **port** dan
   **token** yang tampil.
2. Buka `chrome://extensions` (Edge: `edge://extensions`, Brave:
   `brave://extensions`), aktifkan **Developer mode**.
3. Klik **Load unpacked**, pilih folder `extension/` ini.
4. Klik ikon ekstensi **Muse Hub Bridge**, tempel port + token dari
   langkah 1, lalu tekan **Nyalakan heartbeat**.
5. Status **Terhubung** berarti token diterima Muse Hub. **Belum
   terhubung** berarti bridge mati, port salah, atau Muse Hub sudah
   dimulai ulang (port + token berganti) — ulangi dari langkah 1.

Untuk memperbarui setelah file diubah: buka halaman extensions dan klik
tombol reload pada kartu ekstensi. Untuk melepas: **Remove** di halaman
yang sama; token tersimpan ikut terhapus bersama data ekstensi.

## Batas jujur

- Token backend sekali pakai per heartbeat dan kedaluwarsa 10 menit
  bila tidak dipakai; ekstensi menyimpan `nextToken` dari tiap balasan
  sukses secara otomatis. Bila heartbeat berhenti lebih dari 10 menit
  (mis. browser ditutup), token tersimpan kedaluwarsa dan heartbeat
  berikutnya ditolak 401 — token dihapus, tempel token baru dari
  Muse Hub untuk menyalakan lagi.
- Koneksi loopback memakai HTTP polos (sesuai backend) dan hanya ke
  `127.0.0.1`; jangan tempel token ini ke tempat lain.
- Halaman internal browser (`chrome://…`, halaman ekstensi, Web Store)
  tidak bisa dibaca tombol aksi tab; popup akan bilang begitu.
- Status bisa basi sampai 1 menit di antara heartbeat; jam terakhir
  dicek selalu ditampilkan, dan membuka popup memicu cek segar bila
  heartbeat menyala.
- Belum ada ikon khusus; browser menampilkan ikon bawaan.
