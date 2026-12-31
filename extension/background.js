// Muse Hub Bridge — service worker.
// Default MATI: tidak ada jaringan/alarm sampai pengguna menyalakan
// heartbeat dari popup. Heartbeat = GET /health ke bridge loopback
// Muse Hub (kontrak src-tauri/src/tahap3.rs: bind 127.0.0.1 port acak,
// header x-muse-token). Token sekali pakai + kedaluwarsa 10 menit:
// balasan sukses {ok:true, service:"extension-bridge", nextToken,
// tokenExpiresAt} membawa token berikutnya yang wajib disimpan
// menggantikan token lama, kalau tidak heartbeat berikutnya 401.
// Token salah/kedaluwarsa/bekas -> 401, token dihapus. Tidak membaca
// cookie, tanpa telemetri, tanpa sync: token hanya di
// chrome.storage.local.

const ALARM = "muse-hub-heartbeat";
const PERIOD_MINUTES = 1; // batas minimum chrome.alarms

function getState() {
  return chrome.storage.local.get({
    enabled: false,
    bridgePort: null,
    bridgeToken: "",
    bridgeStatus: "mati", // "mati" | "belum-terhubung" | "terhubung"
    statusDetail: "",
    lastCheckAt: null,
  });
}

function setState(patch) {
  return chrome.storage.local.set(patch);
}

// Tulis hasil heartbeat hanya bila konfigurasi belum berubah di tengah
// jalan (pengguna mematikan/mengganti token saat fetch berjalan).
async function writeIfCurrent(snapshot, patch) {
  const now = await getState();
  if (!now.enabled || now.bridgeToken !== snapshot.bridgeToken) return false;
  await setState(patch);
  return true;
}

async function heartbeat() {
  const s = await getState();
  if (!s.enabled) return;
  const port = Number(s.bridgePort);
  if (!Number.isInteger(port) || port < 1 || port > 65535 || !s.bridgeToken) {
    await writeIfCurrent(s, {
      bridgeStatus: "belum-terhubung",
      statusDetail: "Port/token belum lengkap — isi dari Muse Hub di popup.",
      lastCheckAt: Date.now(),
    });
    return;
  }
  let res;
  try {
    res = await fetch("http://127.0.0.1:" + port + "/health", {
      method: "GET",
      headers: { "x-muse-token": s.bridgeToken },
      signal: AbortSignal.timeout(3000),
    });
  } catch {
    await writeIfCurrent(s, {
      bridgeStatus: "belum-terhubung",
      statusDetail:
        "Bridge tidak menjawab di 127.0.0.1:" + port +
        " — pastikan bridge Muse Hub menyala dan portnya sama. " +
        "Port dan token berganti tiap Muse Hub dimulai ulang.",
      lastCheckAt: Date.now(),
    });
    return;
  }
  if (res.status === 401) {
    // Token ditolak/kedaluwarsa: hapus token dan matikan heartbeat,
    // jangan mencoba lagi dengan token yang sama.
    const cleared = await writeIfCurrent(s, {
      enabled: false,
      bridgeToken: "",
      bridgeStatus: "mati",
      statusDetail:
        "Token ditolak atau kedaluwarsa dan sudah dihapus. " +
        "Tempel token baru dari Muse Hub untuk menyalakan lagi.",
      lastCheckAt: Date.now(),
    });
    if (cleared) await chrome.alarms.clear(ALARM);
    return;
  }
  const data = await res.json().catch(() => null);
  if (res.ok && data && data.ok === true && data.service === "extension-bridge") {
    // Token sekali pakai sudah hangus di backend; simpan nextToken
    // sebagai token berikutnya (tanpa ini heartbeat kedua pasti 401).
    const patch = {
      bridgeStatus: "terhubung",
      statusDetail: "",
      lastCheckAt: Date.now(),
    };
    if (typeof data.nextToken === "string" && data.nextToken) {
      patch.bridgeToken = data.nextToken;
    }
    await writeIfCurrent(s, patch);
  } else {
    await writeIfCurrent(s, {
      bridgeStatus: "belum-terhubung",
      statusDetail: "Balasan bridge tidak dikenal (HTTP " + res.status + ").",
      lastCheckAt: Date.now(),
    });
  }
}

async function setEnabled(enabled) {
  if (!enabled) {
    await chrome.alarms.clear(ALARM);
    await setState({ enabled: false, bridgeStatus: "mati", statusDetail: "" });
    return getState();
  }
  await setState({
    enabled: true,
    bridgeStatus: "belum-terhubung",
    statusDetail: "Mengecek koneksi…",
  });
  await chrome.alarms.create(ALARM, { periodInMinutes: PERIOD_MINUTES });
  await heartbeat();
  return getState();
}

chrome.runtime.onInstalled.addListener(async () => {
  const s = await chrome.storage.local.get(["enabled"]);
  if (s.enabled === undefined) {
    await setState({
      enabled: false,
      bridgeStatus: "mati",
      statusDetail: "",
      lastCheckAt: null,
    });
  }
});

chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === ALARM) heartbeat();
});

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (!msg || typeof msg.type !== "string") return;
  if (msg.type === "setEnabled") {
    setEnabled(Boolean(msg.enabled)).then(sendResponse);
    return true; // jawaban async
  }
  if (msg.type === "checkNow") {
    heartbeat().then(getState).then(sendResponse);
    return true;
  }
  // "pageInfo" dari content script ditangani popup; abaikan di sini.
});

// Service worker bangun lagi (mis. browser dimulai ulang): bila pengguna
// sebelumnya menyalakan heartbeat, pastikan alarmnya tetap ada. Bila
// mati, tidak melakukan apa pun dan tidak menyentuh jaringan.
(async () => {
  const s = await getState();
  if (s.enabled && !(await chrome.alarms.get(ALARM))) {
    await chrome.alarms.create(ALARM, { periodInMinutes: PERIOD_MINUTES });
  }
})();
