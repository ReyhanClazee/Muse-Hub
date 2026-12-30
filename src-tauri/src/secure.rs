//! Tahap 3: enkripsi lokal + kunci aplikasi.
//!
//! Kunci data 256-bit di Android dibuat acak dan dibungkus Android
//! Keystore (lihat SecureKeyStore.kt); Rust hanya menerima nilainya di
//! memori proses sendiri. Di platform non-Android (desktop/iOS, di luar
//! target tahap ini) kunci disimpan di file `db.key` izin 0600 di folder
//! data aplikasi — lebih lemah dari Keystore dan dicatat apa adanya di
//! laporan. Kunci tidak pernah ditulis ke log/arsip.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use pbkdf2::pbkdf2_hmac;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::Mutex;

pub type DataKey = [u8; 32];
const ENC_PREFIX: &str = "enc:v1:";
const ENC_PREFIX_V2: &str = "enc:v2:";
/// OWASP PBKDF2-HMAC-SHA256. Backup/PIN lama 210k tetap terbaca;
/// format baru selalu 600k dan iterasi sangat rendah ditolak.
pub const PIN_ITERATIONS: u32 = 600_000;
const MIN_KDF_ITERATIONS: u32 = 100_000;
const MAX_KDF_ITERATIONS: u32 = 2_000_000;
const MAX_PASSWORD_CHARS: usize = 1_024;
const MAX_FAILED_BEFORE_BACKOFF: u32 = 5;

pub fn encrypt_text(key: &DataKey, plaintext: &str) -> Result<String, String> {
  let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "MH-KEY-01".to_string())?;
  let mut nonce = [0u8; 12];
  OsRng.fill_bytes(&mut nonce);
  let ciphertext = cipher
    .encrypt(Nonce::from_slice(&nonce), plaintext.as_bytes())
    .map_err(|_| "MH-KEY-01".to_string())?;
  Ok(format!(
    "{ENC_PREFIX}{}:{}",
    B64.encode(nonce),
    B64.encode(ciphertext)
  ))
}

pub fn is_encrypted(stored: &str) -> bool {
  stored.starts_with(ENC_PREFIX) || stored.starts_with(ENC_PREFIX_V2)
}

pub fn is_encrypted_v2(stored: &str) -> bool {
  stored.starts_with(ENC_PREFIX_V2)
}

/// Enkripsi terikat konteks (AAD): ciphertext tidak bisa dipindah ke
/// baris/owner lain tanpa gagal autentikasi GCM.
pub fn encrypt_text_aad(key: &DataKey, aad: &str, plaintext: &str) -> Result<String, String> {
  let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "MH-KEY-01".to_string())?;
  let mut nonce = [0u8; 12];
  OsRng.fill_bytes(&mut nonce);
  let ciphertext = cipher
    .encrypt(
      Nonce::from_slice(&nonce),
      Payload { msg: plaintext.as_bytes(), aad: aad.as_bytes() },
    )
    .map_err(|_| "MH-KEY-01".to_string())?;
  Ok(format!(
    "{ENC_PREFIX_V2}{}:{}",
    B64.encode(nonce),
    B64.encode(ciphertext)
  ))
}

/// Dekripsi v2 wajib AAD sama; v1/plaintext lama diterima hanya untuk
/// migrasi (ditulis ulang v2 saat database dibuka).
pub fn decrypt_text_aad(key: &DataKey, aad: &str, stored: &str) -> Result<String, String> {
  let Some(rest) = stored.strip_prefix(ENC_PREFIX_V2) else {
    return decrypt_text(key, stored);
  };
  let (nonce_b64, ciphertext_b64) = rest.split_once(':').ok_or("MH-KEY-01")?;
  let nonce = B64.decode(nonce_b64).map_err(|_| "MH-KEY-01")?;
  let ciphertext = B64.decode(ciphertext_b64).map_err(|_| "MH-KEY-01")?;
  if nonce.len() != 12 {
    return Err("MH-KEY-01".to_string());
  }
  let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "MH-KEY-01".to_string())?;
  let plain = cipher
    .decrypt(
      Nonce::from_slice(&nonce),
      Payload { msg: ciphertext.as_slice(), aad: aad.as_bytes() },
    )
    .map_err(|_| "MH-KEY-01".to_string())?;
  String::from_utf8(plain).map_err(|_| "MH-KEY-01".to_string())
}

