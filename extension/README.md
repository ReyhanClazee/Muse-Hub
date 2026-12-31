# Muse Hub Bridge (extension browser)

Extension MV3 minimal: menghubungkan browser ke extension bridge lokal
Muse Hub (`http://127.0.0.1:<port>/health`) dengan token. Default mati,
izin hanya `activeTab` + `storage`, host hanya `127.0.0.1`, dan tidak
membaca cookie.

## Muat manual (Chrome/Edge/Brave)

1. Buka `chrome://extensions`, aktifkan **Developer mode**.
2. Klik **Load unpacked**, pilih folder `extension/` ini.
3. Di Muse Hub, aktifkan extension bridge, lalu catat port yang tampil.
4. Klik ikon extension, isi port + token bridge, tekan **Cek koneksi**.
   Status "terhubung" berarti token diterima Muse Hub.

Token berubah tiap sesi Muse Hub (acak, tidak disimpan di disk oleh
Muse Hub); bila Muse Hub dimulai ulang, isi token baru di popup.
