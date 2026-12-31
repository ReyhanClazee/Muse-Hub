// Popup Muse Hub Bridge: menampilkan status jujur dari heartbeat
// background (mati / belum terhubung / terhubung), menerima tempelan
// port + token dari Muse Hub, dan satu aksi tab eksplisit pengguna.
// Popup tidak menghubungi jaringan sendiri; heartbeat milik background.

const portEl = document.getElementById("port");
const tokenEl = document.getElementById("token");
const statusEl = document.getElementById("status");
const detailEl = document.getElementById("detail");
const toggleBtn = document.getElementById("toggle");
const hapusBtn = document.getElementById("hapus-token");
const bacaTabBtn = document.getElementById("baca-tab");
const hasilTabEl = document.getElementById("hasil-tab");

let state = {
  enabled: false,
  bridgePort: null,
  bridgeToken: "",
  bridgeStatus: "mati",
  statusDetail: "",
  lastCheckAt: null,
};

function render() {
  const label = !state.enabled
    ? "Mati"
    : state.bridgeStatus === "terhubung"
      ? "Terhubung"
      : "Belum terhubung";
  statusEl.textContent = "Status: " + label;
  const parts = [];
  if (state.statusDetail) parts.push(state.statusDetail);
  if (!state.enabled && !state.statusDetail) {
    parts.push("Heartbeat mati; ekstensi tidak menghubungi Muse Hub.");
  }
  if (state.lastCheckAt) {
    parts.push(
      "Terakhir dicek " +
        new Date(state.lastCheckAt).toLocaleTimeString("id-ID") + "."
    );
  }
  detailEl.textContent = parts.join(" ");
  toggleBtn.textContent = state.enabled
    ? "Matikan heartbeat"
    : "Nyalakan heartbeat";
  hapusBtn.hidden = !state.bridgeToken;
  tokenEl.placeholder = state.bridgeToken
    ? "Token tersimpan — tempel untuk mengganti"
    : "Tempel token dari Muse Hub";
  if (document.activeElement !== portEl && state.bridgePort) {
    portEl.value = state.bridgePort;
  }
}

chrome.storage.onChanged.addListener((changes, area) => {
  if (area !== "local") return;
  for (const key of Object.keys(changes)) {
    state[key] = changes[key].newValue;
  }
  render();
});

(async () => {
  state = await chrome.storage.local.get(state);
  render();
  if (state.enabled) {
    // Popup dibuka pengguna dan heartbeat memang menyala: cek sekali
    // agar status yang tampil segar, bukan sisa menit lalu.
    await chrome.runtime.sendMessage({ type: "checkNow" }).catch(() => {});
  }
})();

toggleBtn.addEventListener("click", async () => {
  if (state.enabled) {
    toggleBtn.disabled = true;
    await chrome.runtime
      .sendMessage({ type: "setEnabled", enabled: false })
      .catch(() => {});
    toggleBtn.disabled = false;
    return;
  }
  const port = Number(portEl.value);
  const token = tokenEl.value.trim() || state.bridgeToken || "";
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    detailEl.textContent =
      "Port harus angka 1–65535, sesuai yang tampil di Muse Hub.";
    portEl.focus();
    return;
  }
  if (!token) {
    detailEl.textContent = "Tempel token dari Muse Hub dulu.";
    tokenEl.focus();
    return;
  }
  toggleBtn.disabled = true;
  await chrome.storage.local.set({ bridgePort: port, bridgeToken: token });
  tokenEl.value = "";
  await chrome.runtime
    .sendMessage({ type: "setEnabled", enabled: true })
    .catch(() => {});
  toggleBtn.disabled = false;
});

hapusBtn.addEventListener("click", async () => {
  if (state.enabled) {
    await chrome.runtime
      .sendMessage({ type: "setEnabled", enabled: false })
      .catch(() => {});
  }
  await chrome.storage.local.set({
    bridgeToken: "",
    statusDetail: "Token tersimpan sudah dihapus.",
  });
  tokenEl.value = "";
});

// Aksi tab eksplisit: content script hanya disuntikkan atas klik ini
// (izin activeTab dari membuka popup), hasilnya hanya tampil di sini.
let menungguInfoTab = false;

chrome.runtime.onMessage.addListener((msg) => {
  if (msg && msg.type === "pageInfo" && menungguInfoTab) {
    menungguInfoTab = false;
    hasilTabEl.textContent =
      (msg.title || "(tanpa judul)") + " — " + msg.url;
  }
});

bacaTabBtn.addEventListener("click", async () => {
  hasilTabEl.textContent = "Membaca judul tab ini…";
  try {
    const tabs = await chrome.tabs.query({
      active: true,
      currentWindow: true,
    });
    const tab = tabs[0];
    if (!tab || tab.id === undefined) throw new Error("tab tidak ditemukan");
    menungguInfoTab = true;
    await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      files: ["content.js"],
    });
    setTimeout(() => {
      if (menungguInfoTab) {
        menungguInfoTab = false;
        hasilTabEl.textContent = "Tidak ada balasan dari tab ini.";
      }
    }, 3000);
  } catch {
    menungguInfoTab = false;
    hasilTabEl.textContent =
      "Tidak bisa membaca tab ini (mis. halaman internal browser).";
  }
});