/// Dekripsi payload; payload lama tanpa prefix dikembalikan apa adanya
/// hanya untuk jalur migrasi skema lama (ditulis ulang terenkripsi).
pub fn decrypt_text(key: &DataKey, stored: &str) -> Result<String, String> {
  let Some(rest) = stored.strip_prefix(ENC_PREFIX) else {
    return Ok(stored.to_string());
  };
  let (nonce_b64, ciphertext_b64) = rest.split_once(':').ok_or("MH-KEY-01")?;
  let nonce = B64.decode(nonce_b64).map_err(|_| "MH-KEY-01")?;
  let ciphertext = B64.decode(ciphertext_b64).map_err(|_| "MH-KEY-01")?;
  if nonce.len() != 12 {
    return Err("MH-KEY-01".to_string());
  }
  let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "MH-KEY-01".to_string())?;
  let plain = cipher
    .decrypt(Nonce::from_slice(&nonce), ciphertext.as_slice())
    .map_err(|_| "MH-KEY-01".to_string())?;
  String::from_utf8(plain).map_err(|_| "MH-KEY-01".to_string())
}

pub fn decode_data_key(base64: &str) -> Result<DataKey, String> {
  let raw = B64.decode(base64.trim()).map_err(|_| "MH-KEY-01")?;
  raw.try_into().map_err(|_| "MH-KEY-01".to_string())
}

/// Fallback non-Android: kunci acak di file izin ketat folder data.
pub fn load_or_create_key_file(directory: &Path) -> Result<DataKey, String> {
  let path = directory.join("db.key");
  if let Ok(existing) = std::fs::read_to_string(&path) {
    return decode_data_key(&existing);
  }
  std::fs::create_dir_all(directory).map_err(|_| "MH-KEY-01".to_string())?;
  let mut key = [0u8; 32];
  OsRng.fill_bytes(&mut key);
  // 0600 sejak file dibuat, bukan sesudah kunci tertulis.
  let mut options = std::fs::OpenOptions::new();
  options.write(true).create_new(true);
  #[cfg(unix)]
  {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(0o600);
  }
  let write_key = || -> std::io::Result<()> {
    use std::io::Write;
    let mut file = options.open(&path)?;
    file.write_all(B64.encode(key).as_bytes())?;
    file.sync_all()
  };
  if write_key().is_err() {
    // Balapan dengan proses lain: baca kunci yang menang.
    if let Ok(existing) = std::fs::read_to_string(&path) {
      return decode_data_key(&existing);
    }
    return Err("MH-KEY-01".to_string());
  }
  Ok(key)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LockRecord {
  salt_b64: String,
  hash_b64: String,
  iterations: u32,
  biometric_enabled: bool,
  failed_attempts: u32,
  locked_until_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockState {
  pub pin_set: bool,
  pub locked: bool,
  pub biometric_enabled: bool,
  pub retry_after_secs: u64,
}

/// Backup terenkripsi password: PBKDF2-HMAC-SHA256 600k, salt acak,
/// AES-256-GCM. Format JSON mandiri supaya bisa didekripsi di luar app.
pub fn encrypt_with_password(password: &str, plaintext: &str) -> Result<String, String> {
  if password.is_empty() || password.chars().count() > MAX_PASSWORD_CHARS {
    return Err("MH-BACKUP-01".to_string());
  }
  let mut salt = [0u8; 16];
  OsRng.fill_bytes(&mut salt);
  let key = hash_pin(password, &salt, PIN_ITERATIONS);
  let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "MH-BACKUP-01".to_string())?;
  let mut nonce = [0u8; 12];
  OsRng.fill_bytes(&mut nonce);
  let ciphertext = cipher
    .encrypt(Nonce::from_slice(&nonce), plaintext.as_bytes())
    .map_err(|_| "MH-BACKUP-01".to_string())?;
  Ok(
    serde_json::json!({
      "format": "musehub-backup-v1",
      "salt": B64.encode(salt),
      "iterations": PIN_ITERATIONS,
      "nonce": B64.encode(nonce),
      "ciphertext": B64.encode(ciphertext),
    })
    .to_string(),
  )
}

pub fn decrypt_with_password(password: &str, stored: &str) -> Result<String, String> {
  if password.is_empty() || password.chars().count() > MAX_PASSWORD_CHARS {
    return Err("MH-BACKUP-01".to_string());
  }
  let value: serde_json::Value =
    serde_json::from_str(stored).map_err(|_| "MH-BACKUP-01".to_string())?;
  if value.get("format").and_then(|v| v.as_str()) != Some("musehub-backup-v1") {
    return Err("MH-BACKUP-01".to_string());
  }
  let field = |name: &str| {
    value
      .get(name)
      .and_then(|v| v.as_str())
      .and_then(|v| B64.decode(v).ok())
      .ok_or_else(|| "MH-BACKUP-01".to_string())
  };
  let iterations = value
    .get("iterations")
    .and_then(|v| v.as_u64())
    .filter(|&n| n >= u64::from(MIN_KDF_ITERATIONS) && n <= u64::from(MAX_KDF_ITERATIONS))
    .ok_or("MH-BACKUP-01")? as u32;
  let salt = field("salt")?;
  if salt.len() < 8 || salt.len() > 64 {
    return Err("MH-BACKUP-01".to_string());
  }
  let nonce = field("nonce")?;
  let ciphertext = field("ciphertext")?;
  if nonce.len() != 12 {
    return Err("MH-BACKUP-01".to_string());
  }
  let key = hash_pin(password, &salt, iterations);
  let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "MH-BACKUP-01".to_string())?;
  let plain = cipher
    .decrypt(Nonce::from_slice(&nonce), ciphertext.as_slice())
    .map_err(|_| "MH-BACKUP-01".to_string())?;
  String::from_utf8(plain).map_err(|_| "MH-BACKUP-01".to_string())
}

