// Tahap 3 backend: computer use (gerbang approval), extension bridge,
// remote access, backup otomatis. Tahap 4 menambah catatan lokal
// terenkripsi AES-GCM dengan kunci aplikasi yang sama (secure.rs).
// Tahap 5: aksi computer-use sekali pakai + kedaluwarsa, token bridge
// sekali pakai/berputar + heartbeat, remote pairing sekali pakai dengan
// persetujuan eksplisit tuan rumah (LAN saja, bukan internet publik).
// Semua default MATI dan tidak hidup lagi sendiri sesudah restart;
// token/kode hanya di memori (hash untuk verifikasi), tidak persisten.
// Timestamp = epoch ms (konvensi createdAtMs di frontend).
use crate::secure::{decrypt_text_aad, encrypt_text_aad, DataKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const AUDIT_CAP: usize = 100;
const PENDING_CAP: usize = 20;
const HISTORY_CAP: usize = 20;
const DETAIL_MAX: usize = 500;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
// Batas umur (ms): aksi pending, token bridge, kode pairing, permintaan
// remote, sesi remote, kesegaran heartbeat bridge.
const ACTION_TTL_MS: u64 = 5 * 60 * 1000;
const BRIDGE_TOKEN_TTL_MS: u64 = 10 * 60 * 1000;
const HEARTBEAT_FRESH_MS: u64 = 30 * 1000;
const PAIRING_CODE_TTL_MS: u64 = 5 * 60 * 1000;
const REMOTE_REQUEST_TTL_MS: u64 = 5 * 60 * 1000;
const REMOTE_SESSION_TTL_MS: u64 = 30 * 60 * 1000;
const PAIRING_MAX_FAILURES: u32 = 5;
const REMOTE_CAP: usize = 20;

fn now_ms() -> u64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map(|d| d.as_millis() as u64)
    .unwrap_or(0)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
  m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- tipe kontrak (camelCase persis) ----------
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PendingAction {
  pub id: String,
  pub kind: String,
  pub detail: String,
  pub created_at: u64,
  // Aksi basi (lewat ini) tidak bisa disetujui; 0 = data lama = basi.
  #[serde(default)]
  pub expires_at: u64,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
  pub id: String,
  pub kind: String,
  pub detail: String,
  pub decision: String,
  pub at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputerUseStatus {
  pub enabled: bool,
  pub platform_supported: bool,
  pub pending: Vec<PendingAction>,
  pub audit: Vec<AuditEntry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionBridgeStatus {
  pub enabled: bool,
  pub listening: bool,
  pub port: Option<u16>,
  pub token_hint: Option<String>,
  // Token penuh hanya di memori + UI lokal sesudah unlock, tidak persisten.
  // Sekali pakai: sesudah dipakai token berputar, nilai ini yang baru;
  // token berikutnya juga dikirim ke ekstensi di balasan heartbeat
  // sukses (nextToken) agar ekstensi bisa melanjutkan tanpa tempel ulang.
  pub token: Option<String>,
  pub token_expires_at: Option<u64>,
  // Terhubung jujur: heartbeat terakhir masih segar (<=30 dtk).
  pub connected: bool,
  pub last_seen_at: Option<u64>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RemoteRequestStatus {
  pub id: String,
  pub device_name: String,
  pub requested_at: u64,
  pub expires_at: u64,
  // "menunggu" | "disetujui" | "ditolak" | "dicabut" | "kedaluwarsa"
  pub state: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSessionStatus {
  pub id: String,
  pub device_name: String,
  pub started_at: u64,
  pub expires_at: u64,
  pub last_seen_at: Option<u64>,
  pub active: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteAccessStatus {
  pub enabled: bool,
  pub listening: bool,
  pub address: Option<String>,
  // Kompatibilitas bentuk lama: remote tidak lagi memakai token statis,
  // selalu None. Akses lewat kode pairing + persetujuan tuan rumah.
  pub token: Option<String>,
  // Jujur: hanya LAN/loopback, belum internet publik, tanpa port publik.
  pub scope: String,
  // Kode pairing aktif hanya untuk UI tuan rumah lokal; None bila belum
  // dibuat / sudah dipakai / kedaluwarsa.
  pub pairing_code: Option<String>,
  pub pairing_code_expires_at: Option<u64>,
  pub requests: Vec<RemoteRequestStatus>,
  pub sessions: Vec<RemoteSessionStatus>,
  pub active_session: bool,
}

// Hasil sisi tamu sesudah POST /pair ke tuan rumah LAN. state jujur dari
// tuan rumah ("menunggu" = belum disetujui, belum ada sesi). Guest token
// dari tuan rumah tidak disimpan/dikembalikan: polling status lanjutan
// dari sisi tamu belum tersedia, persetujuan terlihat di tuan rumah.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RemoteJoinResult {
  pub ok: bool,
  pub state: String,
  pub request_id: Option<String>,
  pub address: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BackupHistoryEntry {
  pub at: u64,
  pub ok: bool,
  pub detail: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupAutoStatus {
  pub enabled: bool,
  pub jadwal: String,
  // Hanya terisi bila backup benar-benar pernah dibuat; percobaan yang
  // menunggu kata sandi tidak mengisi ini.
  pub last_run_at: Option<u64>,
  pub next_run_at: Option<u64>,
  // Jatuh tempo tetapi kata sandi backup tidak disimpan: backup belum
  // dibuat, menunggu pengguna membuat backup manual berkata sandi.
  pub waiting_password: bool,
  pub history: Vec<BackupHistoryEntry>,
}

// ---------- catatan lokal (Tahap 4) ----------
pub const NOTE_MAX_COUNT: usize = 200;
pub const NOTE_MAX_TITLE: usize = 120;
pub const NOTE_MAX_BODY: usize = 20_000;
const NOTES_AAD: &str = "catatan-lokal";

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Catatan {
  pub id: String,
  pub judul: String,
  pub isi: String,
  pub pin: bool,
  pub created_at: u64,
  pub updated_at: u64,
}

// ---------- state persisten ----------
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Persisted {
  computer_enabled: bool,
  pending: Vec<PendingAction>,
  audit: Vec<AuditEntry>,
  bridge_enabled: bool,
  remote_enabled: bool,
  backup_enabled: bool,
  backup_jadwal: String, // "harian" | "mingguan"
  backup_last_run_at: Option<u64>,
  backup_waiting_at: Option<u64>,
  backup_history: Vec<BackupHistoryEntry>,
}

struct Server {
  port: u16,
  address: String,
  stop: Arc<AtomicBool>,
}

// State bridge yang dibagi thread server loopback: token sekali pakai.
#[derive(Default)]
struct BridgeShared {
  token: String,
  token_hash: String,
  token_expires_at: u64,
  last_seen_at: Option<u64>,
}

struct RemoteEntry {
  id: String,
  device_name: String,
  guest_token_hash: String,
  requested_at: u64,
  request_expires_at: u64,
  state: String,
  started_at: Option<u64>,
  session_expires_at: Option<u64>,
  last_seen_at: Option<u64>,
}

// State remote yang dibagi thread server LAN: kode pairing + permintaan/sesi.
#[derive(Default)]
struct RemoteShared {
  code: Option<String>,
  code_hash: Option<String>,
  code_expires_at: u64,
  code_failures: u32,
  entries: Vec<RemoteEntry>,
}

struct Inner {
  p: Persisted,
  bridge: Option<Server>,
  remote: Option<Server>,
}

pub struct Tahap3State {
  inner: Mutex<Inner>,
  bridge_shared: Arc<Mutex<BridgeShared>>,
  remote_shared: Arc<Mutex<RemoteShared>>,
  path: PathBuf,
  notes_path: PathBuf,
  data_key: DataKey,
}

impl Tahap3State {
  pub fn new(app_data_dir: PathBuf, data_key: DataKey) -> Arc<Self> {
    let path = app_data_dir.join("tahap3-state.json");
    let notes_path = app_data_dir.join("catatan-terenkripsi.json");
    let mut p: Persisted = std::fs::read_to_string(&path)
      .ok()
      .and_then(|raw| serde_json::from_str(&raw).ok())
      .unwrap_or_default();
    if p.backup_jadwal != "mingguan" {
      p.backup_jadwal = "harian".to_string();
    }
    p.audit.truncate(AUDIT_CAP);
    // Default MATI sesudah restart: computer use/bridge/remote tidak hidup
    // lagi sendiri, antrean aksi lama dibuang (basi). Pengguna mengaktifkan
    // ulang secara eksplisit tiap sesi aplikasi.
    p.computer_enabled = false;
    p.bridge_enabled = false;
    p.remote_enabled = false;
    p.pending.clear();
    let state = Arc::new(Self {
      inner: Mutex::new(Inner { p, bridge: None, remote: None }),
      bridge_shared: Arc::new(Mutex::new(BridgeShared::default())),
      remote_shared: Arc::new(Mutex::new(RemoteShared::default())),
      path,
      notes_path,
      data_key,
    });
    state.check_backup_due();
    // Penjadwal backup: cek berkala; tanpa kata sandi tersimpan hasilnya
    // jujur "menunggu kata sandi backup" (lihat check_backup_due).
    let weak = Arc::downgrade(&state);
    std::thread::spawn(move || loop {
      std::thread::sleep(Duration::from_secs(60));
      match weak.upgrade() {
        Some(s) => s.check_backup_due(),
        None => break,
      }
    });
    state
  }

  fn save(&self, p: &Persisted) {
    if let Some(parent) = self.path.parent() {
      let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(raw) = serde_json::to_string(p) {
      let tmp = self.path.with_extension("json.tmp");
      if std::fs::write(&tmp, raw).is_ok() {
        let _ = std::fs::rename(&tmp, &self.path);
      }
    }
  }

  fn audit(p: &mut Persisted, kind: &str, detail: &str, decision: &str) {
    p.audit.push(AuditEntry {
      id: uuid::Uuid::new_v4().to_string(),
      kind: kind.to_string(),
      detail: detail.to_string(),
      decision: decision.to_string(),
      at: now_ms(),
    });
    if p.audit.len() > AUDIT_CAP {
      let excess = p.audit.len() - AUDIT_CAP;
      p.audit.drain(..excess);
    }
  }

  // ---------- computer use ----------
  // Buang aksi basi + audit tiap yang kedaluwarsa. Dipanggil sambil inner
  // terkunci; mengembalikan true bila ada perubahan untuk disimpan.
  fn prune_expired(p: &mut Persisted, now: u64) -> bool {
    let mut changed = false;
    let mut i = 0;
    while i < p.pending.len() {
      if now >= p.pending[i].expires_at {
        let a = p.pending.remove(i);
        Self::audit(p, &a.kind, &a.detail, "kedaluwarsa");
        changed = true;
      } else {
        i += 1;
      }
    }
    changed
  }

  fn computer_status(&self) -> ComputerUseStatus {
    let mut g = lock(&self.inner);
    if Self::prune_expired(&mut g.p, now_ms()) {
      self.save(&g.p);
    }
    ComputerUseStatus {
      enabled: g.p.computer_enabled,
      platform_supported: cfg!(target_os = "windows"),
      pending: g.p.pending.clone(),
      audit: g.p.audit.clone(),
    }
  }

  fn set_computer_enabled(&self, enabled: bool) -> ComputerUseStatus {
    let mut g = lock(&self.inner);
    g.p.computer_enabled = enabled;
    if !enabled {
      g.p.pending.clear();
    }
    Self::audit(&mut g.p, "computer_use", "", if enabled { "diaktifkan" } else { "dimatikan" });
    self.save(&g.p);
    drop(g);
    self.computer_status()
  }

  fn request(&self, kind: &str, detail: &str) -> Result<ComputerUseStatus, String> {
    self.request_at(kind, detail, now_ms())
  }

  fn request_at(&self, kind: &str, detail: &str, now: u64) -> Result<ComputerUseStatus, String> {
    validate_request(kind, detail)?;
    let mut g = lock(&self.inner);
    if !g.p.computer_enabled {
      return Err("Computer use mati; aktifkan dulu sebelum meminta aksi".to_string());
    }
    Self::prune_expired(&mut g.p, now);
    if g.p.pending.len() >= PENDING_CAP {
      return Err("Antrean aksi penuh; putuskan aksi yang menunggu dulu".to_string());
    }
    g.p.pending.push(PendingAction {
      id: uuid::Uuid::new_v4().to_string(),
      kind: kind.to_string(),
      detail: detail.trim().to_string(),
      created_at: now,
      expires_at: now + ACTION_TTL_MS,
    });
    self.save(&g.p);
    drop(g);
    Ok(self.computer_status())
  }

  fn resolve(&self, id: &str, approve: bool) -> Result<ComputerUseStatus, String> {
    self.resolve_at(id, approve, now_ms())
  }

  // Sekali pakai: aksi dikeluarkan dari antrean sebelum keputusan apa pun,
  // jadi resolve kedua untuk id yang sama selalu gagal. Aksi basi tidak
  // bisa disetujui/ditolak sebagai keputusan segar: diaudit kedaluwarsa.
  fn resolve_at(&self, id: &str, approve: bool, now: u64) -> Result<ComputerUseStatus, String> {
    let (action, enabled) = {
      let mut g = lock(&self.inner);
      let pos = g
        .p
        .pending
        .iter()
        .position(|a| a.id == id)
        .ok_or_else(|| "Aksi tidak ditemukan di antrean".to_string())?;
      let action = g.p.pending.remove(pos);
      if now >= action.expires_at {
        Self::audit(&mut g.p, &action.kind, &action.detail, "kedaluwarsa");
        self.save(&g.p);
        return Err("Aksi sudah kedaluwarsa dan tidak dijalankan; minta aksi baru".to_string());
      }
      (action, g.p.computer_enabled)
    };
    let decision = if !approve {
      "ditolak".to_string()
    } else if !enabled {
      "ditolak: computer use mati".to_string()
    } else if !cfg!(target_os = "windows") {
      "tidak didukung di platform ini".to_string()
    } else {
      match execute_windows(&action.kind, &action.detail) {
        Ok(()) => "dijalankan".to_string(),
        Err(e) => format!("gagal: {e}"),
      }
    };
    let mut g = lock(&self.inner);
    Self::audit(&mut g.p, &action.kind, &action.detail, &decision);
    self.save(&g.p);
    drop(g);
    Ok(self.computer_status())
  }

  // Kill switch: matikan + kosongkan antrean, diaudit dengan jumlah dibuang.
  fn kill(&self) -> ComputerUseStatus {
    let mut g = lock(&self.inner);
    g.p.computer_enabled = false;
    let dibuang = g.p.pending.len();
    g.p.pending.clear();
    Self::audit(&mut g.p, "kill", &format!("{dibuang} aksi dibuang"), "dimatikan");
    self.save(&g.p);
    drop(g);
    self.computer_status()
  }

  // ---------- extension bridge (loopback saja) ----------
  fn bridge_status(&self) -> ExtensionBridgeStatus {
    self.bridge_status_at(now_ms())
  }

  fn bridge_status_at(&self, now: u64) -> ExtensionBridgeStatus {
    let g = lock(&self.inner);
    let listening = g.bridge.is_some();
    let sh = lock(&self.bridge_shared);
    ExtensionBridgeStatus {
      enabled: g.p.bridge_enabled,
      listening,
      port: g.bridge.as_ref().map(|s| s.port),
      token_hint: listening.then(|| sh.token[sh.token.len().saturating_sub(4)..].to_string()),
      token: listening.then(|| sh.token.clone()),
      token_expires_at: listening.then_some(sh.token_expires_at),
      connected: listening
        && sh.last_seen_at.is_some_and(|t| now.saturating_sub(t) <= HEARTBEAT_FRESH_MS),
      last_seen_at: sh.last_seen_at,
    }
  }

  fn set_bridge(&self, enabled: bool) -> Result<ExtensionBridgeStatus, String> {
    let mut g = lock(&self.inner);
    if enabled && g.bridge.is_none() {
      rotate_bridge_token(&mut lock(&self.bridge_shared), now_ms());
      g.bridge = Some(start_bridge_server(Arc::clone(&self.bridge_shared))?);
    }
    if !enabled {
      if let Some(s) = g.bridge.take() {
        s.stop.store(true, Ordering::SeqCst);
      }
      // Token lama langsung tidak berlaku; heartbeat dibersihkan.
      *lock(&self.bridge_shared) = BridgeShared::default();
    }
    g.p.bridge_enabled = enabled && g.bridge.is_some();
    let decision = if g.p.bridge_enabled { "diaktifkan" } else { "dimatikan" };
    Self::audit(&mut g.p, "extension_bridge", "", decision);
    self.save(&g.p);
    drop(g);
    Ok(self.bridge_status())
  }

  fn rotate_bridge(&self) -> Result<ExtensionBridgeStatus, String> {
    {
      let g = lock(&self.inner);
      if g.bridge.is_none() {
        return Err("Extension bridge mati; aktifkan dulu".to_string());
      }
    }
    rotate_bridge_token(&mut lock(&self.bridge_shared), now_ms());
    Ok(self.bridge_status())
  }

  // ---------- remote (LAN saja, pairing + persetujuan tuan rumah) ----------
  fn remote_status(&self) -> RemoteAccessStatus {
    self.remote_status_at(now_ms())
  }

  fn remote_status_at(&self, now: u64) -> RemoteAccessStatus {
    let g = lock(&self.inner);
    let listening = g.remote.is_some();
    let mut sh = lock(&self.remote_shared);
    prune_remote(&mut sh, now);
    let requests = sh
      .entries
      .iter()
      .filter(|e| e.state == "menunggu")
      .map(|e| RemoteRequestStatus {
        id: e.id.clone(),
        device_name: e.device_name.clone(),
        requested_at: e.requested_at,
        expires_at: e.request_expires_at,
        state: e.state.clone(),
      })
      .collect();
    let sessions: Vec<RemoteSessionStatus> = sh
      .entries
      .iter()
      .filter(|e| e.state == "disetujui")
      .map(|e| RemoteSessionStatus {
        id: e.id.clone(),
        device_name: e.device_name.clone(),
        started_at: e.started_at.unwrap_or(e.requested_at),
        expires_at: e.session_expires_at.unwrap_or(0),
        last_seen_at: e.last_seen_at,
        active: e.session_expires_at.is_some_and(|x| now < x),
      })
      .collect();
    RemoteAccessStatus {
      enabled: g.p.remote_enabled,
      listening,
      address: g.remote.as_ref().map(|s| s.address.clone()),
      token: None,
      scope: "lan".to_string(),
      pairing_code: if listening { sh.code.clone() } else { None },
      pairing_code_expires_at: (listening && sh.code.is_some()).then_some(sh.code_expires_at),
      requests,
      active_session: sessions.iter().any(|s| s.active),
      sessions,
    }
  }

  fn set_remote(&self, enabled: bool) -> Result<RemoteAccessStatus, String> {
    let mut g = lock(&self.inner);
    if enabled && g.remote.is_none() {
      // LAN saja (bind antarmuka lokal, port acak), bukan internet publik:
      // tidak ada port forwarding/relay. Tanpa TLS di LAN tepercaya;
      // shortcut: naikkan ke TLS sebelum dipakai di jaringan tidak tepercaya.
      *lock(&self.remote_shared) = RemoteShared::default();
      g.remote = Some(start_remote_server(Arc::clone(&self.remote_shared))?);
    }
    if !enabled {
      if let Some(s) = g.remote.take() {
        s.stop.store(true, Ordering::SeqCst);
      }
      // Matikan = kode, permintaan, dan sesi aktif semua dicabut.
      *lock(&self.remote_shared) = RemoteShared::default();
    }
    g.p.remote_enabled = enabled && g.remote.is_some();
    let decision = if g.p.remote_enabled { "diaktifkan" } else { "dimatikan" };
    Self::audit(&mut g.p, "remote", "", decision);
    self.save(&g.p);
    drop(g);
    Ok(self.remote_status())
  }

  fn remote_create_code(&self) -> Result<RemoteAccessStatus, String> {
    self.remote_create_code_at(now_ms())
  }

  fn remote_create_code_at(&self, now: u64) -> Result<RemoteAccessStatus, String> {
    {
      let g = lock(&self.inner);
      if g.remote.is_none() {
        return Err("Remote mati; aktifkan dulu sebelum membuat kode pairing".to_string());
      }
    }
    let mut sh = lock(&self.remote_shared);
    // Kode baru menggantikan yang lama (yang lama langsung tidak berlaku).
    let code = uuid::Uuid::new_v4().simple().to_string()[..8].to_ascii_uppercase();
    sh.code_hash = Some(hash_hex(&code));
    sh.code = Some(code);
    sh.code_expires_at = now + PAIRING_CODE_TTL_MS;
    sh.code_failures = 0;
    drop(sh);
    Ok(self.remote_status_at(now))
  }

  fn remote_requests(&self) -> Vec<RemoteRequestStatus> {
    self.remote_status().requests
  }

  fn remote_resolve(&self, id: &str, approve: bool) -> Result<RemoteAccessStatus, String> {
    self.remote_resolve_at(id, approve, now_ms())
  }

  // Tuan rumah wajib setuju eksplisit tiap sesi; tanpa ini tidak ada sesi.
  fn remote_resolve_at(
    &self,
    id: &str,
    approve: bool,
    now: u64,
  ) -> Result<RemoteAccessStatus, String> {
    let device = {
      let mut sh = lock(&self.remote_shared);
      prune_remote(&mut sh, now);
      let e = sh
        .entries
        .iter_mut()
        .find(|e| e.id == id)
        .ok_or_else(|| "Permintaan remote tidak ditemukan".to_string())?;
      if e.state != "menunggu" {
        return Err(format!("Permintaan sudah berstatus {}", e.state));
      }
      if approve {
        e.state = "disetujui".to_string();
        e.started_at = Some(now);
        e.session_expires_at = Some(now + REMOTE_SESSION_TTL_MS);
      } else {
        e.state = "ditolak".to_string();
      }
      e.device_name.clone()
    };
    let mut g = lock(&self.inner);
    Self::audit(
      &mut g.p,
      "remote",
      &device,
      if approve { "sesi disetujui" } else { "sesi ditolak" },
    );
    self.save(&g.p);
    drop(g);
    Ok(self.remote_status_at(now))
  }

  fn remote_revoke(&self, id: &str) -> Result<RemoteAccessStatus, String> {
    self.remote_revoke_at(id, now_ms())
  }

  fn remote_revoke_at(&self, id: &str, now: u64) -> Result<RemoteAccessStatus, String> {
    let device = {
      let mut sh = lock(&self.remote_shared);
      prune_remote(&mut sh, now);
      let e = sh
        .entries
        .iter_mut()
        .find(|e| e.id == id)
        .ok_or_else(|| "Sesi remote tidak ditemukan".to_string())?;
      if e.state != "disetujui" {
        return Err(format!("Tidak ada sesi aktif berstatus {}", e.state));
      }
      e.state = "dicabut".to_string();
      e.device_name.clone()
    };
    let mut g = lock(&self.inner);
    Self::audit(&mut g.p, "remote", &device, "sesi dicabut");
    self.save(&g.p);
    drop(g);
    Ok(self.remote_status_at(now))
  }

  // Sisi tamu: kirim kode pairing ke tuan rumah LAN. Remote perangkat ini
  // tidak perlu menyala. Hanya alamat loopback/privat/link-local yang
  // diterima (parse_lan_address); HTTP tanpa TLS, jujur di UI.
  fn remote_join(&self, address: &str, code: &str) -> Result<RemoteJoinResult, String> {
    let addr = parse_lan_address(address)?;
    let code = code.trim();
    if code.len() < 4
      || code.len() > 64
      || code.chars().any(|c| c.is_whitespace() || c.is_control())
    {
      return Err("Kode pairing harus 4-64 karakter tanpa spasi".to_string());
    }
    let result = post_pair(addr, code);
    let mut g = lock(&self.inner);
    Self::audit(
      &mut g.p,
      "remote",
      &addr.to_string(),
      if result.is_ok() {
        "permintaan pairing terkirim"
      } else {
        "pairing gagal"
      },
    );
    self.save(&g.p);
    result
  }

  // ---------- backup otomatis ----------
  fn backup_status(&self) -> BackupAutoStatus {
    self.check_backup_due();
    let g = lock(&self.inner);
    let waiting = g.p.backup_enabled && g.p.backup_waiting_at.is_some();
    BackupAutoStatus {
      enabled: g.p.backup_enabled,
      jadwal: g.p.backup_jadwal.clone(),
      last_run_at: g.p.backup_last_run_at,
      next_run_at: if !g.p.backup_enabled {
        None
      } else if waiting {
        g.p.backup_waiting_at
      } else {
        Some(next_run(g.p.backup_last_run_at, now_ms(), &g.p.backup_jadwal))
      },
      waiting_password: waiting,
      history: g.p.backup_history.clone(),
    }
  }

  fn set_backup(&self, enabled: bool, jadwal: &str) -> Result<BackupAutoStatus, String> {
    if jadwal != "harian" && jadwal != "mingguan" {
      return Err("Jadwal harus \"harian\" atau \"mingguan\"".to_string());
    }
    {
      let mut g = lock(&self.inner);
      g.p.backup_enabled = enabled;
      g.p.backup_jadwal = jadwal.to_string();
      if !enabled {
        g.p.backup_waiting_at = None;
      }
      self.save(&g.p);
    }
    Ok(self.backup_status())
  }

  /// Jatuh tempo -> catat percobaan sekali per periode jadwal. Kata sandi
  /// backup tidak pernah disimpan (export_encrypted_backup menerima kata
  /// sandi dari pengguna), jadi backup otomatis tidak bisa berjalan tanpa
  /// mengarang kata sandi: jujur menunggu, last_run_at tidak diisi dan
  /// riwayat tidak berulang tiap cek berkala.
  fn check_backup_due(&self) {
    let mut g = lock(&self.inner);
    if !g.p.backup_enabled {
      return;
    }
    let now = now_ms();
    let step = step_ms(&g.p.backup_jadwal);
    let due = match (g.p.backup_waiting_at, g.p.backup_last_run_at) {
      (Some(waiting), _) => now >= waiting + step,
      (None, None) => true,
      (None, Some(last)) => now >= last + step,
    };
    if !due {
      return;
    }
    g.p.backup_waiting_at = Some(now);
    g.p.backup_history.push(BackupHistoryEntry {
      at: now,
      ok: false,
      detail: "menunggu kata sandi backup — backup belum dibuat".to_string(),
    });
    if g.p.backup_history.len() > HISTORY_CAP {
      let excess = g.p.backup_history.len() - HISTORY_CAP;
      g.p.backup_history.drain(..excess);
    }
    self.save(&g.p);
  }

  // ---------- catatan lokal terenkripsi ----------
  /// Berkas ada tetapi tidak bisa didekripsi/diurai = error jujur;
  /// tidak pernah ditimpa diam-diam oleh daftar kosong.
  fn notes_load(&self) -> Result<Vec<Catatan>, String> {
    let raw = match std::fs::read_to_string(&self.notes_path) {
      Ok(raw) => raw,
      Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
      Err(_) => return Err("Catatan lokal tidak bisa dibaca dari perangkat ini.".to_string()),
    };
    let plain = decrypt_text_aad(&self.data_key, NOTES_AAD, raw.trim())
      .map_err(|_| "Catatan lokal tidak bisa dibuka (kunci/data rusak). Catatan tidak ditimpa.".to_string())?;
    serde_json::from_str(&plain)
      .map_err(|_| "Isi catatan lokal rusak dan tidak bisa dibaca.".to_string())
  }

  fn notes_save(&self, notes: &[Catatan]) -> Result<(), String> {
    let plain = serde_json::to_string(notes)
      .map_err(|_| "Catatan tidak bisa disiapkan untuk disimpan.".to_string())?;
    let stored = encrypt_text_aad(&self.data_key, NOTES_AAD, &plain)
      .map_err(|_| "Catatan tidak bisa dienkripsi.".to_string())?;
    if let Some(parent) = self.notes_path.parent() {
      std::fs::create_dir_all(parent)
        .map_err(|_| "Folder data tidak bisa dibuat.".to_string())?;
    }
    let tmp = self.notes_path.with_extension("json.tmp");
    std::fs::write(&tmp, stored)
      .and_then(|_| std::fs::rename(&tmp, &self.notes_path))
      .map_err(|_| "Catatan tidak bisa disimpan ke perangkat ini.".to_string())
  }

  fn notes_list(&self) -> Result<Vec<Catatan>, String> {
    self.notes_load()
  }

  fn notes_upsert(
    &self,
    id: Option<&str>,
    judul: &str,
    isi: &str,
    pin: bool,
  ) -> Result<Vec<Catatan>, String> {
    let judul = judul.trim();
    if judul.is_empty() && isi.trim().is_empty() {
      return Err("Catatan kosong — isi judul atau isi dulu.".to_string());
    }
    if judul.chars().count() > NOTE_MAX_TITLE {
      return Err(format!("Judul maksimal {NOTE_MAX_TITLE} karakter."));
    }
    if isi.chars().count() > NOTE_MAX_BODY {
      return Err(format!("Isi catatan maksimal {NOTE_MAX_BODY} karakter."));
    }
    // Kunci inner dipakai sebagai mutex catatan agar simpan bersamaan
    // tidak saling menimpa (baca-ubah-tulis satu berkas).
    let _g = lock(&self.inner);
    let mut notes = self.notes_load()?;
    let now = now_ms();
    match id {
      Some(id) => {
        let n = notes
          .iter_mut()
          .find(|n| n.id == id)
          .ok_or_else(|| "Catatan tidak ditemukan — mungkin sudah dihapus.".to_string())?;
        n.judul = judul.to_string();
        n.isi = isi.to_string();
        n.pin = pin;
        n.updated_at = now;
      }
      None => {
        if notes.len() >= NOTE_MAX_COUNT {
          return Err(format!(
            "Catatan sudah {NOTE_MAX_COUNT} — hapus yang lama dulu."
          ));
        }
        notes.push(Catatan {
          id: uuid::Uuid::new_v4().to_string(),
          judul: judul.to_string(),
          isi: isi.to_string(),
          pin,
          created_at: now,
          updated_at: now,
        });
      }
    }
    self.notes_save(&notes)?;
    Ok(notes)
  }

  fn notes_delete(&self, id: &str) -> Result<Vec<Catatan>, String> {
    let _g = lock(&self.inner);
    let mut notes = self.notes_load()?;
    let before = notes.len();
    notes.retain(|n| n.id != id);
    if notes.len() == before {
      return Err("Catatan tidak ditemukan — mungkin sudah dihapus.".to_string());
    }
    self.notes_save(&notes)?;
    Ok(notes)
  }
}

fn step_ms(jadwal: &str) -> u64 {
  if jadwal == "mingguan" {
    7 * DAY_MS
  } else {
    DAY_MS
  }
}

/// Logika murni jadwal berikutnya: last+step, atau sekarang bila sudah lewat
/// tempo / belum pernah jalan.
fn next_run(last: Option<u64>, now: u64, jadwal: &str) -> u64 {
  match last {
    None => now,
    Some(l) => (l + step_ms(jadwal)).max(now),
  }
}

// Validasi ketat per kind. Kind aman terbatas saja; tidak ada shell,
// tidak ada argumen bebas, tidak ada hapus berkas.
fn validate_request(kind: &str, detail: &str) -> Result<(), String> {
  let d = detail.trim();
  if d.chars().count() > DETAIL_MAX || d.chars().any(|c| c.is_control()) {
    return Err("Detail aksi terlalu panjang atau mengandung karakter kontrol".to_string());
  }
  match kind {
    "open_app" => validate_open_app(d),
    "type_text" => {
      if d.is_empty() {
        Err("Detail type_text kosong".to_string())
      } else {
        Ok(())
      }
    }
    "click" => parse_click(d)
      .map(|_| ())
      .ok_or_else(|| "Detail click harus format \"x,y\" (0-10000)".to_string()),
    "scroll" => parse_scroll(d)
      .map(|_| ())
      .ok_or_else(|| "Detail scroll harus format \"x,y,delta\" (x,y 0-10000, delta -2400..2400 bukan 0)".to_string()),
    // Screenshot layar penuh saja; detail kosong atau "full".
    "screenshot" => {
      if d.is_empty() || d == "full" {
        Ok(())
      } else {
        Err("Detail screenshot harus kosong atau \"full\"".to_string())
      }
    }
    _ => Err("Jenis aksi tidak dikenal".to_string()),
  }
}

// Nama/path program persis tanpa argumen dan tanpa metakarakter shell.
// Ekstensi bila ada hanya .exe (bukan .bat/.cmd/.ps1/.msi dkk).
fn validate_open_app(d: &str) -> Result<(), String> {
  let err = || "Detail open_app harus nama/path program .exe tanpa argumen".to_string();
  if d.is_empty() || d.chars().count() > 260 || d.starts_with('-') || d.contains("..") {
    return Err(err());
  }
  if !d
    .chars()
    .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '\\' | '/' | ':' | '(' | ')'))
  {
    return Err(err());
  }
  // ".exe" harus di ujung: "app.exe argumen" adalah argumen terselubung.
  let lower = d.to_ascii_lowercase();
  if lower.contains(".exe ") || lower.contains(".exe/") || lower.contains(".exe\\") {
    return Err(err());
  }
  let base = d.rsplit(['\\', '/']).next().unwrap_or(d).trim();
  if base.is_empty() || base.starts_with('.') || base.ends_with('.') {
    return Err(err());
  }
  if let Some((stem, ext)) = base.rsplit_once('.') {
    if stem.trim().is_empty() || !ext.eq_ignore_ascii_case("exe") {
      return Err(err());
    }
  }
  Ok(())
}

fn parse_click(detail: &str) -> Option<(i32, i32)> {
  let mut parts = detail.split(',');
  let x: i32 = parts.next()?.trim().parse().ok()?;
  let y: i32 = parts.next()?.trim().parse().ok()?;
  if parts.next().is_some() {
    return None;
  }
  ((0..=10000).contains(&x) && (0..=10000).contains(&y)).then_some((x, y))
}

fn parse_scroll(detail: &str) -> Option<(i32, i32, i32)> {
  let mut parts = detail.split(',');
  let x: i32 = parts.next()?.trim().parse().ok()?;
  let y: i32 = parts.next()?.trim().parse().ok()?;
  let delta: i32 = parts.next()?.trim().parse().ok()?;
  if parts.next().is_some() {
    return None;
  }
  ((0..=10000).contains(&x)
    && (0..=10000).contains(&y)
    && delta != 0
    && (-2400..=2400).contains(&delta))
  .then_some((x, y, delta))
}

// ---------- eksekutor Windows saja ----------
#[cfg(target_os = "windows")]
fn execute_windows(kind: &str, detail: &str) -> Result<(), String> {
  match kind {
    // Tanpa shell: detail adalah nama/path program persis, tanpa argumen.
    "open_app" => std::process::Command::new(detail)
      .spawn()
      .map(|_| ())
      .map_err(|e| format!("tidak bisa membuka program: {e}")),
    "type_text" => send_text(detail),
    "click" => {
      let (x, y) = parse_click(detail).ok_or("koordinat click tidak valid")?;
      send_click(x, y)
    }
    "scroll" => {
      let (x, y, delta) = parse_scroll(detail).ok_or("detail scroll tidak valid")?;
      send_scroll(x, y, delta)
    }
    // Jujur: build ini tidak membawa fitur GDI windows crate (Cargo.toml di
    // luar cakupan tahap ini), jadi screenshot belum bisa diambil/dikirim.
    // Tidak memakai clipboard PrintScreen yang tidak terverifikasi.
    "screenshot" => Err(
      "screenshot belum tersedia di build ini (fitur tangkap layar Windows belum terpasang)"
        .to_string(),
    ),
    _ => Err("jenis aksi tidak dikenal".to_string()),
  }
}

#[cfg(not(target_os = "windows"))]
fn execute_windows(_kind: &str, _detail: &str) -> Result<(), String> {
  Err("tidak didukung di platform ini".to_string())
}

#[cfg(target_os = "windows")]
fn send_text(text: &str) -> Result<(), String> {
  use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    VIRTUAL_KEY,
  };
  let mut inputs: Vec<INPUT> = Vec::new();
  for unit in text.encode_utf16() {
    for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
      inputs.push(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
          ki: KEYBDINPUT {
            wVk: VIRTUAL_KEY(0),
            wScan: unit,
            dwFlags: flags,
            time: 0,
            dwExtraInfo: 0,
          },
        },
      });
    }
  }
  let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
  if sent as usize == inputs.len() {
    Ok(())
  } else {
    Err("SendInput tidak mengirim semua ketikan".to_string())
  }
}

#[cfg(target_os = "windows")]
fn send_click(x: i32, y: i32) -> Result<(), String> {
  use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
  };
  use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;
  unsafe { SetCursorPos(x, y) }.map_err(|e| format!("SetCursorPos gagal: {e}"))?;
  let inputs: Vec<INPUT> = [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP]
    .into_iter()
    .map(|flags| INPUT {
      r#type: INPUT_MOUSE,
      Anonymous: INPUT_0 {
        mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 },
      },
    })
    .collect();
  let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
  if sent as usize == inputs.len() {
    Ok(())
  } else {
    Err("SendInput tidak mengirim klik".to_string())
  }
}

