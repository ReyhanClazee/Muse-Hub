use crate::storage::AccountKey;
use std::collections::{HashMap, HashSet, VecDeque};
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
/// Registry batal berurutan sisip: evict hanya yang tertua saat
/// penuh, bukan clear semua (token batal baru tidak ikut hilang).
struct CancelRegistry {
  order: VecDeque<(String, String)>,
  set: HashSet<(String, String)>,
}

fn cancelled_group_turns() -> &'static Mutex<CancelRegistry> {
  static REG: OnceLock<Mutex<CancelRegistry>> = OnceLock::new();
  REG.get_or_init(|| {
    Mutex::new(CancelRegistry {
      order: VecDeque::new(),
      set: HashSet::new(),
    })
  })
}

const MAX_CANCEL_TOKENS: usize = 8192;

pub fn cancel_group_turn(group_id: &str, msg_id: &str) {
  if let Ok(mut reg) = cancelled_group_turns().lock() {
    let key = (group_id.to_string(), msg_id.to_string());
    if reg.set.insert(key.clone()) {
      reg.order.push_back(key);
      while reg.set.len() > MAX_CANCEL_TOKENS {
        let Some(oldest) = reg.order.pop_front() else {
          break;
        };
        reg.set.remove(&oldest);
      }
    }
  }
}

pub fn is_group_turn_cancelled(group_id: &str, msg_id: &str) -> bool {
  cancelled_group_turns()
    .lock()
    .map(|reg| reg.set.contains(&(group_id.to_string(), msg_id.to_string())))
    .unwrap_or(false)
}

/// Retry eksplisit pengguna menghidupkan lagi pesan yang pernah dibatalkan.
pub fn clear_group_turn_cancel(group_id: &str, msg_id: &str) {
  if let Ok(mut reg) = cancelled_group_turns().lock() {
    let key = (group_id.to_string(), msg_id.to_string());
    reg.set.remove(&key);
    reg.order.retain(|k| k != &key);
  }
}

pub fn forget_group_turn_cancels(group_id: &str) {
  if let Ok(mut reg) = cancelled_group_turns().lock() {
    reg.set.retain(|(gid, _)| gid != group_id);
    reg.order.retain(|(gid, _)| gid != group_id);
  }
}

/// Fingerprint payload per clientMsgId grup (T-15): ID sama + payload
/// sama = duplikat jujur; ID sama + payload beda = ditolak. Registry
/// proses; sesudah restart dibandingkan dengan pesan tersimpan.
fn group_submission_fingerprints(
) -> &'static Mutex<(VecDeque<(String, String)>, HashMap<(String, String), u64>)> {
  static MAP: OnceLock<
    Mutex<(VecDeque<(String, String)>, HashMap<(String, String), u64>)>,
  > = OnceLock::new();
  MAP.get_or_init(|| Mutex::new((VecDeque::new(), HashMap::new())))
}

pub fn group_submission_fingerprint(group_id: &str, client_msg_id: &str) -> Option<u64> {
  group_submission_fingerprints()
    .lock()
    .ok()
    .and_then(|guard| {
      guard
        .1
        .get(&(group_id.to_string(), client_msg_id.to_string()))
        .copied()
    })
}

pub fn remember_group_submission_fingerprint(group_id: &str, client_msg_id: &str, fingerprint: u64) {
  if let Ok(mut guard) = group_submission_fingerprints().lock() {
    let (order, map) = &mut *guard;
    let key = (group_id.to_string(), client_msg_id.to_string());
    if map.insert(key.clone(), fingerprint).is_none() {
      order.push_back(key);
      while map.len() > MAX_CANCEL_TOKENS {
        let Some(oldest) = order.pop_front() else {
          break;
        };
        map.remove(&oldest);
      }
    }
  }
}
