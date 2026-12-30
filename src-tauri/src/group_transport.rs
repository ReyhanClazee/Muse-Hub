use crate::storage::AccountKey;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ResolvedMemberTransport {
  WebView { key: AccountKey },
}

/// Batas turn grup bersamaan (semua grup): cukup paralel untuk diskusi,
/// tidak sampai 30 turn protokol sekaligus di HP.
pub const MAX_CONCURRENT_GROUP_TURNS: usize = 4;

pub fn group_turn_semaphore() -> Arc<tokio::sync::Semaphore> {
  static SEM: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
  Arc::clone(SEM.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_GROUP_TURNS))))
}

/// Token batal per ronde/pesan grup: (group_id, msg_id) yang dibatalkan
/// (Stop, hapus/logout/clear). Dicek sebelum submit, auto-approve, dan
/// sebelum menulis hasil; mutasi sesudah batal ditolak guard terminal.
fn cancelled_group_turns() -> &'static Mutex<HashSet<(String, String)>> {
  static SET: OnceLock<Mutex<HashSet<(String, String)>>> = OnceLock::new();
  SET.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn cancel_group_turn(group_id: &str, msg_id: &str) {
  if let Ok(mut set) = cancelled_group_turns().lock() {
    if set.len() > 8192 {
      set.clear();
    }
    set.insert((group_id.to_string(), msg_id.to_string()));
  }
}

pub fn is_group_turn_cancelled(group_id: &str, msg_id: &str) -> bool {
  cancelled_group_turns()
    .lock()
    .map(|set| set.contains(&(group_id.to_string(), msg_id.to_string())))
    .unwrap_or(false)
}

/// Retry eksplisit pengguna menghidupkan lagi pesan yang pernah dibatalkan.
pub fn clear_group_turn_cancel(group_id: &str, msg_id: &str) {
  if let Ok(mut set) = cancelled_group_turns().lock() {
    set.remove(&(group_id.to_string(), msg_id.to_string()));
  }
}

pub fn forget_group_turn_cancels(group_id: &str) {
  if let Ok(mut set) = cancelled_group_turns().lock() {
    set.retain(|(gid, _)| gid != group_id);
  }
}

/// Fingerprint payload per clientMsgId grup (T-15): ID sama + payload
/// sama = duplikat jujur; ID sama + payload beda = ditolak. Registry
/// proses; sesudah restart dibandingkan dengan pesan tersimpan.
fn group_submission_fingerprints() -> &'static Mutex<HashMap<(String, String), u64>> {
  static MAP: OnceLock<Mutex<HashMap<(String, String), u64>>> = OnceLock::new();
  MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn group_submission_fingerprint(group_id: &str, client_msg_id: &str) -> Option<u64> {
  group_submission_fingerprints()
    .lock()
    .ok()
    .and_then(|map| map.get(&(group_id.to_string(), client_msg_id.to_string())).copied())
}

pub fn remember_group_submission_fingerprint(group_id: &str, client_msg_id: &str, fingerprint: u64) {
  if let Ok(mut map) = group_submission_fingerprints().lock() {
    if map.len() > 8192 {
      map.clear();
    }
    map.insert((group_id.to_string(), client_msg_id.to_string()), fingerprint);
  }
}
