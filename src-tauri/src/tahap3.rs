// Tahap 3 backend: computer use (gerbang approval), extension bridge,
// remote access, backup otomatis. Semua default MATI, state persisten JSON
// di app data dir (pola desktop-window-state.json), tanpa token mentah
// tersimpan (token server acak per sesi, hanya hash di memori + hint 4 char).
// Timestamp = epoch ms (konvensi createdAtMs di frontend).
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
  pub token: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteAccessStatus {
  pub enabled: bool,
  pub listening: bool,
  pub address: Option<String>,
  pub token: Option<String>,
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
  pub last_run_at: Option<u64>,
  pub next_run_at: Option<u64>,
  pub history: Vec<BackupHistoryEntry>,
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
  backup_history: Vec<BackupHistoryEntry>,
}

struct Server {
  port: u16,
  address: String,
  token_hint: String,
  token: String,
  stop: Arc<AtomicBool>,
}

struct Inner {
  p: Persisted,
  bridge: Option<Server>,
  remote: Option<Server>,
}

pub struct Tahap3State {
  inner: Mutex<Inner>,
  path: PathBuf,
}

impl Tahap3State {
  pub fn new(app_data_dir: PathBuf) -> Arc<Self> {
    let path = app_data_dir.join("tahap3-state.json");
    let mut p: Persisted = std::fs::read_to_string(&path)
      .ok()
      .and_then(|raw| serde_json::from_str(&raw).ok())
      .unwrap_or_default();
    if p.backup_jadwal != "mingguan" {
      p.backup_jadwal = "harian".to_string();
    }
    p.audit.truncate(AUDIT_CAP);
    let state = Arc::new(Self {
      inner: Mutex::new(Inner { p, bridge: None, remote: None }),
      path,
    });
    // Hidupkan ulang hanya yang memang diaktifkan pengguna sebelumnya.
    let (bridge, remote) = {
      let g = lock(&state.inner);
      (g.p.bridge_enabled, g.p.remote_enabled)
    };
    if bridge {
      let _ = state.set_bridge(true);
    }
    if remote {
      let _ = state.set_remote(true);
    }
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
  fn computer_status(&self) -> ComputerUseStatus {
    let g = lock(&self.inner);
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
    validate_request(kind, detail)?;
    let mut g = lock(&self.inner);
    if !g.p.computer_enabled {
      return Err("Computer use mati; aktifkan dulu sebelum meminta aksi".to_string());
    }
    if g.p.pending.len() >= PENDING_CAP {
      return Err("Antrean aksi penuh; putuskan aksi yang menunggu dulu".to_string());
    }
    g.p.pending.push(PendingAction {
      id: uuid::Uuid::new_v4().to_string(),
      kind: kind.to_string(),
      detail: detail.trim().to_string(),
      created_at: now_ms(),
    });
    self.save(&g.p);
    drop(g);
    Ok(self.computer_status())
  }

  fn resolve(&self, id: &str, approve: bool) -> Result<ComputerUseStatus, String> {
    let action = {
      let mut g = lock(&self.inner);
      let pos = g
        .p
        .pending
        .iter()
        .position(|a| a.id == id)
        .ok_or_else(|| "Aksi tidak ditemukan di antrean".to_string())?;
      g.p.pending.remove(pos)
    };
    let decision = if !approve {
      "ditolak".to_string()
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

  fn kill(&self) -> ComputerUseStatus {
    let mut g = lock(&self.inner);
    g.p.computer_enabled = false;
    g.p.pending.clear();
    Self::audit(&mut g.p, "kill", "", "dimatikan");
    self.save(&g.p);
    drop(g);
    self.computer_status()
  }

  // ---------- extension bridge / remote ----------
  fn bridge_status(&self) -> ExtensionBridgeStatus {
    let g = lock(&self.inner);
    ExtensionBridgeStatus {
      enabled: g.p.bridge_enabled,
      listening: g.bridge.is_some(),
      port: g.bridge.as_ref().map(|s| s.port),
      token_hint: g.bridge.as_ref().map(|s| s.token_hint.clone()),
      token: g.bridge.as_ref().map(|s| s.token.clone()),
    }
  }

  fn set_bridge(&self, enabled: bool) -> Result<ExtensionBridgeStatus, String> {
    let mut g = lock(&self.inner);
    if enabled && g.bridge.is_none() {
      g.bridge = Some(start_server("127.0.0.1", "extension-bridge")?);
    }
    if !enabled {
      if let Some(s) = g.bridge.take() {
        s.stop.store(true, Ordering::SeqCst);
      }
    }
    g.p.bridge_enabled = enabled && g.bridge.is_some();
    self.save(&g.p);
    drop(g);
    Ok(self.bridge_status())
  }

  fn remote_status(&self) -> RemoteAccessStatus {
    let g = lock(&self.inner);
    RemoteAccessStatus {
      enabled: g.p.remote_enabled,
      listening: g.remote.is_some(),
      address: g.remote.as_ref().map(|s| s.address.clone()),
      token: g.remote.as_ref().map(|s| s.token.clone()),
    }
  }

  fn set_remote(&self, enabled: bool) -> Result<RemoteAccessStatus, String> {
    let mut g = lock(&self.inner);
    if enabled && g.remote.is_none() {
      // LAN saja (bind semua antarmuka lokal), token wajib, port acak.
      // shortcut: tanpa TLS; naikkan ke TLS bila remote dipakai di luar LAN tepercaya.
      g.remote = Some(start_server("0.0.0.0", "remote-access")?);
    }
    if !enabled {
      if let Some(s) = g.remote.take() {
        s.stop.store(true, Ordering::SeqCst);
      }
    }
    g.p.remote_enabled = enabled && g.remote.is_some();
    self.save(&g.p);
    drop(g);
    Ok(self.remote_status())
  }

  // ---------- backup otomatis ----------
  fn backup_status(&self) -> BackupAutoStatus {
    self.check_backup_due();
    let g = lock(&self.inner);
    BackupAutoStatus {
      enabled: g.p.backup_enabled,
      jadwal: g.p.backup_jadwal.clone(),
      last_run_at: g.p.backup_last_run_at,
      next_run_at: g
        .p
        .backup_enabled
        .then(|| next_run(g.p.backup_last_run_at, now_ms(), &g.p.backup_jadwal)),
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
      self.save(&g.p);
    }
    Ok(self.backup_status())
  }

  /// Jatuh tempo -> catat percobaan. Kata sandi backup tidak pernah disimpan
  /// (export_encrypted_backup menerima kata sandi dari pengguna), jadi backup
  /// otomatis tidak bisa berjalan tanpa mengarang kata sandi: jujur menunggu.
  fn check_backup_due(&self) {
    let mut g = lock(&self.inner);
    if !g.p.backup_enabled {
      return;
    }
    let now = now_ms();
    let due = match g.p.backup_last_run_at {
      None => true,
      Some(last) => now >= last + step_ms(&g.p.backup_jadwal),
    };
    if !due {
      return;
    }
    g.p.backup_last_run_at = Some(now);
    g.p.backup_history.push(BackupHistoryEntry {
      at: now,
      ok: false,
      detail: "menunggu kata sandi backup".to_string(),
    });
    if g.p.backup_history.len() > HISTORY_CAP {
      let excess = g.p.backup_history.len() - HISTORY_CAP;
      g.p.backup_history.drain(..excess);
    }
    self.save(&g.p);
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

fn validate_request(kind: &str, detail: &str) -> Result<(), String> {
  if !matches!(kind, "open_app" | "type_text" | "click") {
    return Err("Jenis aksi tidak dikenal".to_string());
  }
  let d = detail.trim();
  if d.is_empty() || d.chars().count() > DETAIL_MAX {
    return Err("Detail aksi kosong atau terlalu panjang".to_string());
  }
  if d.chars().any(|c| c.is_control()) {
    return Err("Detail aksi mengandung karakter kontrol".to_string());
  }
  if kind == "click" && parse_click(d).is_none() {
    return Err("Detail click harus format \"x,y\" (0-10000)".to_string());
  }
  Ok(())
}

fn parse_click(detail: &str) -> Option<(i32, i32)> {
  let (x, y) = detail.split_once(',')?;
  let x: i32 = x.trim().parse().ok()?;
  let y: i32 = y.trim().parse().ok()?;
  ((0..=10000).contains(&x) && (0..=10000).contains(&y)).then_some((x, y))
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

// ---------- server token minimal (std::net, tanpa crate baru) ----------
fn hash_hex(s: &str) -> String {
  Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn start_server(bind: &str, service: &'static str) -> Result<Server, String> {
  let listener = TcpListener::bind((bind, 0)).map_err(|e| format!("tidak bisa bind {bind}: {e}"))?;
  listener.set_nonblocking(true).map_err(|e| e.to_string())?;
  let port = listener.local_addr().map_err(|e| e.to_string())?.port();
  let token = format!(
    "{}{}",
    uuid::Uuid::new_v4().simple(),
    uuid::Uuid::new_v4().simple()
  );
  let token_hint = token[token.len() - 4..].to_string();
  let token_hash = hash_hex(&token);
  // Alamat tampil: IP LAN untuk remote, loopback untuk bridge.
  let host = if bind == "0.0.0.0" { lan_ip() } else { bind.to_string() };
  let stop = Arc::new(AtomicBool::new(false));
  let stop_thread = Arc::clone(&stop);
  std::thread::spawn(move || {
    while !stop_thread.load(Ordering::SeqCst) {
      match listener.accept() {
        Ok((stream, _)) => handle_conn(stream, &token_hash, service),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
          std::thread::sleep(Duration::from_millis(50));
        }
        Err(_) => break,
      }
    }
  });
  Ok(Server { port, address: format!("{host}:{port}"), token_hint, token, stop })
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

fn handle_conn(mut stream: TcpStream, token_hash: &str, service: &str) {
  let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
  let mut buf = [0u8; 8192];
  let n = stream.read(&mut buf).unwrap_or(0);
  let req = String::from_utf8_lossy(&buf[..n]);
  let mut lines = req.lines();
  let first = lines.next().unwrap_or("");
  let mut parts = first.split_whitespace();
  let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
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
  let (code, body) = if hash_hex(&presented) != token_hash {
    (401, "{\"ok\":false,\"error\":\"token tidak valid\"}".to_string())
  } else if method == "GET" && (path == "/health" || path == "/status") {
    (200, format!("{{\"ok\":true,\"service\":\"{service}\"}}"))
  } else {
    (404, "{\"ok\":false,\"error\":\"tidak ditemukan\"}".to_string())
  };
  let resp = format!(
    "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
    body.len()
  );
  let _ = stream.write_all(resp.as_bytes());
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
pub fn backup_auto_status(
  mgr: State<'_, Arc<SessionManager>>,
  state: State<'_, Arc<Tahap3State>>,
) -> Result<BackupAutoStatus, String> {
  mgr.ensure_unlocked()?;
  Ok(state.backup_status())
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
    (Tahap3State::new(dir.clone()), dir)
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
    assert_eq!(st.history[0].detail, "menunggu kata sandi backup");
    assert!(st.next_run_at.unwrap() > st.last_run_at.unwrap());
    assert!(s.set_backup(true, "tahunan").is_err());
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
}
