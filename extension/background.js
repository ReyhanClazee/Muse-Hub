// Default mati: tidak ada polling/jaringan sampai pengguna membuka popup,
// mengisi port + token, dan menekan "Cek koneksi". Tidak membaca cookie.
chrome.runtime.onInstalled.addListener(() => {
  chrome.storage.local.set({ bridgeStatus: "mati" });
});