/// Kunci aplikasi PIN (+ biometrik sebagai gerbang tambahan di Android).
/// Verifier PIN (PBKDF2-HMAC-SHA256, salt acak) disimpan terenkripsi
/// dengan kunci data di file terpisah; tidak pernah masuk snapshot UI.
/// Lupa PIN tidak membuka sesi: pemulihan hanya reset data aplikasi
/// dari pengaturan Android, dicatat sebagai batasan yang diketahui.
pub struct AppLock {
  path: PathBuf,
  key: DataKey,
  record: Mutex<Option<LockRecord>>,
  locked: Arc<AtomicBool>,
  /// File PIN ada tetapi rusak/tidak terbaca: tetap terkunci, bukan
  /// dianggap "belum ada PIN". Pemulihan hanya reset data aplikasi.
  corrupt: bool,
}

fn now_ms() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map(|d| d.as_millis() as u64)
    .unwrap_or(0)
}

fn hash_pin(pin: &str, salt: &[u8], iterations: u32) -> [u8; 32] {
  let mut out = [0u8; 32];
  pbkdf2_hmac::<Sha256>(pin.as_bytes(), salt, iterations, &mut out);
  out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
  if a.len() != b.len() {
    return false;
  }
  let mut diff = 0u8;
  for i in 0..a.len() {
    diff |= a[i] ^ b[i];
  }
  diff == 0
}

