use crate::storage::{now_ms, AccountRecord, GroupChatRecord, NoteRecord, PromptTemplate};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD};
use base64::Engine;
use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Mutex as StdMutex, OnceLock};
use std::time::Duration;
type _HmacCheck = Hmac<Sha256>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncAppPreferences {
  #[serde(default)]
  pub minimize_to_tray: Option<bool>,
  #[serde(default)]
  pub prevent_sleep: Option<bool>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub global_shortcut: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub ui_zoom_percent: Option<u16>,
  #[serde(default)]
  pub auto_approve: Option<bool>,
  #[serde(default)]
  pub shared_ip_warning_enabled: Option<bool>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub max_warm_desktop_views: Option<u8>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub idle_reclaim_mins: Option<u16>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub silent_sync_interval_mins: Option<u16>,
  #[serde(default)]
  pub enable_protocol_transport: Option<bool>,
  #[serde(default)]
  pub reply_notification_enabled: Option<bool>,
  #[serde(default)]
  pub reply_sound_enabled: Option<bool>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reply_sound_preset: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reply_sound_volume: Option<u8>,
  #[serde(default)]
  pub notify_only_when_background: Option<bool>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub translation_engine: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub translation_target_lang: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub translation_secondary_lang: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub translation_muse_uuids: Vec<String>,
  #[serde(default)]
  pub muse_video_auto_switch_enabled: Option<bool>,
  #[serde(default)]
  pub muse_direct_include_history: Option<bool>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub muse_video_switch_scope: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub muse_video_switch_group: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub muse_video_cooldown_hours: Option<u16>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub muse_video_max_switches: Option<u8>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub user_avatar_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncAppConfigBundle {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub preferences: Option<SyncAppPreferences>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncBundlePayload {
  pub schema_version: u32,
  pub exported_at_ms: u64,
  pub source_platform: String,
  pub accounts: Vec<AccountRecord>,
  #[serde(default)]
  pub group_chats: Vec<GroupChatRecord>,
  #[serde(default)]
  pub prompt_templates: Vec<PromptTemplate>,
  #[serde(default)]
  pub notes: Vec<NoteRecord>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub provider_order: Vec<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub app_config: Option<SyncAppConfigBundle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedSyncEnvelope {
  pub magic: String,
  pub version: u32,
  pub kdf: String,
  pub iterations: u32,
  pub cipher: String,
  pub salt_b64: String,
  pub nonce_b64: String,
  pub ciphertext_b64: String,
  pub created_at_ms: u64,
  pub source_platform: String,
  pub account_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSyncBundleResponse {
  pub filename: String,
  pub saved_path: Option<String>,
  pub download_id: Option<u64>,
  pub bundle_json: String,
  pub account_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncImportSummary {
  pub added_accounts: usize,
  pub updated_accounts: usize,
  pub merged_groups: usize,
  #[serde(default)]
  pub restored_app_config: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]


#[derive(Debug, Clone)]




#[derive(Debug)]


#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]


#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]





pub fn encrypt_sync_bundle(payload: &SyncBundlePayload, passphrase: &str) -> Result<String, String> {
  let raw_json = serde_json::to_vec(payload).map_err(|e| format!("序列化同步数据失败: {e}"))?;
  let (plaintext, bundle_version) = if raw_json.len() > SYNC_BUNDLE_GZIP_THRESHOLD_BYTES {
    use std::io::Write as _;
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    if enc.write_all(&raw_json).is_ok() {
      match enc.finish() {
      }
    } else {
    }
  } else {
  };

  let mut salt = [0u8; 16];
  let mut nonce_bytes = [0u8; 12];
  OsRng.fill_bytes(&mut salt);
  OsRng.fill_bytes(&mut nonce_bytes);

  let mut key = [0u8; 32];
  pbkdf2_hmac::<Sha256>(pass.as_bytes(), &salt, PBKDF2_ITERATIONS, &mut key);

  let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "初始化加密器失败".to_string())?;
  let nonce = Nonce::from_slice(&nonce_bytes);
  let ciphertext = cipher
    .encrypt(nonce, plaintext.as_ref())
    .map_err(|_| "加密同步数据失败".to_string())?;

  let env = EncryptedSyncEnvelope {
    version: bundle_version,
    kdf: "pbkdf2-sha256".to_string(),
    iterations: PBKDF2_ITERATIONS,
    cipher: "aes-256-gcm".to_string(),
    salt_b64: B64.encode(salt),
    nonce_b64: B64.encode(nonce_bytes),
    ciphertext_b64: B64.encode(ciphertext),
    created_at_ms: payload.exported_at_ms,
    source_platform: payload.source_platform.clone(),
    account_count: payload.accounts.len(),
  };

  serde_json::to_string(&env).map_err(|e| format!("生成加密包失败: {e}"))
}

pub fn decrypt_sync_bundle(bundle_json: &str, passphrase: &str) -> Result<SyncBundlePayload, String> {
  let trimmed = bundle_json.trim();
  if trimmed.is_empty() {
    return Err("同步备份内容不能为空".to_string());
  }
  if trimmed.len() > MAX_SYNC_BODY_BYTES {
    return Err("同步备份文件过大".to_string());
  }
  let env: EncryptedSyncEnvelope =
  {
    return Err("不支持的同步备份版本".to_string());
  }
  if env.cipher != "aes-256-gcm" || env.kdf != "pbkdf2-sha256" {
    return Err("不支持的加密算法".to_string());
  }
  if !(10_000..=1_000_000).contains(&env.iterations) {
    return Err("同步备份加密参数无效".to_string());
  }

  let salt = B64
    .decode(env.salt_b64.trim())
    .map_err(|_| "同步备份数据损坏（salt）".to_string())?;
  let nonce_bytes = B64
    .decode(env.nonce_b64.trim())
    .map_err(|_| "同步备份数据损坏（nonce）".to_string())?;
  let ciphertext = B64
    .decode(env.ciphertext_b64.trim())
    .map_err(|_| "同步备份数据损坏（ciphertext）".to_string())?;
  if nonce_bytes.len() != 12 {
    return Err("同步备份 nonce 长度无效".to_string());
  }

  let mut key = [0u8; 32];
  pbkdf2_hmac::<Sha256>(pass.as_bytes(), &salt, env.iterations, &mut key);
  let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "初始化解密器失败".to_string())?;
  let nonce = Nonce::from_slice(&nonce_bytes);
  let plaintext = cipher
    .decrypt(nonce, ciphertext.as_ref())
    .map_err(|_| "同步口令错误或备份文件已损坏".to_string())?;

  let json_bytes = if plaintext.starts_with(&[0x1f, 0x8b]) {
    use std::io::Read as _;
    let dec = flate2::read::GzDecoder::new(plaintext.as_slice());
    let mut out = Vec::new();
    dec
      .take((MAX_SYNC_DECOMPRESSED_BYTES + 1) as u64)
      .read_to_end(&mut out)
      .map_err(|_| "同步备份解压失败".to_string())?;
    if out.len() > MAX_SYNC_DECOMPRESSED_BYTES {
      return Err("同步备份解压后体积过大".to_string());
    }
    out
  } else {
    plaintext
  };

  serde_json::from_slice::<SyncBundlePayload>(&json_bytes)
    .map_err(|e| format!("同步备份内容解析失败: {e}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EncryptedEventEnvelope {
  v: u8,
  cipher: String,
  salt_b64: String,
  nonce_b64: String,
  ciphertext_b64: String,
}

fn cached_event_master_key(passphrase: &str, scope: &str) -> [u8; 32] {
  static CACHE: OnceLock<StdMutex<HashMap<(String, String), [u8; 32]>>> = OnceLock::new();
  let map = CACHE.get_or_init(|| StdMutex::new(HashMap::new()));
  let key_id = (passphrase.to_string(), scope.to_string());
  if let Ok(guard) = map.lock() {
    if let Some(hit) = guard.get(&key_id) {
      return *hit;
    }
  }
  let mut master = [0u8; 32];
  pbkdf2_hmac::<Sha256>(
    passphrase.as_bytes(),
    salt_str.as_bytes(),
    PBKDF2_ITERATIONS,
    &mut master,
  );
  if let Ok(mut guard) = map.lock() {
    if guard.len() >= 16 {
      guard.clear();
    }
    guard.insert(key_id, master);
  }
  master
}

fn derive_event_subkey(master: &[u8; 32], salt: &[u8]) -> Result<[u8; 32], String> {
  let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(master)
    .map_err(|_| "初始化事件密钥派生失败".to_string())?;
  mac.update(salt);
  let bytes = mac.finalize().into_bytes();
  let mut out = [0u8; 32];
  out.copy_from_slice(&bytes[..32]);
  Ok(out)
}

pub fn encrypt_sync_event_json<T: Serialize>(
  value: &T,
  passphrase: &str,
  scope: &str,
) -> Result<String, String> {
  let plaintext =
    serde_json::to_vec(value).map_err(|e| format!("序列化增量事件失败: {e}"))?;
  let master = cached_event_master_key(&pass, scope);
  let mut salt = [0u8; 16];
  OsRng.fill_bytes(&mut salt);
  let mut nonce_bytes = [0u8; 12];
  OsRng.fill_bytes(&mut nonce_bytes);
  let subkey = derive_event_subkey(&master, &salt)?;
  let cipher = Aes256Gcm::new_from_slice(&subkey)
    .map_err(|_| "初始化事件加密器失败".to_string())?;
  let nonce = Nonce::from_slice(&nonce_bytes);
  let ciphertext = cipher
    .encrypt(nonce, plaintext.as_ref())
    .map_err(|_| "加密增量事件失败".to_string())?;
  let env = EncryptedEventEnvelope {
    v: 1,
    cipher: "aes-256-gcm".to_string(),
    salt_b64: B64.encode(salt),
    nonce_b64: B64.encode(nonce_bytes),
    ciphertext_b64: B64.encode(ciphertext),
  };
  serde_json::to_string(&env).map_err(|e| format!("编码增量事件失败: {e}"))
}

pub fn decrypt_sync_event_json<T: DeserializeOwned>(
  ciphertext_json: &str,
  passphrase: &str,
  scope: &str,
) -> Result<T, String> {
  let env: EncryptedEventEnvelope = serde_json::from_str(ciphertext_json.trim())
    .map_err(|_| "增量事件密文格式无效".to_string())?;
  if env.v != 1 || env.cipher != "aes-256-gcm" {
    return Err("不支持的增量事件加密版本".to_string());
  }
  let salt = B64
    .decode(env.salt_b64.trim())
    .map_err(|_| "增量事件 salt 损坏".to_string())?;
  let nonce_bytes = B64
    .decode(env.nonce_b64.trim())
    .map_err(|_| "增量事件 nonce 损坏".to_string())?;
  let ciphertext = B64
    .decode(env.ciphertext_b64.trim())
    .map_err(|_| "增量事件密文损坏".to_string())?;
  if nonce_bytes.len() != 12 || salt.len() < 8 {
    return Err("增量事件加密参数长度无效".to_string());
  }
  let master = cached_event_master_key(&pass, scope);
  let subkey = derive_event_subkey(&master, &salt)?;
  let cipher = Aes256Gcm::new_from_slice(&subkey)
    .map_err(|_| "初始化事件解密器失败".to_string())?;
  let nonce = Nonce::from_slice(&nonce_bytes);
  let plaintext = cipher
    .decrypt(nonce, ciphertext.as_ref())
    .map_err(|_| "同步口令不匹配或增量事件已损坏".to_string())?;
  serde_json::from_slice::<T>(&plaintext).map_err(|_| "解析增量事件内容失败".to_string())
}

pub const MAX_SYNC_BLOB_RAW_BYTES: usize = 14 * 1024 * 1024;

pub fn sha256_hex_bytes(bytes: &[u8]) -> String {
  let digest = Sha256::digest(bytes);
  digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn encrypt_sync_blob_envelope(
  plaintext: &[u8],
  passphrase: &str,
  scope: &str,
) -> Result<(String, String), String> {
  if plaintext.is_empty() {
    return Err("附件内容为空".to_string());
  }
  if plaintext.len() > MAX_SYNC_BLOB_RAW_BYTES {
    return Err("附件体积超出 14MB 同步上限".to_string());
  }
  let master = cached_event_master_key(&pass, scope);
  let plain_hash = Sha256::digest(plaintext);
  let salt_full = derive_event_subkey(&master, &[b"salt:", plain_hash.as_slice()].concat())?;
  let mut salt = [0u8; 16];
  salt.copy_from_slice(&salt_full[..16]);
  let subkey = derive_event_subkey(&master, &salt)?;
  let nonce_full = derive_event_subkey(&subkey, &[b"nonce:", plain_hash.as_slice()].concat())?;
  let mut nonce_bytes = [0u8; 12];
  nonce_bytes.copy_from_slice(&nonce_full[..12]);
  let cipher = Aes256Gcm::new_from_slice(&subkey)
    .map_err(|_| "初始化附件加密器失败".to_string())?;
  let ciphertext = cipher
    .encrypt(Nonce::from_slice(&nonce_bytes), plaintext)
    .map_err(|_| "加密附件失败".to_string())?;
  let env = EncryptedEventEnvelope {
    v: 1,
    cipher: "aes-256-gcm".to_string(),
    salt_b64: B64.encode(salt),
    nonce_b64: B64.encode(nonce_bytes),
    ciphertext_b64: B64.encode(ciphertext),
  };
  let envelope_json =
    serde_json::to_string(&env).map_err(|e| format!("编码加密附件失败: {e}"))?;
  let blob_sha256 = sha256_hex_bytes(envelope_json.as_bytes());
  Ok((blob_sha256, envelope_json))
}

pub fn decrypt_sync_blob_envelope(
  envelope_json: &str,
  passphrase: &str,
  scope: &str,
) -> Result<Vec<u8>, String> {
  let env: EncryptedEventEnvelope = serde_json::from_str(envelope_json.trim())
    .map_err(|_| "同步附件密文格式无效".to_string())?;
  if env.v != 1 || env.cipher != "aes-256-gcm" {
    return Err("不支持的同步附件加密版本".to_string());
  }
  let salt = B64
    .decode(env.salt_b64.trim())
    .map_err(|_| "同步附件 salt 损坏".to_string())?;
  let nonce_bytes = B64
    .decode(env.nonce_b64.trim())
    .map_err(|_| "同步附件 nonce 损坏".to_string())?;
  let ciphertext = B64
    .decode(env.ciphertext_b64.trim())
    .map_err(|_| "同步附件密文损坏".to_string())?;
  if nonce_bytes.len() != 12 || salt.len() < 8 {
    return Err("同步附件加密参数长度无效".to_string());
  }
  let master = cached_event_master_key(&pass, scope);
  let subkey = derive_event_subkey(&master, &salt)?;
  let cipher = Aes256Gcm::new_from_slice(&subkey)
    .map_err(|_| "初始化附件解密器失败".to_string())?;
  cipher
    .decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_ref())
    .map_err(|_| "同步口令不匹配或附件密文已损坏".to_string())
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::providers::ProviderId;
  use crate::storage::AuthState;

  #[test]
  fn encrypt_decrypt_roundtrip_and_wrong_passphrase() {
    let payload = SyncBundlePayload {
      schema_version: 1,
      exported_at_ms: 1700000000000,
      source_platform: "android".to_string(),
      accounts: vec![AccountRecord {
        provider_id: ProviderId::muse(),
        uuid: "11111111-1111-4111-8111-111111111111".to_string(),
        alias: "work@example.com".to_string(),
        account_email: None,
        group_name: None,
        created_at_ms: 1700000000000,
        auto_alias: false,
        timezone: None,
        avatar_url: None,
        role: None,
        avatar_color: None,
        profile_avatar_url: None,
        background_url: None,
        quota_text: None,
        quota_percent: None,
        quota_detail: None,
      quota_synced_at_ms: None,
        auth_state: AuthState::Authenticated,
        auth_updated_at_ms: 0,
        cookie_expires_at_ms: None,
        cookie_session_only: false,
        lightweight_chat: false,
        video_quota_cooldown_until_ms: None,
        video_quota_cooldown_kind: None,
        video_quota_cooldown_reason: None,
        video_quota_streak: 0,
        video_completed_timestamps_ms: Vec::new(),
        video_observed_daily_cap: None,
      }],
      group_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      provider_order: Vec::new(),
      app_config: None,
    };
    let encrypted = encrypt_sync_bundle(&payload, "correct horse").expect("encrypt");
    let err = decrypt_sync_bundle(&encrypted, "wrong").expect_err("wrong passphrase must fail");
    assert!(!err.is_empty());
    let dec = decrypt_sync_bundle(&encrypted, "correct horse").expect("decrypt");
    assert_eq!(dec.accounts.len(), 1);
    assert_eq!(dec.accounts[0].alias, "work@example.com");
  }
}
