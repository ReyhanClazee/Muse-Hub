// Content script ini TIDAK didaftarkan di manifest dan tidak berjalan
// sendiri. Ia hanya disuntikkan popup (activeTab + chrome.scripting)
// saat pengguna menekan tombol "Lihat judul & alamat tab ini".
// Tidak membaca cookie dan tidak mengirim isi halaman ke jaringan:
// judul + alamat tab hanya dikirim ke popup ekstensi ini untuk
// ditampilkan ke pengguna, lalu selesai.
chrome.runtime.sendMessage({
  type: "pageInfo",
  title: document.title,
  url: location.href,
});