impl AppLock {
  pub fn load(directory: &Path, key: DataKey) -> Self {
    let path = directory.join("app-lock.json");
    // Bedakan "belum ada PIN" (file tidak ada) dari file korup:
    // korup = terkunci + error, tidak pernah terbuka diam-diam.
    let (record, corrupt) = match std::fs::read_to_string(&path) {
      Err(e) if e.kind() == std::io::ErrorKind::NotFound => (None, false),
      Err(_) => (None, true),
      Ok(stored) => {
        let parsed = is_encrypted(&stored)
          .then(|| decrypt_text(&key, &stored).ok())
          .flatten()
          .and_then(|plain| serde_json::from_str::<LockRecord>(&plain).ok())
          .filter(|r| {
            (MIN_KDF_ITERATIONS..=MAX_KDF_ITERATIONS).contains(&r.iterations)
              && B64.decode(&r.salt_b64).is_ok_and(|s| !s.is_empty())
              && B64.decode(&r.hash_b64).is_ok_and(|h| h.len() == 32)
          });
        let corrupt = parsed.is_none();
        (parsed, corrupt)
      }
    };
    let locked = record.is_some() || corrupt;
    Self {
      path,
      key,
      record: Mutex::new(record),
      locked: Arc::new(AtomicBool::new(locked)),
      corrupt,
    }
  }

