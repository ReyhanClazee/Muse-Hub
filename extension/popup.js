const portEl = document.getElementById("port");
const tokenEl = document.getElementById("token");
const statusEl = document.getElementById("status");

chrome.storage.local.get(["bridgePort", "bridgeToken"], (v) => {
  if (v.bridgePort) portEl.value = v.bridgePort;
  if (v.bridgeToken) tokenEl.value = v.bridgeToken;
});

document.getElementById("cek").addEventListener("click", async () => {
  const port = Number(portEl.value);
  const token = tokenEl.value.trim();
  if (!port || !token) {
    statusEl.textContent = "Status: isi port dan token dulu";
    return;
  }
  await chrome.storage.local.set({ bridgePort: port, bridgeToken: token });
  statusEl.textContent = "Status: mengecek…";
  try {
    const res = await fetch(`http://127.0.0.1:${port}/health`, {
      headers: { "x-muse-token": token },
    });
    const data = await res.json().catch(() => ({}));
    statusEl.textContent =
      res.ok && data.ok
        ? "Status: terhubung ke Muse Hub"
        : `Status: ditolak (HTTP ${res.status}), periksa token`;
  } catch {
    statusEl.textContent = "Status: tidak terhubung (bridge mati / port salah)";
  }
});