#[cfg(target_os = "windows")]
fn send_scroll(x: i32, y: i32, delta: i32) -> Result<(), String> {
  use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT,
  };
  use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;
  unsafe { SetCursorPos(x, y) }.map_err(|e| format!("SetCursorPos gagal: {e}"))?;
  let inputs = [INPUT {
    r#type: INPUT_MOUSE,
    Anonymous: INPUT_0 {
      mi: MOUSEINPUT {
        dx: 0,
        dy: 0,
        mouseData: delta as u32,
        dwFlags: MOUSEEVENTF_WHEEL,
        time: 0,
        dwExtraInfo: 0,
      },
    },
  }];
  let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
  if sent as usize == inputs.len() {
    Ok(())
  } else {
    Err("SendInput tidak mengirim scroll".to_string())
  }
}

// ---------- server minimal (std::net, tanpa crate baru) ----------
fn hash_hex(s: &str) -> String {
  Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

// Banding hash waktu-tetap (panjang sama-sama hex sha256).
fn ct_eq(a: &str, b: &str) -> bool {
  if a.len() != b.len() {
    return false;
  }
  a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn new_token() -> String {
  format!(
    "{}{}",
    uuid::Uuid::new_v4().simple(),
    uuid::Uuid::new_v4().simple()
  )
}

fn rotate_bridge_token(sh: &mut BridgeShared, now: u64) {
  sh.token = new_token();
  sh.token_hash = hash_hex(&sh.token);
  sh.token_expires_at = now + BRIDGE_TOKEN_TTL_MS;
}

// Token bridge sekali pakai: yang benar + belum kedaluwarsa dicatat sebagai
// heartbeat lalu langsung berputar; token salah/kedaluwarsa/bekas ditolak.
// Sukses mengembalikan (token berikutnya, kedaluwarsanya) untuk dikirim ke
// ekstensi di balasan heartbeat — tanpa itu heartbeat kedua pasti 401.
fn consume_bridge_token(
  sh: &mut BridgeShared,
  presented: &str,
  now: u64,
) -> Option<(String, u64)> {
  if presented.is_empty() || now >= sh.token_expires_at || !ct_eq(&hash_hex(presented), &sh.token_hash) {
    return None;
  }
  sh.last_seen_at = Some(now);
  rotate_bridge_token(sh, now);
  Some((sh.token.clone(), sh.token_expires_at))
}

// Tandai permintaan/sesi/kode yang lewat umur; buang entri terminal lama.
fn prune_remote(sh: &mut RemoteShared, now: u64) {
  if sh.code.is_some() && now >= sh.code_expires_at {
    sh.code = None;
    sh.code_hash = None;
  }
  for e in &mut sh.entries {
    if e.state == "menunggu" && now >= e.request_expires_at {
      e.state = "kedaluwarsa".to_string();
    }
    if e.state == "disetujui" && e.session_expires_at.is_some_and(|x| now >= x) {
      e.state = "kedaluwarsa".to_string();
    }
  }
  if sh.entries.len() > REMOTE_CAP {
    let excess = sh.entries.len() - REMOTE_CAP;
    sh.entries.drain(..excess);
  }
}

// Tamu menukar kode pairing (sekali pakai) menjadi permintaan menunggu +
// guest token untuk polling status. Belum ada sesi sebelum tuan rumah setuju.
fn remote_pair(
  sh: &mut RemoteShared,
  code: &str,
  device_name: &str,
  now: u64,
) -> Result<(String, String), String> {
  prune_remote(sh, now);
  let name = device_name.trim();
  if name.is_empty() || name.chars().count() > 60 || name.chars().any(|c| c.is_control()) {
    return Err("nama perangkat tidak valid".to_string());
  }
  let ok = sh
    .code_hash
    .as_deref()
    .is_some_and(|h| ct_eq(&hash_hex(&code.trim().to_ascii_uppercase()), h));
  if !ok {
    sh.code_failures += 1;
    if sh.code_failures >= PAIRING_MAX_FAILURES {
      sh.code = None;
      sh.code_hash = None;
    }
    return Err("kode pairing tidak valid atau kedaluwarsa".to_string());
  }
  // Sekali pakai: kode hangus begitu dipakai, apa pun keputusan tuan rumah.
  sh.code = None;
  sh.code_hash = None;
  sh.code_failures = 0;
  if sh.entries.iter().filter(|e| e.state == "menunggu").count() >= REMOTE_CAP {
    return Err("terlalu banyak permintaan menunggu".to_string());
  }
  let guest_token = new_token();
  let id = uuid::Uuid::new_v4().to_string();
  sh.entries.push(RemoteEntry {
    id: id.clone(),
    device_name: name.to_string(),
    guest_token_hash: hash_hex(&guest_token),
    requested_at: now,
    request_expires_at: now + REMOTE_REQUEST_TTL_MS,
    state: "menunggu".to_string(),
    started_at: None,
    session_expires_at: None,
    last_seen_at: Some(now),
  });
  Ok((id, guest_token))
}

// Status untuk tamu berdasarkan guest token; polling sesi aktif = heartbeat.
fn remote_guest_status(sh: &mut RemoteShared, presented: &str, now: u64) -> Option<String> {
  prune_remote(sh, now);
  let hash = hash_hex(presented);
  let e = sh
    .entries
    .iter_mut()
    .find(|e| ct_eq(&hash, &e.guest_token_hash))?;
  if e.state == "disetujui" {
    e.last_seen_at = Some(now);
  }
  Some(e.state.clone())
}

fn spawn_server<F>(bind: &str, handler: F) -> Result<Server, String>
where
  F: Fn(TcpStream) + Send + 'static,
{
  let listener = TcpListener::bind((bind, 0)).map_err(|e| format!("tidak bisa bind {bind}: {e}"))?;
  listener.set_nonblocking(true).map_err(|e| e.to_string())?;
  let port = listener.local_addr().map_err(|e| e.to_string())?.port();
  let host = if bind == "0.0.0.0" { lan_ip() } else { bind.to_string() };
  let stop = Arc::new(AtomicBool::new(false));
  let stop_thread = Arc::clone(&stop);
  std::thread::spawn(move || {
    while !stop_thread.load(Ordering::SeqCst) {
      match listener.accept() {
        Ok((stream, _)) => handler(stream),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
          std::thread::sleep(Duration::from_millis(50));
        }
        Err(_) => break,
      }
    }
  });
  Ok(Server { port, address: format!("{host}:{port}"), stop })
}

// Bridge hanya loopback: tidak pernah bind antarmuka LAN/publik.
fn start_bridge_server(shared: Arc<Mutex<BridgeShared>>) -> Result<Server, String> {
  spawn_server("127.0.0.1", move |stream| {
    let (method, path, presented, _body) = read_request(&stream);
    let (code, body) = if !(matches!(method.as_str(), "GET" | "POST")
      && matches!(path.as_str(), "/health" | "/status" | "/heartbeat"))
    {
      (404, "{\"ok\":false,\"error\":\"tidak ditemukan\"}".to_string())
    } else if let Some((next, expires)) =
      consume_bridge_token(&mut lock(&shared), &presented, now_ms())
    {
      // Token berikutnya dikirim hanya ke pemegang token sah saat ini
      // lewat loopback; ekstensi menyimpannya menggantikan token lama.
      (
        200,
        serde_json::json!({"ok": true, "service": "extension-bridge",
          "nextToken": next, "tokenExpiresAt": expires})
        .to_string(),
      )
    } else {
      (401, "{\"ok\":false,\"error\":\"token tidak valid atau kedaluwarsa\"}".to_string())
    };
    respond(&stream, code, &body);
  })
}

// Remote LAN saja. Endpoint tamu hanya pairing + status sesi sendiri;
// tidak ada endpoint data/kontrol sebelum (dan sesudah) persetujuan.
fn start_remote_server(shared: Arc<Mutex<RemoteShared>>) -> Result<Server, String> {
  spawn_server("0.0.0.0", move |stream| {
    let (method, path, presented, body) = read_request(&stream);
    let now = now_ms();
    let (code, resp) = match (method.as_str(), path.as_str()) {
      ("GET", "/health") => {
        (200, "{\"ok\":true,\"service\":\"remote-access\",\"scope\":\"lan\"}".to_string())
      }
      ("POST", "/pair") => {
        let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        let code_in = v.get("code").and_then(|x| x.as_str()).unwrap_or("");
        let name = v.get("deviceName").and_then(|x| x.as_str()).unwrap_or("");
        match remote_pair(&mut lock(&shared), code_in, name, now) {
          Ok((id, guest)) => (
            202,
            serde_json::json!({"ok": true, "requestId": id, "guestToken": guest, "state": "menunggu"})
              .to_string(),
          ),
          Err(e) => (401, serde_json::json!({"ok": false, "error": e}).to_string()),
        }
      }
      ("GET", "/pair/status") => {
        match remote_guest_status(&mut lock(&shared), &presented, now) {
          Some(state) => {
            (200, serde_json::json!({"ok": true, "state": state}).to_string())
          }
          None => (401, "{\"ok\":false,\"error\":\"token tamu tidak valid\"}".to_string()),
        }
      }
      _ => (404, "{\"ok\":false,\"error\":\"tidak ditemukan\"}".to_string()),
    };
    respond(&stream, code, &resp);
  })
}

// Alamat tuan rumah ketat "ipv4:port": tanpa hostname/URL/IPv6, port
// 1-65535, dan IP wajib loopback/privat/link-local. Publik ditolak agar
// kode pairing tidak pernah dikirim ke internet.
fn parse_lan_address(address: &str) -> Result<std::net::SocketAddrV4, String> {
  let err = || {
    "Alamat tuan rumah harus format IP:port loopback/LAN, mis. 192.168.1.10:4318"
      .to_string()
  };
  let (host, port) = address.trim().split_once(':').ok_or_else(err)?;
  let ip: std::net::Ipv4Addr = host.trim().parse().map_err(|_| err())?;
  let port: u16 = port.trim().parse().map_err(|_| err())?;
  if port == 0 || !(ip.is_loopback() || ip.is_private() || ip.is_link_local()) {
    return Err(err());
  }
  Ok(std::net::SocketAddrV4::new(ip, port))
}

// POST /pair sekali jalan, timeout singkat. Balasan tuan rumah diurai
// jujur: 202+ok = permintaan tercatat; selain itu error tuan rumah/HTTP.
fn post_pair(addr: std::net::SocketAddrV4, code: &str) -> Result<RemoteJoinResult, String> {
  let timeout = Duration::from_secs(3);
  let mut stream = TcpStream::connect_timeout(&addr.into(), timeout).map_err(|e| {
    format!(
      "Tidak bisa menghubungi tuan rumah di {addr} ({e}). Periksa alamat/port, \
       Remote tuan rumah menyala, dan jaringan LAN yang sama."
    )
  })?;
  let _ = stream.set_read_timeout(Some(timeout));
  let _ = stream.set_write_timeout(Some(timeout));
  let body = serde_json::json!({"code": code, "deviceName": "Muse Hub"}).to_string();
  let req = format!(
    "POST /pair HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n\
     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
    body.len()
  );
  stream
    .write_all(req.as_bytes())
    .map_err(|e| format!("Gagal mengirim permintaan pairing ke {addr}: {e}"))?;
  let mut raw = Vec::new();
  let _ = (&stream).take(8192).read_to_end(&mut raw);
  let text = String::from_utf8_lossy(&raw);
  let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
  let status: u16 = head
    .lines()
    .next()
    .and_then(|l| l.split_whitespace().nth(1))
    .and_then(|s| s.parse().ok())
    .unwrap_or(0);
  let v: serde_json::Value = serde_json::from_str(resp_body).unwrap_or_default();
  if status == 202 && v.get("ok").and_then(|x| x.as_bool()) == Some(true) {
    return Ok(RemoteJoinResult {
      ok: true,
      state: v
        .get("state")
        .and_then(|x| x.as_str())
        .unwrap_or("menunggu")
        .to_string(),
      request_id: v
        .get("requestId")
        .and_then(|x| x.as_str())
        .map(str::to_string),
      address: addr.to_string(),
    });
  }
  let detail = v
    .get("error")
    .and_then(|x| x.as_str())
    .map(str::to_string)
    .unwrap_or_else(|| format!("balasan tidak dikenal (HTTP {status})"));
  Err(format!("Tuan rumah menolak pairing: {detail}"))
}

fn lan_ip() -> String {
  // Trik UDP connect: tidak mengirim paket, hanya memilih antarmuka keluar.
  std::net::UdpSocket::bind("0.0.0.0:0")
    .and_then(|s| {
      s.connect("8.8.8.8:80")?;
      s.local_addr()
    })
    .map(|a| a.ip().to_string())
    .unwrap_or_else(|_| "127.0.0.1".to_string())
}

// Baca satu request HTTP kecil: method, path, token header, body.
fn read_request(stream: &TcpStream) -> (String, String, String, String) {
  let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
  let mut buf = [0u8; 8192];
  let n = (&*stream).read(&mut buf).unwrap_or(0);
  let req = String::from_utf8_lossy(&buf[..n]).to_string();
  let (head, body) = req.split_once("\r\n\r\n").unwrap_or((&req, ""));
  let mut lines = head.lines();
  let first = lines.next().unwrap_or("");
  let mut parts = first.split_whitespace();
  let method = parts.next().unwrap_or("").to_string();
  let path = parts
    .next()
    .unwrap_or("")
    .split('?')
    .next()
    .unwrap_or("")
    .to_string();
  let presented = lines
    .filter_map(|l| l.split_once(':'))
    .find_map(|(k, v)| {
      let k = k.trim().to_ascii_lowercase();
      let v = v.trim();
      if k == "x-muse-token" {
        Some(v.to_string())
      } else if k == "authorization" {
        v.strip_prefix("Bearer ").map(|t| t.trim().to_string())
      } else {
        None
      }
    })
    .unwrap_or_default();
  (method, path, presented, body.to_string())
}

fn respond(stream: &TcpStream, code: u16, body: &str) {
  let resp = format!(
    "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
    body.len()
  );
  let _ = (&*stream).write_all(resp.as_bytes());
}

// ---------- command Tauri ----------
use crate::session_manager::SessionManager;
use tauri::State;

#[tauri::command]
pub fn computer_use_status(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
) -> Result<ComputerUseStatus, String> {
  mgr.ensure_unlocked()?;
  Ok(state.computer_status())
}

#[tauri::command]
pub fn computer_use_set_enabled(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  enabled: bool,
) -> Result<ComputerUseStatus, String> {
  mgr.ensure_unlocked()?;
  Ok(state.set_computer_enabled(enabled))
}

#[tauri::command]
pub fn computer_use_request(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  kind: String,
  detail: String,
) -> Result<ComputerUseStatus, String> {
  mgr.ensure_unlocked()?;
  state.request(&kind, &detail)
}

#[tauri::command]
pub fn computer_use_resolve(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  id: String,
  approve: bool,
) -> Result<ComputerUseStatus, String> {
  mgr.ensure_unlocked()?;
  state.resolve(&id, approve)
}

#[tauri::command]
pub fn computer_use_kill(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
) -> Result<ComputerUseStatus, String> {
  mgr.ensure_unlocked()?;
  Ok(state.kill())
}

#[tauri::command]
pub fn extension_bridge_status(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
) -> Result<ExtensionBridgeStatus, String> {
  mgr.ensure_unlocked()?;
  Ok(state.bridge_status())
}

#[tauri::command]
pub fn extension_bridge_set_enabled(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  enabled: bool,
) -> Result<ExtensionBridgeStatus, String> {
  mgr.ensure_unlocked()?;
  state.set_bridge(enabled)
}

#[tauri::command]
pub fn extension_bridge_rotate_token(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
) -> Result<ExtensionBridgeStatus, String> {
  mgr.ensure_unlocked()?;
  state.rotate_bridge()
}

#[tauri::command]
pub fn remote_access_status(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
) -> Result<RemoteAccessStatus, String> {
  mgr.ensure_unlocked()?;
  Ok(state.remote_status())
}

#[tauri::command]
pub fn remote_access_set_enabled(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  enabled: bool,
) -> Result<RemoteAccessStatus, String> {
  mgr.ensure_unlocked()?;
  state.set_remote(enabled)
}

#[tauri::command]
pub fn remote_pairing_create_code(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
) -> Result<RemoteAccessStatus, String> {
  mgr.ensure_unlocked()?;
  state.remote_create_code()
}

#[tauri::command]
pub fn remote_pairing_join(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  address: String,
  code: String,
) -> Result<RemoteJoinResult, String> {
  mgr.ensure_unlocked()?;
  state.remote_join(&address, &code)
}

#[tauri::command]
pub fn remote_requests_list(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
) -> Result<Vec<RemoteRequestStatus>, String> {
  mgr.ensure_unlocked()?;
  Ok(state.remote_requests())
}

#[tauri::command]
pub fn remote_request_resolve(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  id: String,
  approve: bool,
) -> Result<RemoteAccessStatus, String> {
  mgr.ensure_unlocked()?;
  state.remote_resolve(&id, approve)
}

#[tauri::command]
pub fn remote_session_revoke(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  id: String,
) -> Result<RemoteAccessStatus, String> {
  mgr.ensure_unlocked()?;
  state.remote_revoke(&id)
}

#[tauri::command]
pub fn backup_auto_status(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
) -> Result<BackupAutoStatus, String> {
  mgr.ensure_unlocked()?;
  Ok(state.backup_status())
}

#[tauri::command]
pub fn catatan_list(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
) -> Result<Vec<Catatan>, String> {
  mgr.ensure_unlocked()?;
  state.notes_list()
}

#[tauri::command]
pub fn catatan_simpan(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  id: Option<String>,
  judul: String,
  isi: String,
  pin: bool,
) -> Result<Vec<Catatan>, String> {
  mgr.ensure_unlocked()?;
  state.notes_upsert(id.as_deref(), &judul, &isi, pin)
}

#[tauri::command]
pub fn catatan_hapus(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  id: String,
) -> Result<Vec<Catatan>, String> {
  mgr.ensure_unlocked()?;
  state.notes_delete(&id)
}

#[tauri::command]
pub fn backup_auto_set(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
  enabled: bool,
  jadwal: String,
) -> Result<BackupAutoStatus, String> {
  mgr.ensure_unlocked()?;
  state.set_backup(enabled, &jadwal)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn temp_state() -> (Arc<Tahap3State>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("musehub-tahap3-{}", uuid::Uuid::new_v4()));
    (Tahap3State::new(dir.clone(), [7u8; 32]), dir)
  }

  #[test]
  fn request_saat_mati_ditolak() {
    let (s, dir) = temp_state();
    assert!(s.request("open_app", "notepad.exe").is_err());
    assert!(s.request("jenis_aneh", "x").is_err());
    s.set_computer_enabled(true);
    assert!(s.request("open_app", "   ").is_err());
    assert!(s.request("type_text", "halo\u{7}").is_err());
    assert!(s.request("click", "bukan-koordinat").is_err());
    assert_eq!(s.request("click", "10,20").unwrap().pending.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
  }

  #[test]
  fn resolve_tanpa_approve_tidak_eksekusi() {
    let (s, dir) = temp_state();
    s.set_computer_enabled(true);
    let st = s.request("open_app", "program-yang-tidak-ada-xyz").unwrap();
    let id = st.pending[0].id.clone();
    let st = s.resolve(&id, false).unwrap();
    assert!(st.pending.is_empty());
    assert_eq!(st.audit.last().unwrap().decision, "ditolak");
    // Approve di non-Windows: tercatat tidak didukung, tanpa eksekusi.
    #[cfg(not(target_os = "windows"))]
    {
      let st = s.request("open_app", "program-yang-tidak-ada-xyz").unwrap();
      let id = st.pending[0].id.clone();
      let st = s.resolve(&id, true).unwrap();
      assert_eq!(st.audit.last().unwrap().decision, "tidak didukung di platform ini");
    }
    let _ = std::fs::remove_dir_all(dir);
  }

  #[test]
  fn kill_mengosongkan_dan_audit_cap() {
    let (s, dir) = temp_state();
    s.set_computer_enabled(true);
    s.request("type_text", "halo").unwrap();
    let st = s.kill();
    assert!(!st.enabled && st.pending.is_empty());
    assert_eq!(st.audit.last().unwrap().kind, "kill");
    for _ in 0..(AUDIT_CAP + 5) {
      s.set_computer_enabled(true);
    }
    assert_eq!(s.computer_status().audit.len(), AUDIT_CAP);
    let _ = std::fs::remove_dir_all(dir);
  }

  #[test]
  fn next_run_harian_mingguan() {
    assert_eq!(next_run(None, 1000, "harian"), 1000);
    assert_eq!(next_run(Some(1000), 1000, "harian"), 1000 + DAY_MS);
    assert_eq!(next_run(Some(1000), 1000, "mingguan"), 1000 + 7 * DAY_MS);
    // Sudah lewat tempo -> sekarang.
    assert_eq!(next_run(Some(0), 10 * DAY_MS, "harian"), 10 * DAY_MS);
  }

  #[test]
  fn backup_due_jujur_menunggu_kata_sandi() {
    let (s, dir) = temp_state();
    let st = s.set_backup(true, "harian").unwrap();
    assert_eq!(st.history.len(), 1);
    assert!(!st.history[0].ok);
    assert!(st.history[0].detail.contains("menunggu kata sandi backup"));
    // Backup belum dibuat: last_run_at kosong, status menunggu eksplisit.
    assert!(st.waiting_password);
    assert_eq!(st.last_run_at, None);
    // Cek berulang dalam periode yang sama tidak menduplikat riwayat.
    let st = s.backup_status();
    assert_eq!(st.history.len(), 1);
    s.check_backup_due();
    assert_eq!(s.backup_status().history.len(), 1);
    // Mematikan membersihkan status menunggu.
    let st = s.set_backup(false, "harian").unwrap();
    assert!(!st.waiting_password);
    assert_eq!(st.next_run_at, None);
    assert!(s.set_backup(true, "tahunan").is_err());
    let _ = std::fs::remove_dir_all(dir);
  }

  #[test]
  fn catatan_terenkripsi_crud_dan_batas() {
    let (s, dir) = temp_state();
    assert!(s.notes_list().unwrap().is_empty());
    assert!(s.notes_upsert(None, "  ", " ", false).is_err());
    let notes = s
      .notes_upsert(None, "Rahasia", "isi sangat rahasia", true)
      .unwrap();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].pin);
    // Berkas di disk terenkripsi: plaintext tidak muncul.
    let raw = std::fs::read_to_string(dir.join("catatan-terenkripsi.json")).unwrap();
    assert!(!raw.contains("sangat rahasia") && !raw.contains("Rahasia"));
    let id = notes[0].id.clone();
    let notes = s.notes_upsert(Some(&id), "Baru", "isi2", false).unwrap();
    assert_eq!(notes[0].judul, "Baru");
    assert!(!notes[0].pin);
    assert!(s.notes_upsert(Some("tidak-ada"), "x", "y", false).is_err());
    assert!(s
      .notes_upsert(None, &"a".repeat(NOTE_MAX_TITLE + 1), "y", false)
      .is_err());
    assert!(s
      .notes_upsert(None, "x", &"a".repeat(NOTE_MAX_BODY + 1), false)
      .is_err());
    assert!(s.notes_delete(&id).unwrap().is_empty());
    assert!(s.notes_delete(&id).is_err());
    // Berkas rusak tidak ditimpa diam-diam.
    std::fs::write(dir.join("catatan-terenkripsi.json"), "bukan-ciphertext").unwrap();
    assert!(s.notes_list().is_err());
    assert!(s.notes_upsert(None, "x", "y", false).is_err());
    let _ = std::fs::remove_dir_all(dir);
  }

  #[test]
  fn bridge_token_wajib_dan_mati_berhenti() {
    let (s, dir) = temp_state();
    let st = s.set_bridge(true).unwrap();
    assert!(st.listening && st.port.is_some());
    assert_eq!(st.token_hint.as_ref().unwrap().len(), 4);
    let port = st.port.unwrap();
    // Tanpa token -> 401.
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    c.write_all(b"GET /health HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut resp = String::new();
    c.read_to_string(&mut resp).unwrap();
    assert!(resp.contains("401"), "{resp}");
    let st = s.set_bridge(false).unwrap();
    assert!(!st.listening && st.port.is_none());
    let _ = std::fs::remove_dir_all(dir);
  }

  fn http(port: u16, req: &str) -> String {
    let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
    c.write_all(req.as_bytes()).unwrap();
    let mut resp = String::new();
    c.read_to_string(&mut resp).unwrap();
    resp
  }

  #[test]
  fn aksi_kedaluwarsa_dan_sekali_pakai() {
    let (s, dir) = temp_state();
    s.set_computer_enabled(true);
    let now = now_ms();
    // Basi: tidak bisa disetujui, diaudit kedaluwarsa, antrean kosong.
    let st = s.request_at("click", "10,20", now).unwrap();
    assert_eq!(st.pending[0].expires_at, now + ACTION_TTL_MS);
    let id = st.pending[0].id.clone();
    assert!(s.resolve_at(&id, true, now + ACTION_TTL_MS).is_err());
    let st = s.computer_status();
    assert!(st.pending.is_empty());
    assert_eq!(st.audit.last().unwrap().decision, "kedaluwarsa");
    // Sekali pakai: resolve kedua id yang sama gagal.
    let st = s.request("type_text", "halo").unwrap();
    let id = st.pending[0].id.clone();
    s.resolve(&id, false).unwrap();
    assert!(s.resolve(&id, false).is_err());
    assert!(s.resolve(&id, true).is_err());
    let _ = std::fs::remove_dir_all(dir);
  }

  #[test]
  fn validasi_kind_ketat() {
    assert!(validate_request("open_app", "notepad.exe").is_ok());
    assert!(validate_request("open_app", r"C:\Program Files\App\app.exe").is_ok());
    assert!(validate_request("open_app", "calc").is_ok());
    for bad in [
      "notepad.exe /p file",
      "a.exe & calc.exe",
      "script.bat",
      "setup.msi",
      "-flag.exe",
      "../evil.exe",
      "\"quoted.exe\"",
      "app.exe;rm",
    ] {
      assert!(validate_request("open_app", bad).is_err(), "{bad}");
    }
    assert!(validate_request("type_text", &"a".repeat(DETAIL_MAX + 1)).is_err());
    assert!(validate_request("click", "10,20,30").is_err());
    assert!(validate_request("click", "-1,20").is_err());
    assert!(validate_request("click", "10001,20").is_err());
    assert!(validate_request("scroll", "10,20,-240").is_ok());
    assert!(validate_request("scroll", "10,20,0").is_err());
    assert!(validate_request("scroll", "10,20,99999").is_err());
    assert!(validate_request("screenshot", "").is_ok());
    assert!(validate_request("screenshot", "full").is_ok());
    assert!(validate_request("screenshot", "jendela tertentu").is_err());
    assert!(validate_request("hapus_file", "x").is_err());
  }

  #[test]
  fn bridge_token_sekali_pakai_salah_kedaluwarsa_heartbeat() {
    let (s, dir) = temp_state();
    // Default mati, belum terhubung.
    let st = s.bridge_status();
    assert!(!st.enabled && !st.listening && !st.connected && st.token.is_none());
    let st = s.set_bridge(true).unwrap();
    let port = st.port.unwrap();
    let token = st.token.clone().unwrap();
    assert!(!st.connected);
    // Token salah -> 401, tidak terhubung.
    let resp = http(port, "GET /health HTTP/1.1\r\nHost: x\r\nx-muse-token: salah\r\n\r\n");
    assert!(resp.contains("401"), "{resp}");
    assert!(!s.bridge_status().connected);
    // Token benar -> 200, heartbeat segar, token berputar.
    let resp = http(
      port,
      &format!("GET /heartbeat HTTP/1.1\r\nHost: x\r\nx-muse-token: {token}\r\n\r\n"),
    );
    assert!(resp.contains("200"), "{resp}");
    // Balasan sukses membawa token berikutnya untuk ekstensi.
    let next = resp
      .split("\"nextToken\":\"").nth(1).unwrap()
      .split('"').next().unwrap().to_string();
    assert!(resp.contains("\"tokenExpiresAt\":"), "{resp}");
    let st = s.bridge_status();
    assert!(st.connected && st.last_seen_at.is_some());
    assert_ne!(st.token.as_deref(), Some(token.as_str()));
    assert_eq!(st.token.as_deref(), Some(next.as_str()));
    // Heartbeat berikutnya memakai nextToken -> 200 lagi (rantai berlanjut).
    let resp = http(
      port,
      &format!("GET /health HTTP/1.1\r\nHost: x\r\nx-muse-token: {next}\r\n\r\n"),
    );
    assert!(resp.contains("200"), "{resp}");
    assert!(resp.contains("\"nextToken\":\""), "{resp}");
    // Token bekas (sekali pakai) -> 401.
    let resp = http(
      port,
      &format!("GET /health HTTP/1.1\r\nHost: x\r\nx-muse-token: {token}\r\n\r\n"),
    );
    assert!(resp.contains("401"), "{resp}");
    // Heartbeat basi = tidak terhubung.
    let seen = st.last_seen_at.unwrap();
    assert!(!s.bridge_status_at(seen + HEARTBEAT_FRESH_MS + 1).connected);
    // Token kedaluwarsa -> ditolak walau benar.
    let fresh = s.bridge_status().token.unwrap();
    lock(&s.bridge_shared).token_expires_at = now_ms().saturating_sub(1);
    let resp = http(
      port,
      &format!("GET /health HTTP/1.1\r\nHost: x\r\nx-muse-token: {fresh}\r\n\r\n"),
    );
    assert!(resp.contains("401"), "{resp}");
    // Rotate manual memberi token baru yang berlaku.
    let st = s.rotate_bridge().unwrap();
    let resp = http(
      port,
      &format!(
        "GET /health HTTP/1.1\r\nHost: x\r\nx-muse-token: {}\r\n\r\n",
        st.token.unwrap()
      ),
    );
    assert!(resp.contains("200"), "{resp}");
    // Mati: token/heartbeat bersih, rotate ditolak.
    let st = s.set_bridge(false).unwrap();
    assert!(!st.connected && st.token.is_none() && st.last_seen_at.is_none());
    assert!(s.rotate_bridge().is_err());
    let _ = std::fs::remove_dir_all(dir);
  }

  #[test]
  fn remote_pairing_setuju_tolak_kedaluwarsa_cabut() {
    let (s, dir) = temp_state();
    // Default mati: kode tidak bisa dibuat, tidak ada sesi.
    let st = s.remote_status();
    assert!(!st.enabled && !st.listening && !st.active_session && st.token.is_none());
    assert_eq!(st.scope, "lan");
    assert!(s.remote_create_code().is_err());
    let st = s.set_remote(true).unwrap();
    assert!(st.listening && st.address.is_some() && st.pairing_code.is_none());
    let port: u16 = st.address.as_ref().unwrap().rsplit(':').next().unwrap().parse().unwrap();

    // Kode salah ditolak; kode benar sekali pakai -> permintaan menunggu.
    let st = s.remote_create_code().unwrap();
    let code = st.pairing_code.clone().unwrap();
    assert!(st.pairing_code_expires_at.is_some());
    let pair = |c: &str, name: &str| {
      let body = format!("{{\"code\":\"{c}\",\"deviceName\":\"{name}\"}}");
      http(
        port,
        &format!(
          "POST /pair HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}",
          body.len()
        ),
      )
    };
    assert!(pair("SALAH123", "HP Tamu").contains("401"));
    let resp = pair(&code, "HP Tamu");
    assert!(resp.contains("202"), "{resp}");
    let guest = resp
      .split("\"guestToken\":\"").nth(1).unwrap()
      .split('"').next().unwrap().to_string();
    let guest_status = |t: &str| {
      http(port, &format!("GET /pair/status HTTP/1.1\r\nHost: x\r\nx-muse-token: {t}\r\n\r\n"))
    };
    assert!(guest_status(&guest).contains("menunggu"));
    assert!(guest_status("token-salah").contains("401"));
    // Kode yang sama tidak bisa dipakai lagi.
    assert!(pair(&code, "HP Lain").contains("401"));
    let reqs = s.remote_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].device_name, "HP Tamu");
    assert_eq!(reqs[0].state, "menunggu");
    // Belum disetujui = belum ada sesi aktif.
    assert!(!s.remote_status().active_session);
    let id = reqs[0].id.clone();
    // Tuan rumah setuju eksplisit -> sesi aktif terindikasi.
    let st = s.remote_resolve(&id, true).unwrap();
    assert!(st.active_session && st.sessions.len() == 1 && st.sessions[0].active);
    assert!(guest_status(&guest).contains("disetujui"));
    assert!(st.requests.is_empty());
    // Setuju dua kali ditolak.
    assert!(s.remote_resolve(&id, true).is_err());
    // Cabut kapan saja -> sesi hilang dari aktif.
    let st = s.remote_revoke(&id).unwrap();
    assert!(!st.active_session && st.sessions.is_empty());
    assert!(guest_status(&guest).contains("dicabut"));
    assert!(s.remote_revoke(&id).is_err());

    // Tolak: permintaan hilang, tidak ada sesi.
    let code = s.remote_create_code().unwrap().pairing_code.unwrap();
    assert!(pair(&code, "Laptop Tamu").contains("202"));
    let id = s.remote_requests()[0].id.clone();
    let st = s.remote_resolve(&id, false).unwrap();
    assert!(st.requests.is_empty() && !st.active_session);

    // Kode kedaluwarsa: tamu ditolak, kode hilang dari status.
    let now = now_ms();
    let st = s.remote_create_code_at(now).unwrap();
    let code = st.pairing_code.unwrap();
    {
      let mut sh = lock(&s.remote_shared);
      assert!(remote_pair(&mut sh, &code, "HP Basi", now + PAIRING_CODE_TTL_MS).is_err());
    }
    assert!(s.remote_status_at(now + PAIRING_CODE_TTL_MS).pairing_code.is_none());

    // Permintaan basi tidak bisa disetujui.
    let code = s.remote_create_code().unwrap().pairing_code.unwrap();
    assert!(pair(&code, "HP Lambat").contains("202"));
    let id = s.remote_requests()[0].id.clone();
    let later = now_ms() + REMOTE_REQUEST_TTL_MS + 1;
    assert!(s.remote_resolve_at(&id, true, later).is_err());
    assert!(s.remote_status_at(later).requests.is_empty());

    // Matikan remote mencabut semua.
    let st = s.set_remote(false).unwrap();
    assert!(!st.listening && !st.active_session && st.pairing_code.is_none());
    let _ = std::fs::remove_dir_all(dir);
  }

  #[test]
  fn remote_join_lan_ketat_dan_jujur() {
    // Alamat publik/hostname/format rusak ditolak sebelum jaringan.
    for bad in [
      "8.8.8.8:4318",
      "1.1.1.1:80",
      "0.0.0.0:4318",
      "tuan-rumah.local:4318",
      "192.168.1.10",
      "192.168.1.10:0",
      "192.168.1.10:99999",
      "999.168.1.10:4318",
      "http://192.168.1.10:4318",
      "[::1]:4318",
      "",
    ] {
      assert!(parse_lan_address(bad).is_err(), "{bad}");
    }
    for good in ["127.0.0.1:4318", "192.168.1.10:4318", "10.0.0.5:80",
                 "172.16.0.9:4318", "169.254.1.2:4318"] {
      assert!(parse_lan_address(good).is_ok(), "{good}");
    }

    let (s, dir) = temp_state();
    let st = s.set_remote(true).unwrap();
    let port: u16 = st.address.as_ref().unwrap().rsplit(':').next().unwrap().parse().unwrap();
    let host = format!("127.0.0.1:{port}");
    // Kode salah: error jujur dari tuan rumah, tidak ada permintaan.
    let code = s.remote_create_code().unwrap().pairing_code.unwrap();
    let err = s.remote_join(&host, "SALAH123").unwrap_err();
    assert!(err.contains("menolak pairing"), "{err}");
    assert!(s.remote_requests().is_empty());
    // Kode benar: state menunggu, permintaan masuk atas nama Muse Hub.
    let joined = s.remote_join(&host, &code).unwrap();
    assert!(joined.ok && joined.state == "menunggu" && joined.request_id.is_some());
    assert_eq!(joined.address, host);
    let reqs = s.remote_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].device_name, "Muse Hub");
    // Kode yang sama sudah hangus; alamat publik ditolak walau kode ada.
    assert!(s.remote_join(&host, &code).is_err());
    assert!(s.remote_join("8.8.8.8:4318", "ABCD1234").is_err());
    let _ = std::fs::remove_dir_all(dir);
  }
}