  fn persist(&self, record: &Option<LockRecord>) -> Result<(), String> {
    match record {
      Some(record) => {
        let plain = serde_json::to_string(record).map_err(|_| "MH-LOCK-07")?;
        let stored = encrypt_text(&self.key, &plain)?;
        // Tulis atomik: temp di folder sama + fsync + rename, supaya
        // crash di tengah tulis tidak menghasilkan file PIN korup.
        let tmp = self.path.with_extension("json.tmp");
        let write_tmp = || -> std::io::Result<()> {
          use std::io::Write;
          let mut file = std::fs::File::create(&tmp)?;
          #[cfg(unix)]
          {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
          }
          file.write_all(stored.as_bytes())?;
          file.sync_all()
        };
        if write_tmp().is_err() || std::fs::rename(&tmp, &self.path).is_err() {
          let _ = std::fs::remove_file(&tmp);
          return Err("MH-LOCK-07".to_string());
        }
        #[cfg(unix)]
        if let Some(parent) = self.path.parent() {
          if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
          }
        }
        Ok(())
      }
      None => match std::fs::remove_file(&self.path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("MH-LOCK-07".to_string()),
      },
    }
  }

  pub fn state(&self) -> LockState {
    let record = self.record.lock().unwrap_or_else(|e| e.into_inner());
    let retry_after_secs = record
      .as_ref()
      .map(|r| r.locked_until_ms.saturating_sub(now_ms()).div_ceil(1000))
      .unwrap_or(0);
    LockState {
      pin_set: record.is_some() || self.corrupt,
      locked: self.locked.load(Ordering::SeqCst),
      biometric_enabled: record.as_ref().is_some_and(|r| r.biometric_enabled),
      retry_after_secs,
    }
  }

  pub fn is_locked(&self) -> bool {
    self.locked.load(Ordering::SeqCst)
  }

  /// Flag bersama untuk cek ulang tepat sebelum notifikasi tampil.
  pub fn locked_flag(&self) -> Arc<AtomicBool> {
    Arc::clone(&self.locked)
  }

  pub fn ensure_unlocked(&self) -> Result<(), String> {
    if self.is_locked() {
      Err("MH-LOCK-01".to_string())
    } else {
      Ok(())
    }
  }

  pub fn set_pin(&self, pin: &str, biometric_enabled: bool) -> Result<LockState, String> {
    // Mengganti PIN hanya saat tidak terkunci (atau belum ada PIN).
    self.ensure_unlocked()?;
    if pin.len() < 4 || pin.len() > 12 || !pin.bytes().all(|b| b.is_ascii_digit()) {
      return Err("MH-LOCK-07".to_string());
    }
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    let record = LockRecord {
      salt_b64: B64.encode(salt),
      hash_b64: B64.encode(hash_pin(pin, &salt, PIN_ITERATIONS)),
      iterations: PIN_ITERATIONS,
      biometric_enabled,
      failed_attempts: 0,
      locked_until_ms: 0,
    };
    self.persist(&Some(record.clone()))?;
    *self.record.lock().unwrap_or_else(|e| e.into_inner()) = Some(record);
    Ok(self.state())
  }

  /// Verifikasi PIN dengan backoff/failed attempts yang sama untuk
  /// unlock dan disable. Ok(true)=benar (hitungan direset di record),
  /// Ok(false)=salah (hitungan/backoff diperbarui di record);
  /// pemanggil wajib persist record sesudahnya.
  fn verify_pin(record: &mut LockRecord, pin: &str) -> Result<bool, String> {
    if record.locked_until_ms > now_ms() {
      return Err("MH-LOCK-03".to_string());
    }
    // Batas digit sebelum PBKDF2: PIN sah 4-12 digit (set_pin);
    // input raksasa/non-digit langsung gagal tanpa hashing mahal,
    // tetap dihitung sebagai percobaan salah di bawah.
    let format_ok =
      (4..=12).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit());
    let salt = B64.decode(&record.salt_b64).map_err(|_| "MH-LOCK-07")?;
    let expected = B64.decode(&record.hash_b64).map_err(|_| "MH-LOCK-07")?;
    let actual = if format_ok {
      hash_pin(pin, &salt, record.iterations)
    } else {
      [0u8; 32]
    };
    if format_ok && constant_time_eq(&actual, &expected) {
      record.failed_attempts = 0;
      record.locked_until_ms = 0;
      Ok(true)
    } else {
      record.failed_attempts += 1;
      if record.failed_attempts >= MAX_FAILED_BEFORE_BACKOFF {
        // Backoff persisten: restart aplikasi tidak mereset hitungan.
        let extra = record.failed_attempts - MAX_FAILED_BEFORE_BACKOFF;
        record.locked_until_ms = now_ms() + (30u64 << extra.min(5)) * 1000;
      }
      Ok(false)
    }
  }

  pub fn unlock_with_pin(&self, pin: &str) -> Result<LockState, String> {
    if self.corrupt {
      return Err("MH-LOCK-07".to_string());
    }
    let mut guard = self.record.lock().unwrap_or_else(|e| e.into_inner());
    let Some(record) = guard.as_mut() else {
      self.locked.store(false, Ordering::SeqCst);
      drop(guard);
      return Ok(self.state());
    };
    match Self::verify_pin(record, pin)? {
      true => {
        let snapshot = record.clone();
        drop(guard);
        // Persist reset hitungan best-effort: PIN benar tidak boleh
        // tetap terkunci hanya karena tulis file gagal sesaat.
        let _ = self.persist(&Some(snapshot));
        self.locked.store(false, Ordering::SeqCst);
        Ok(self.state())
      }
      false => {
        let snapshot = record.clone();
        drop(guard);
        let _ = self.persist(&Some(snapshot));
        Err("MH-LOCK-02".to_string())
      }
    }
  }

  /// Matikan kunci: PIN wajib benar (backoff sama seperti unlock),
  /// lalu record + file app-lock.json dihapus dan tidak terkunci.
  /// Tanpa PIN sudah mati: idempoten Ok.
  pub fn disable_with_pin(&self, pin: &str) -> Result<LockState, String> {
    if self.corrupt {
      return Err("MH-LOCK-07".to_string());
    }
    let mut guard = self.record.lock().unwrap_or_else(|e| e.into_inner());
    let Some(record) = guard.as_mut() else {
      self.locked.store(false, Ordering::SeqCst);
      drop(guard);
      return Ok(self.state());
    };
    match Self::verify_pin(record, pin)? {
      true => {
        self.persist(&None)?;
        *guard = None;
        self.locked.store(false, Ordering::SeqCst);
        drop(guard);
        Ok(self.state())
      }
      false => {
        let snapshot = record.clone();
        drop(guard);
        let _ = self.persist(&Some(snapshot));
        Err("MH-LOCK-02".to_string())
      }
    }
  }

  /// Matikan kunci sesudah prompt biometrik Android sukses.
  pub fn disable_verified(&self) -> Result<LockState, String> {
    if self.corrupt {
      return Err("MH-LOCK-07".to_string());
    }
    let mut guard = self.record.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(record) = guard.as_ref() {
      if !record.biometric_enabled {
        return Err("MH-LOCK-06".to_string());
      }
      self.persist(&None)?;
      *guard = None;
    }
    self.locked.store(false, Ordering::SeqCst);
    drop(guard);
    Ok(self.state())
  }

  /// Toggle biometrik hanya bila PIN ada dan aplikasi tidak terkunci.
  pub fn set_biometric_enabled(&self, enabled: bool) -> Result<LockState, String> {
    self.ensure_unlocked()?;
    let mut guard = self.record.lock().unwrap_or_else(|e| e.into_inner());
    let Some(record) = guard.as_mut() else {
      return Err("MH-LOCK-07".to_string());
    };
    let mut updated = record.clone();
    updated.biometric_enabled = enabled;
    self.persist(&Some(updated.clone()))?;
    *record = updated;
    drop(guard);
    Ok(self.state())
  }

  pub fn unlock_with_biometric(&self) -> Result<LockState, String> {
    // Dipanggil hanya setelah prompt biometrik Android sukses.
    if self.corrupt {
      return Err("MH-LOCK-07".to_string());
    }
    let mut guard = self.record.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(record) = guard.as_mut() {
      if !record.biometric_enabled {
        return Err("MH-LOCK-06".to_string());
      }
      record.failed_attempts = 0;
      record.locked_until_ms = 0;
      let snapshot = record.clone();
      drop(guard);
      self.persist(&Some(snapshot))?;
    } else {
      drop(guard);
    }
    self.locked.store(false, Ordering::SeqCst);
    Ok(self.state())
  }

  pub fn lock(&self) -> LockState {
    if self.corrupt
      || self.record.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    {
      self.locked.store(true, Ordering::SeqCst);
    }
    self.state()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn encrypt_roundtrip_and_wrong_key_fails() {
    let key = [7u8; 32];
    let stored = encrypt_text(&key, "{\"alias\":\"rahasia\"}").unwrap();
    assert!(is_encrypted(&stored));
    assert!(!stored.contains("rahasia"));
    assert_eq!(decrypt_text(&key, &stored).unwrap(), "{\"alias\":\"rahasia\"}");
    assert!(decrypt_text(&[8u8; 32], &stored).is_err());
  }

  #[test]
  fn pin_lock_wrong_then_right_and_persists() {
    let dir = std::env::temp_dir().join(format!("musehub-lock-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let key = [3u8; 32];
    let lock = AppLock::load(&dir, key);
    assert!(!lock.state().pin_set);
    lock.set_pin("123456", true).unwrap();
    lock.lock();
    assert!(lock.is_locked());
    assert_eq!(lock.unlock_with_pin("000000").unwrap_err(), "MH-LOCK-02");
    assert!(lock.is_locked());
    lock.unlock_with_pin("123456").unwrap();
    assert!(!lock.is_locked());
    // Restart: PIN tetap ada dan aplikasi mulai terkunci.
    let reopened = AppLock::load(&dir, key);
    assert!(reopened.state().pin_set);
    assert!(reopened.is_locked());
    let raw = std::fs::read_to_string(dir.join("app-lock.json")).unwrap();
    assert!(is_encrypted(&raw));
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn disable_pin_wrong_keeps_record_right_removes_and_restart_unlocked() {
    let dir = std::env::temp_dir().join(format!("musehub-disable-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let key = [4u8; 32];
    let lock = AppLock::load(&dir, key);
    // Fresh install tanpa PIN: tidak terkunci, disable idempoten.
    assert!(!lock.state().pin_set && !lock.is_locked());
    lock.disable_with_pin("123456").unwrap();
    lock.set_pin("123456", false).unwrap();
    lock.set_biometric_enabled(true).unwrap();
    assert!(lock.state().biometric_enabled);
    lock.lock();
    // Terkunci: toggle biometrik ditolak.
    assert_eq!(lock.set_biometric_enabled(false).unwrap_err(), "MH-LOCK-01");
    // PIN salah: ditolak, record + file tetap, tetap terkunci.
    assert_eq!(lock.disable_with_pin("000000").unwrap_err(), "MH-LOCK-02");
    assert!(lock.state().pin_set && lock.is_locked());
    assert!(dir.join("app-lock.json").exists());
    // PIN benar: record + file hilang, tidak terkunci.
    let state = lock.disable_with_pin("123456").unwrap();
    assert!(!state.pin_set && !state.locked && !state.biometric_enabled);
    assert!(!dir.join("app-lock.json").exists());
    // Restart: tidak pinSet dan tidak terkunci.
    let reopened = AppLock::load(&dir, key);
    assert!(!reopened.state().pin_set && !reopened.is_locked());
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn corrupt_pin_record_stays_locked_not_open() {
    let dir = std::env::temp_dir().join(format!("musehub-corrupt-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let key = [5u8; 32];
    for isi in ["bukan-json", "{\"saltB64\":\"x\"}", "enc:v1:rusak:rusak"] {
      std::fs::write(dir.join("app-lock.json"), isi).unwrap();
      let lock = AppLock::load(&dir, key);
      assert!(lock.state().pin_set, "{isi}");
      assert!(lock.is_locked(), "{isi}");
      assert_eq!(lock.unlock_with_pin("123456").unwrap_err(), "MH-LOCK-07");
      assert_eq!(lock.unlock_with_biometric().unwrap_err(), "MH-LOCK-07");
      assert_eq!(lock.disable_with_pin("123456").unwrap_err(), "MH-LOCK-07");
      assert!(lock.set_pin("123456", false).is_err());
      assert!(lock.is_locked());
    }
    // File tidak ada = memang belum ada PIN, tidak terkunci.
    std::fs::remove_file(dir.join("app-lock.json")).unwrap();
    let lock = AppLock::load(&dir, key);
    assert!(!lock.state().pin_set && !lock.is_locked());
    // Tulis atomik tidak meninggalkan file temp.
    lock.set_pin("123456", false).unwrap();
    assert!(!dir.join("app-lock.json.tmp").exists());
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn aad_binds_ciphertext_to_context_and_low_kdf_rejected() {
    let key = [7u8; 32];
    let stored = encrypt_text_aad(&key, "messages\u{0}group:g1\u{0}m1", "isi").unwrap();
    assert!(is_encrypted_v2(&stored));
    assert_eq!(
      decrypt_text_aad(&key, "messages\u{0}group:g1\u{0}m1", &stored).unwrap(),
      "isi"
    );
    assert!(decrypt_text_aad(&key, "messages\u{0}group:g2\u{0}m1", &stored).is_err());
    let backup = encrypt_with_password("password-benar", "{}").unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&backup).unwrap();
    value["iterations"] = serde_json::json!(1);
    assert!(decrypt_with_password("password-benar", &value.to_string()).is_err());
    assert!(encrypt_with_password(&"x".repeat(2_000), "{}").is_err());
  }

  #[test]
  fn unlock_without_pin_record_does_not_deadlock() {
    let dir = std::env::temp_dir().join(format!("musehub-nopin-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lock = AppLock::load(&dir, [6u8; 32]);
    assert!(!lock.unlock_with_pin("123456").unwrap().locked);
    assert!(!lock.unlock_with_biometric().unwrap().locked);
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn backup_encrypt_roundtrip_format_and_wrong_password_fails() {
    let stored = encrypt_with_password("password-benar", "{\"accounts\":[]}").unwrap();
    let value: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(value["format"], "musehub-backup-v1");
    assert_eq!(value["iterations"], PIN_ITERATIONS);
    for field in ["salt", "nonce", "ciphertext"] {
      assert!(B64.decode(value[field].as_str().unwrap()).is_ok(), "{field}");
    }
    assert!(!stored.contains("accounts"));
    assert_eq!(
      decrypt_with_password("password-benar", &stored).unwrap(),
      "{\"accounts\":[]}"
    );
    assert!(decrypt_with_password("password-salah", &stored).is_err());
  }
}
