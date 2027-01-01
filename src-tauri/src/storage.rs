use crate::providers::ProviderId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

mod database;
pub use database::{AccountStorage, MessageWrites};
pub const STORE_VERSION: u32 = 2;

fn default_true() -> bool {
  true
}

fn default_relay_hops() -> u8 {
  2
}

fn default_relay_max_revisits() -> u8 {
  3
}

pub const MAX_GROUP_RELAY_HOPS: u8 = 15;


fn default_silent_sync_interval_mins() -> u16 {
  15
}


fn default_auto_push_interval_mins() -> u16 {
  10
}



pub fn default_global_shortcut() -> String {
  #[cfg(target_os = "macos")]
  {
    "CommandOrControl+Shift+M".to_string()
  }
  #[cfg(not(target_os = "macos"))]
  {
    "CommandOrControl+Shift+M".to_string()
  }
}


pub const VALID_REPLY_SOUND_PRESETS: &[&str] = &["crystal", "pop", "marimba", "piano"];

pub fn normalize_reply_sound_preset(raw: &str) -> String {
  let normalized = raw.trim().to_ascii_lowercase();
  if VALID_REPLY_SOUND_PRESETS.contains(&normalized.as_str()) {
    normalized
  } else {
    "crystal".to_string()
  }
}

fn default_reply_sound_preset() -> String {
  "crystal".to_string()
}

pub const MIN_UI_ZOOM_PERCENT: u16 = 70;
pub const MAX_UI_ZOOM_PERCENT: u16 = 150;
pub const MIN_WARM_DESKTOP_VIEWS: u8 = 2;
pub const MAX_WARM_DESKTOP_VIEWS_LIMIT: u8 = 24;
#[cfg(windows)]
pub const DEFAULT_WARM_DESKTOP_VIEWS: u8 = 4;
#[cfg(not(windows))]
pub const DEFAULT_WARM_DESKTOP_VIEWS: u8 = 10;
pub const DEFAULT_IDLE_RECLAIM_MINS: u16 = 30;
pub const MAX_IDLE_RECLAIM_MINS: u16 = 180;

pub fn normalize_max_warm_desktop_views(raw: u8) -> u8 {
  raw.clamp(MIN_WARM_DESKTOP_VIEWS, MAX_WARM_DESKTOP_VIEWS_LIMIT)
}

pub fn normalize_idle_reclaim_mins(raw: u16) -> u16 {
  raw.min(MAX_IDLE_RECLAIM_MINS)
}

fn default_max_warm_desktop_views() -> u8 {
  DEFAULT_WARM_DESKTOP_VIEWS
}

fn default_idle_reclaim_mins() -> u16 {
  DEFAULT_IDLE_RECLAIM_MINS
}

pub fn normalize_ui_zoom_percent(raw: u16) -> u16 {
  raw.clamp(MIN_UI_ZOOM_PERCENT, MAX_UI_ZOOM_PERCENT)
}

fn default_ui_zoom_percent() -> u16 {
  100
}

fn default_reply_sound_volume() -> u8 {
  85
}

fn default_translation_engine() -> String {
  "free".to_string()
}

fn default_translation_target_lang() -> String {
  "zh-CN".to_string()
}

fn default_translation_secondary_lang() -> String {
  "en".to_string()
}


#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateTextResult {
  pub translated_text: String,
  pub engine: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub account_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchAccountCookieItem {
  #[serde(default)]
  pub alias: Option<String>,
  pub raw_cookies: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchImportAccountItemResult {
  pub index: usize,
  pub alias: String,
  pub ok: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub uuid: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchImportAccountsResult {
  pub snapshot: crate::ManagerSnapshot,
  pub total: usize,
  pub succeeded: usize,
  pub failed: usize,
  pub results: Vec<BatchImportAccountItemResult>,
}


fn default_muse_video_switch_scope() -> String {
  "same_group".to_string()
}

fn default_muse_video_cooldown_hours() -> u16 {
  24
}

fn default_muse_video_max_switches() -> u8 {
  3
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
  #[serde(default = "default_true")]
  pub minimize_to_tray: bool,
  #[serde(default)]
  pub prevent_sleep: bool,
  #[serde(default = "default_global_shortcut")]
  pub global_shortcut: String,
  #[serde(default = "default_ui_zoom_percent")]
  pub ui_zoom_percent: u16,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub download_directory: Option<PathBuf>,
  #[serde(default)]
  pub auto_approve: bool,
  #[serde(default = "default_true")]
  pub shared_ip_warning_enabled: bool,
  #[serde(default = "default_max_warm_desktop_views")]
  pub max_warm_desktop_views: u8,
  #[serde(default = "default_idle_reclaim_mins")]
  pub idle_reclaim_mins: u16,
  #[serde(default = "default_silent_sync_interval_mins")]
  pub silent_sync_interval_mins: u16,
  #[serde(default = "default_true")]
  pub enable_protocol_transport: bool,
  #[serde(default = "default_true")]
  pub reply_notification_enabled: bool,
  #[serde(default = "default_true")]
  pub reply_sound_enabled: bool,
  #[serde(default = "default_reply_sound_preset")]
  pub reply_sound_preset: String,
  #[serde(default = "default_reply_sound_volume")]
  pub reply_sound_volume: u8,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reply_sound_custom_name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reply_sound_custom_data_url: Option<String>,
  #[serde(default)]
  pub notify_only_when_background: bool,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub provider_order: Vec<String>,
  #[serde(default = "default_translation_engine")]
  pub translation_engine: String,
  #[serde(default = "default_translation_target_lang")]
  pub translation_target_lang: String,
  #[serde(default = "default_translation_secondary_lang")]
  pub translation_secondary_lang: String,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub translation_muse_uuids: Vec<String>,
  #[serde(default)]
  pub muse_video_auto_switch_enabled: bool,
  #[serde(default)]
  pub muse_direct_include_history: bool,
  #[serde(default = "default_muse_video_switch_scope")]
  pub muse_video_switch_scope: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub muse_video_switch_group: Option<String>,
  #[serde(default = "default_muse_video_cooldown_hours")]
  pub muse_video_cooldown_hours: u16,
  #[serde(default = "default_muse_video_max_switches")]
  pub muse_video_max_switches: u8,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub user_avatar_url: Option<String>,
}

impl Default for AppSettings {
  fn default() -> Self {
    Self {
      minimize_to_tray: true,
      prevent_sleep: false,
      global_shortcut: default_global_shortcut(),
      ui_zoom_percent: default_ui_zoom_percent(),
      download_directory: None,
      auto_approve: false,
      shared_ip_warning_enabled: true,
      max_warm_desktop_views: default_max_warm_desktop_views(),
      idle_reclaim_mins: default_idle_reclaim_mins(),
      silent_sync_interval_mins: default_silent_sync_interval_mins(),
      enable_protocol_transport: true,
      reply_notification_enabled: true,
      reply_sound_enabled: true,
      reply_sound_preset: default_reply_sound_preset(),
      reply_sound_volume: default_reply_sound_volume(),
      reply_sound_custom_name: None,
      reply_sound_custom_data_url: None,
      notify_only_when_background: false,
      provider_order: Vec::new(),
      translation_engine: default_translation_engine(),
      translation_target_lang: default_translation_target_lang(),
      translation_secondary_lang: default_translation_secondary_lang(),
      translation_muse_uuids: Vec::new(),
      muse_video_auto_switch_enabled: false,
      muse_direct_include_history: false,
      muse_video_switch_scope: default_muse_video_switch_scope(),
      muse_video_switch_group: None,
      muse_video_cooldown_hours: default_muse_video_cooldown_hours(),
      muse_video_max_switches: default_muse_video_max_switches(),
      user_avatar_url: None,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountKey {
  pub provider_id: ProviderId,
  pub uuid: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QuotaDetail {
  #[serde(default)]
  pub plan_label: String,
  #[serde(default)]
  pub plan_value: String,
  #[serde(default)]
  pub plan_subtext: Option<String>,
  #[serde(default)]
  pub plan_used_percent: Option<u8>,
  #[serde(default)]
  pub extra_label: Option<String>,
  #[serde(default)]
  pub extra_value: Option<String>,
  #[serde(default)]
  pub extra_subtext: Option<String>,
  #[serde(default)]
  pub extra_used_percent: Option<u8>,
}

impl crate::quota_sync::QuotaDetailLike for QuotaDetail {
  fn has_real_data(&self) -> bool {
    // plan_label saja tidak cukup: label fallback buatan klien.
    let real_text = |t: &str| {
      !t.trim().is_empty() && !crate::quota_sync::is_quota_placeholder(t)
    };
    // Subtext reset dari server adalah detail nyata; gerbang valid
    // tidak menolaknya. Label fallback saja tetap bukan data.
    self.plan_used_percent.is_some_and(|p| p <= 100)
      || self.extra_used_percent.is_some_and(|p| p <= 100)
      || real_text(&self.plan_value)
      || self.plan_subtext.as_deref().is_some_and(real_text)
      || self.extra_value.as_deref().is_some_and(real_text)
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AuthState {
  #[default]
  Unknown,
  Authenticated,
  LoggedOut,
}

fn default_sub_node_enabled() -> bool {
  true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionNode {
  pub id: String,
  pub name: String,
  pub protocol: String,
  pub server: String,
  pub port: u16,
  pub outbound: serde_json::Value,
  #[serde(default = "default_sub_node_enabled")]
  pub enabled: bool,
}


pub fn normalize_account_email(raw: &str) -> Option<String> {
  let trimmed = raw.trim();
  if trimmed.is_empty() || trimmed.len() > 120 || trimmed.chars().any(char::is_whitespace) {
    return None;
  }
  let (local, domain) = trimmed.split_once('@')?;
  if local.is_empty()
    || domain.is_empty()
    || domain.contains('@')
    || !domain.contains('.')
    || domain.starts_with('.')
    || domain.ends_with('.')
  {
    return None;
  }
  Some(trimmed.to_string())
}

pub fn normalize_account_group_name(raw: &str) -> Option<String> {
  let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
  if collapsed.is_empty() {
    return None;
  }
  let capped: String = collapsed.chars().take(32).collect();
  let trimmed = capped.trim();
  if trimmed.is_empty() {
    None
  } else {
    Some(trimmed.to_string())
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRecord {
  pub provider_id: ProviderId,
  pub uuid: String,
  pub alias: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub account_email: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub group_name: Option<String>,
  pub created_at_ms: u64,
  #[serde(default)]
  pub auto_alias: bool,
  #[serde(default)]
  pub timezone: Option<String>,
  #[serde(default)]
  pub avatar_url: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub role: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub avatar_color: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub profile_avatar_url: Option<String>,
  /// 0.9.42 pilihan avatar user per akun: "muse" (standar),
  /// nama hewan, atau "unggah" (profile_avatar_url unggahan user).
  /// avatar_url = foto profil akun hasil deteksi, tidak ditampilkan.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub avatar_choice: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub background_url: Option<String>,
  #[serde(default)]
  pub quota_text: Option<String>,
  #[serde(default)]
  pub quota_percent: Option<u8>,
  #[serde(default)]
  pub quota_detail: Option<QuotaDetail>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub quota_synced_at_ms: Option<u64>,
  #[serde(default)]
  pub auth_state: AuthState,
  #[serde(default)]
  pub auth_updated_at_ms: u64,
  #[serde(default)]
  pub cookie_expires_at_ms: Option<u64>,
  #[serde(default)]
  pub cookie_session_only: bool,
  #[serde(default)]
  pub lightweight_chat: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub video_quota_cooldown_until_ms: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub video_quota_cooldown_kind: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub video_quota_cooldown_reason: Option<String>,
  #[serde(default, skip_serializing_if = "is_zero_u8")]
  pub video_quota_streak: u8,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub video_completed_timestamps_ms: Vec<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub video_observed_daily_cap: Option<u16>,
}

fn is_zero_u8(v: &u8) -> bool {
  *v == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictItem {
  pub uuid: String,
  pub providers: Vec<ProviderId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupReplyStatus {
  Queued,
  Sending,
  Streaming,
  WaitingApproval,
  #[default]
  Done,
  NeedsAuth,
  Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSharedSkill {
  pub id: String,
  pub name: String,
  #[serde(default)]
  pub description: String,
  #[serde(default)]
  pub content: String,
  #[serde(default = "default_true")]
  pub enabled: bool,
}

pub fn normalize_muse_session_mode(raw: Option<&str>) -> Option<String> {
  match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
    Some("main") => Some("main".to_string()),
    Some("side_chat") => Some("side_chat".to_string()),
    _ => None,
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupMemberRole {
  pub member: AccountKey,
  #[serde(default)]
  pub role: String,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub work_note: String,
  #[serde(default, skip_serializing_if = "is_zero_u64")]
  pub work_note_updated_at_ms: u64,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub muse_session_mode: Option<String>,
}

fn is_zero_u64(v: &u64) -> bool {
  *v == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupTaskCardStatus {
  Todo,
  #[default]
  InProgress,
  Blocked,
  Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDeliverable {
  pub id: String,
  #[serde(default)]
  pub kind: String,
  #[serde(default)]
  pub label: String,
  #[serde(default)]
  pub path_or_url: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub from_member: Option<AccountKey>,
  #[serde(default)]
  pub from_name: String,
  #[serde(default)]
  pub created_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupTaskCard {
  pub id: String,
  pub title: String,
  #[serde(default)]
  pub status: GroupTaskCardStatus,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub root_user_msg_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub current_owner: Option<AccountKey>,
  #[serde(default)]
  pub current_owner_name: String,
  #[serde(default)]
  pub step_label: String,
  #[serde(default)]
  pub hop_count: u8,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub template_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub template_step_index: Option<u8>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub deliverables: Vec<TaskDeliverable>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub last_error: Option<String>,
  #[serde(default)]
  pub created_at_ms: u64,
  #[serde(default)]
  pub updated_at_ms: u64,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub last_nudged_at_ms: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub escalated_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupRelayTemplateStep {
  pub member: AccountKey,
  #[serde(default)]
  pub stage_prompt: String,
  #[serde(default)]
  pub expected_deliverable: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupRelayTemplate {
  pub id: String,
  pub name: String,
  #[serde(default)]
  pub description: String,
  #[serde(default)]
  pub steps: Vec<GroupRelayTemplateStep>,
  #[serde(default)]
  pub created_at_ms: u64,
  #[serde(default)]
  pub updated_at_ms: u64,
}

fn default_stall_mins() -> u32 {
  30
}

fn default_dnd_start() -> String {
  "23:00".to_string()
}

fn default_dnd_end() -> String {
  "08:00".to_string()
}

fn default_daily_report_time() -> String {
  "20:00".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupAutomationConfig {
  #[serde(default)]
  pub stall_remind_enabled: bool,
  #[serde(default = "default_stall_mins")]
  pub stall_remind_mins: u32,
  #[serde(default = "default_stall_mins")]
  pub stall_escalate_mins: u32,
  #[serde(default)]
  pub dnd_enabled: bool,
  #[serde(default = "default_dnd_start")]
  pub dnd_start: String,
  #[serde(default = "default_dnd_end")]
  pub dnd_end: String,
  #[serde(default)]
  pub daily_report_enabled: bool,
  #[serde(default = "default_daily_report_time")]
  pub daily_report_time: String,
  #[serde(default)]
  pub daily_report_use_brain: bool,
  #[serde(default)]
  pub daily_report_push_im: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub last_daily_report_date: Option<String>,
}

impl Default for GroupAutomationConfig {
  fn default() -> Self {
    Self {
      stall_remind_enabled: false,
      stall_remind_mins: default_stall_mins(),
      stall_escalate_mins: default_stall_mins(),
      dnd_enabled: false,
      dnd_start: default_dnd_start(),
      dnd_end: default_dnd_end(),
      daily_report_enabled: false,
      daily_report_time: default_daily_report_time(),
      daily_report_use_brain: false,
      daily_report_push_im: false,
      last_daily_report_date: None,
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupWorkflowMode {
  #[default]
  Parallel,
  Review,
  A2aRelay,
  Commander,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupThreadBinding {
  pub member: AccountKey,
  pub thread_url: String,
  #[serde(default)]
  pub updated_at_ms: u64,
}

pub fn sanitize_custom_avatar_url(raw: Option<&str>) -> Result<Option<String>, String> {
  let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
    return Ok(None);
  };
  let lower = val.to_ascii_lowercase();
  if lower.starts_with("data:image/") {
    let allowed = lower.starts_with("data:image/png;base64,")
      || lower.starts_with("data:image/jpeg;base64,")
      || lower.starts_with("data:image/jpg;base64,")
      || lower.starts_with("data:image/webp;base64,")
      || lower.starts_with("data:image/gif;base64,");
    if !allowed {
      return Err("头像仅支持 PNG / JPEG / WebP / GIF 格式".to_string());
    }
    if val.len() > 260_000 {
      return Err("头像图片过大，请选择更小的图片".to_string());
    }
    return Ok(Some(val.to_string()));
  }
  if lower.starts_with("https://") && val.len() <= 512 && !val.contains(char::is_whitespace) {
    return Ok(Some(val.to_string()));
  }
  Err("头像仅支持本地图片上传或 HTTPS 图片链接".to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupMediaAttachment {
  pub kind: String,
  pub url: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub mime_type: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub name: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub local_path: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub text_preview: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub size_bytes: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub sync_blob_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectApprovalOption {
  pub label: String,
  pub decision: String,
  #[serde(default)]
  pub destructive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectApprovalRequest {
  pub provider: String,
  pub approval_id: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub conversation_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub dispatch_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub display_hint: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub message_revision: Option<i64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub allow_always_scope: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub input_mode: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub input_placeholder: Option<String>,
  pub summary: String,
  #[serde(default)]
  pub options: Vec<DirectApprovalOption>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiNoteActionKind {
  Create,
  Append,
  Replace,
  Delete,
  Read,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiNoteActionStatus {
  Executed,
  PendingApproval,
  Rejected,
  Undone,
  Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiNoteActionRecord {
  pub id: String,
  pub kind: AiNoteActionKind,
  pub status: AiNoteActionStatus,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub note_id: Option<String>,
  #[serde(default)]
  pub title: String,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub content: String,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub tags: Vec<String>,
  #[serde(default)]
  pub pinned: Option<bool>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub previous_note: Option<NoteRecord>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub summary: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupAttachment {
  pub filename: String,
  pub mime_type: String,
  pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupTaskKind {
  #[default]
  Reply,
  A2aRelay,
  CommanderPlan,
  CommanderWorker,
  CommanderSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupReplyTask {
  pub user_msg_id: String,
  pub prompt: String,
  #[serde(default)]
  pub kind: GroupTaskKind,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub instruction: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub fallback_instruction: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub attachment: Option<GroupAttachment>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub submitted_prompt: Option<String>,
  #[serde(default)]
  pub submission_unconfirmed: bool,
  #[serde(default)]
  pub await_dispatch: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub commander_round_limit: Option<u8>,
  #[serde(default)]
  pub has_dispatch: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub worker_label: Option<(String, String)>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub task_card_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub source_msg_id: Option<String>,
}

impl GroupReplyTask {
  pub fn new(user_msg_id: &str, prompt: &str, kind: GroupTaskKind) -> Self {
    Self {
      user_msg_id: user_msg_id.to_string(),
      prompt: prompt.to_string(),
      kind,
      instruction: None,
      fallback_instruction: None,
      attachment: None,
      submitted_prompt: None,
      submission_unconfirmed: false,
      await_dispatch: false,
      commander_round_limit: None,
      has_dispatch: false,
      worker_label: None,
      task_card_id: None,
      source_msg_id: None,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupChatMessage {
  pub id: String,
  pub role: String,
  #[serde(default)]
  pub sender: Option<AccountKey>,
  #[serde(default)]
  pub sender_name: String,
  #[serde(default)]
  pub content: String,
  #[serde(default)]
  pub created_at_ms: u64,
  #[serde(default)]
  pub status: GroupReplyStatus,
  #[serde(default)]
  pub targets: Vec<AccountKey>,
  #[serde(default)]
  pub error: Option<String>,
  #[serde(default)]
  pub stage_label: Option<String>,
  #[serde(default)]
  pub hop_depth: u8,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub auto_routed_channel: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub media: Vec<GroupMediaAttachment>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub pending_approval: Option<DirectApprovalRequest>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub remote_id: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub note_actions: Vec<AiNoteActionRecord>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reply_to_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub task: Option<Box<GroupReplyTask>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupChatRecord {
  pub id: String,
  pub name: String,
  #[serde(default)]
  pub members: Vec<AccountKey>,
  #[serde(default)]
  pub created_at_ms: u64,
  #[serde(default)]
  pub messages: Vec<GroupChatMessage>,
  #[serde(default)]
  pub shared_context: String,
  #[serde(default)]
  pub shared_skills: Vec<GroupSharedSkill>,
  #[serde(default)]
  pub member_roles: Vec<GroupMemberRole>,
  #[serde(default)]
  pub workflow_mode: GroupWorkflowMode,
  #[serde(default = "default_relay_hops")]
  pub max_relay_hops: u8,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub commander: Option<AccountKey>,
  #[serde(default)]
  pub thread_bindings: Vec<GroupThreadBinding>,
  #[serde(default = "default_true")]
  pub cross_member_context: bool,
  #[serde(default = "default_true")]
  pub allow_relay_return: bool,
  #[serde(default = "default_relay_max_revisits")]
  pub max_revisits_per_member: u8,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub task_cards: Vec<GroupTaskCard>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub relay_templates: Vec<GroupRelayTemplate>,
  #[serde(default)]
  pub automation: GroupAutomationConfig,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub muse_session_mode: Option<String>,
}

impl GroupChatRecord {
  pub fn effective_muse_session_mode(&self, member: &AccountKey) -> &'static str {
    let member_override = self
      .member_roles
      .iter()
      .find(|r| r.member == *member)
      .and_then(|r| r.muse_session_mode.as_deref());
    match member_override.or(self.muse_session_mode.as_deref()) {
      Some("main") => "main",
      _ => "side_chat",
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteRecord {
  pub id: String,
  pub title: String,
  #[serde(default)]
  pub content: String,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub tags: Vec<String>,
  #[serde(default)]
  pub pinned: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub source_label: Option<String>,
  #[serde(default)]
  pub created_at_ms: u64,
  #[serde(default)]
  pub updated_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectChatTopic {
  pub id: String,
  pub title: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub thread_url: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub last_remote_event_id: Option<String>,
  #[serde(default)]
  pub updated_at_ms: u64,
  #[serde(default)]
  pub messages: Vec<GroupChatMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptTemplate {
  pub id: String,
  pub shortcut: String,
  pub title: String,
  pub content: String,
}

pub fn default_prompt_templates() -> Vec<PromptTemplate> {
  vec![
    PromptTemplate {
      id: "builtin-sum".to_string(),
      shortcut: "sum".to_string(),
      title: "总结核心要点".to_string(),
      content: "请用条理清晰的分点方式总结以上内容的核心结论、关键数据与待办事项：\n".to_string(),
    },
    PromptTemplate {
      id: "builtin-tr".to_string(),
      shortcut: "tr".to_string(),
      title: "中英专业翻译".to_string(),
      content: "请将以下内容自然准确地翻译为简体中文（如原文已是中文则译为地道英文），保留专业术语：\n".to_string(),
    },
    PromptTemplate {
      id: "builtin-code".to_string(),
      shortcut: "code".to_string(),
      title: "代码审查与优化".to_string(),
      content: "请审查以下代码或报错信息，指出潜在 bug、性能隐患并给出直接可运行的修改方案：\n".to_string(),
    },
    PromptTemplate {
      id: "builtin-polish".to_string(),
      shortcut: "polish".to_string(),
      title: "润色与精简表达".to_string(),
      content: "请在不改变原意的前提下润色以下文案，使表达更简洁、专业且重点突出：\n".to_string(),
    },
  ]
}



#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectChatRecord {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub provider_id: Option<ProviderId>,
  pub account_uuid: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub thread_url: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub last_remote_event_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub active_topic_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub active_topic_title: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub archived_topics: Vec<DirectChatTopic>,
  #[serde(default)]
  pub messages: Vec<GroupChatMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsStoreFile {
  pub version: u32,
  pub accounts: Vec<AccountRecord>,
  pub last_committed: Option<AccountKey>,
  pub pending_cleanup: Vec<AccountKey>,
  #[serde(default)]
  pub group_chats: Vec<GroupChatRecord>,
  #[serde(default)]
  pub direct_chats: Vec<DirectChatRecord>,
  #[serde(default = "default_prompt_templates")]
  pub prompt_templates: Vec<PromptTemplate>,
  #[serde(default)]
  pub notes: Vec<NoteRecord>,
  #[serde(default)]
  pub settings: AppSettings,
}

impl Default for AccountsStoreFile {
  fn default() -> Self {
    Self {
      version: STORE_VERSION,
      accounts: Vec::new(),
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: Vec::new(),
      direct_chats: Vec::new(),
      prompt_templates: default_prompt_templates(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    }
  }
}

pub struct LoadedAccountsStore {
  pub storage: AccountStorage,
  pub store: AccountsStoreFile,
  pub conflicts: Vec<ConflictItem>,
  pub startup_notice: Option<String>,
}

pub fn now_ms() -> u64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map(|d| d.as_millis() as u64)
    .unwrap_or(0)
}

pub fn normalize_uuid(raw: &str) -> Option<String> {
  Uuid::parse_str(raw.trim()).ok().map(|u| u.hyphenated().to_string())
}


pub fn base_account_key(key: &AccountKey) -> AccountKey {
  key.clone()
}


pub fn detect_conflicts(accounts: &[AccountRecord]) -> Vec<ConflictItem> {
  let mut by_uuid: BTreeMap<String, Vec<ProviderId>> = BTreeMap::new();
  for acc in accounts {
    let entry = by_uuid.entry(acc.uuid.clone()).or_default();
    if !entry.contains(&acc.provider_id) {
      entry.push(acc.provider_id.clone());
    }
  }
  let mut count_by_uuid: BTreeMap<String, usize> = BTreeMap::new();
  for acc in accounts {
    *count_by_uuid.entry(acc.uuid.clone()).or_insert(0) += 1;
  }
  let mut conflicts = Vec::new();
  for (uuid, providers) in by_uuid {
    let total = count_by_uuid.get(&uuid).copied().unwrap_or(0);
    if providers.len() > 1 || total > 1 {
      conflicts.push(ConflictItem { uuid, providers });
    }
  }
  conflicts
}

fn parse_key_or_legacy_muse(val: &Value) -> Option<AccountKey> {
  if let Some(raw_uuid) = val.as_str() {
    return normalize_uuid(raw_uuid).map(|uuid| AccountKey {
      provider_id: ProviderId::muse(),
      uuid,
    });
  }
  let obj = val.as_object()?;
  let raw_uuid = obj
    .get("uuid")
    .or_else(|| obj.get("accountUuid"))
    .or_else(|| obj.get("id"))
    .and_then(|v| v.as_str())?;
  let provider_id = match obj.get("providerId").or_else(|| obj.get("provider_id")) {
    Some(v) => ProviderId::parse(v.as_str()?)?,
    None => ProviderId::muse(),
  };
  let uuid = {
    normalize_uuid(raw_uuid)?
  };
  Some(AccountKey { provider_id, uuid })
}

fn migrate_from_value(root: impl std::borrow::Borrow<Value>) -> Result<(AccountsStoreFile, bool), String> {
  let root = root.borrow();
  let obj = root
    .as_object()
    .ok_or_else(|| "accounts.json 根节点不是对象".to_string())?;

  let file_version = obj
    .get("version")
    .and_then(|v| v.as_u64())
    .map(|v| v as u32)
    .unwrap_or(1);

  let mut dirty = file_version < STORE_VERSION;
  let is_legacy = dirty;

  let mut accounts = Vec::new();

  if let Some(arr) = obj.get("accounts").and_then(|v| v.as_array()) {
    for item in arr {
      let item_obj = item
        .as_object()
        .ok_or_else(|| "账号条目格式错误".to_string())?;
      let raw_uuid = item_obj
        .get("uuid")
        .or_else(|| item_obj.get("id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| "账号缺少 UUID".to_string())?;
      let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "账号 UUID 非法".to_string())?;
      let provider_id = match item_obj.get("providerId").or_else(|| item_obj.get("provider_id")) {
        Some(v) => {
          let s = v.as_str().ok_or_else(|| "providerId 非法".to_string())?;
          match ProviderId::parse(s) {
            Some(pid) => pid,
            None => {
              dirty = true;
              continue;
            }
          }
        }
        None if is_legacy => ProviderId::muse(),
        None => return Err("新版配置账号缺少 providerId".to_string()),
      };
      if !provider_id.is_muse() {
        dirty = true;
        continue;
      }
      let alias = item_obj
        .get("alias")
        .or_else(|| item_obj.get("name"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("账号 {}", uuid.chars().take(8).collect::<String>()));
      let created_at_ms = item_obj
        .get("createdAtMs")
        .or_else(|| item_obj.get("created_at_ms"))
        .and_then(|v| v.as_u64())
        .unwrap_or_else(now_ms);

      let auto_alias = item_obj
        .get("autoAlias")
        .or_else(|| item_obj.get("auto_alias"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
      let timezone = item_obj
        .get("timezone")
        .or_else(|| item_obj.get("timeZone"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
      let avatar_url = item_obj
        .get("avatarUrl")
        .or_else(|| item_obj.get("avatar_url"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
      let opt_profile_str = |camel: &str, snake: &str| {
        item_obj
          .get(camel)
          .or_else(|| item_obj.get(snake))
          .and_then(|v| v.as_str())
          .map(|s| s.trim().to_string())
          .filter(|s| !s.is_empty())
      };
      let role = opt_profile_str("role", "role");
      let avatar_color = opt_profile_str("avatarColor", "avatar_color");
      let profile_avatar_url = opt_profile_str("profileAvatarUrl", "profile_avatar_url");
      let avatar_choice = opt_profile_str("avatarChoice", "avatar_choice");
      let background_url = opt_profile_str("backgroundUrl", "background_url");
      let auth_state = item_obj
        .get("authState")
        .or_else(|| item_obj.get("auth_state"))
        .and_then(|v| serde_json::from_value::<AuthState>(v.clone()).ok())
        .unwrap_or_default();
      let quota_detail = item_obj
        .get("quotaDetail")
        .or_else(|| item_obj.get("quota_detail"))
        .and_then(|v| serde_json::from_value::<QuotaDetail>(v.clone()).ok())
        .filter(|d| !d.plan_label.trim().is_empty() || !d.plan_value.trim().is_empty());
      let mut quota_text = item_obj
        .get("quotaText")
        .or_else(|| item_obj.get("quota_text"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
      let mut quota_percent = item_obj
        .get("quotaPercent")
        .or_else(|| item_obj.get("quota_percent"))
        .and_then(|v| v.as_u64())
        .map(|n| n.min(100) as u8);
      if quota_detail.is_none() && quota_text.as_deref() == Some("剩余额度 100%") {
        quota_text = None;
        quota_percent = None;
      }
      let mut cookie_expires_at_ms = item_obj
        .get("cookieExpiresAtMs")
        .or_else(|| item_obj.get("cookie_expires_at_ms"))
        .and_then(|v| v.as_u64());
      let mut cookie_session_only = item_obj
        .get("cookieSessionOnly")
        .or_else(|| item_obj.get("cookie_session_only"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
      // 0.9.39: chat bawaan adalah default akun Muse; webview
      // hanya untuk login eksplisit / URL jaringan yang diminta.
      let lightweight_chat = {
        item_obj
          .get("lightweightChat")
          .or_else(|| item_obj.get("lightweight_chat"))
          .and_then(|v| v.as_bool())
          .unwrap_or(true)
      };
      if cookie_expires_at_ms.is_some() {
        cookie_session_only = false;
      }
      if auth_state == AuthState::LoggedOut {
        cookie_expires_at_ms = None;
        cookie_session_only = false;
      }

      let auth_updated_at_ms = item_obj
        .get("authUpdatedAtMs")
        .or_else(|| item_obj.get("auth_updated_at_ms"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
      let account_email = item_obj
        .get("accountEmail")
        .or_else(|| item_obj.get("account_email"))
        .and_then(|v| v.as_str())
        .and_then(normalize_account_email)
        .or_else(|| normalize_account_email(&alias));
      let group_name = item_obj
        .get("groupName")
        .or_else(|| item_obj.get("group_name"))
        .and_then(|v| v.as_str())
        .and_then(normalize_account_group_name);
      let video_quota_cooldown_until_ms = item_obj
        .get("videoQuotaCooldownUntilMs")
        .or_else(|| item_obj.get("video_quota_cooldown_until_ms"))
        .and_then(|v| v.as_u64())
        .filter(|&v| v > 0);
      let video_quota_cooldown_kind = item_obj
        .get("videoQuotaCooldownKind")
        .or_else(|| item_obj.get("video_quota_cooldown_kind"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| matches!(*s, "daily" | "weekly" | "region"))
        .map(ToString::to_string);
      let video_quota_cooldown_reason = item_obj
        .get("videoQuotaCooldownReason")
        .or_else(|| item_obj.get("video_quota_cooldown_reason"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
      let video_quota_streak = item_obj
        .get("videoQuotaStreak")
        .or_else(|| item_obj.get("video_quota_streak"))
        .and_then(|v| v.as_u64())
        .map(|v| v.min(u8::MAX as u64) as u8)
        .unwrap_or(0);
      let mut video_completed_timestamps_ms: Vec<u64> = item_obj
        .get("videoCompletedTimestampsMs")
        .or_else(|| item_obj.get("video_completed_timestamps_ms"))
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_u64()).filter(|&v| v > 0).collect())
        .unwrap_or_default();
      video_completed_timestamps_ms.sort_unstable();
      if video_completed_timestamps_ms.len() > 256 {
        let drop_n = video_completed_timestamps_ms.len() - 256;
        video_completed_timestamps_ms.drain(0..drop_n);
      }
      let video_observed_daily_cap = item_obj
        .get("videoObservedDailyCap")
        .or_else(|| item_obj.get("video_observed_daily_cap"))
        .and_then(|v| v.as_u64())
        .filter(|&v| v > 0 && v <= u16::MAX as u64)
        .map(|v| v as u16);

      accounts.push(AccountRecord {
        provider_id,
        uuid,
        alias,
        account_email,
        group_name,
        created_at_ms,
        auto_alias,
        timezone,
        avatar_url,
        role,
        avatar_color,
        profile_avatar_url,
        avatar_choice,
        background_url,
        quota_text,
        quota_percent,
        quota_detail,
        quota_synced_at_ms: item_obj
          .get("quotaSyncedAtMs")
          .or_else(|| item_obj.get("quota_synced_at_ms"))
          .and_then(|v| v.as_u64()),
        auth_state,
        auth_updated_at_ms,
        cookie_expires_at_ms,
        cookie_session_only,
        lightweight_chat,
        video_quota_cooldown_until_ms,
        video_quota_cooldown_kind,
        video_quota_cooldown_reason,
        video_quota_streak,
        video_completed_timestamps_ms,
        video_observed_daily_cap,
      });
    }
  }

  let last_committed_raw = obj
    .get("lastCommitted")
    .or_else(|| obj.get("last_committed"))
    .or_else(|| obj.get("lastOpened"))
    .or_else(|| obj.get("last_opened"))
    .filter(|v| !v.is_null());
  let last_committed = last_committed_raw
    .and_then(parse_key_or_legacy_muse)
    .filter(|k| k.provider_id.is_muse());
  if last_committed_raw.is_some() && last_committed.is_none() {
    dirty = true;
  }

  let mut pending_cleanup = Vec::new();
  if let Some(arr) = obj
    .get("pendingCleanup")
    .or_else(|| obj.get("pending_cleanup"))
    .and_then(|v| v.as_array())
  {
    for v in arr {
      if let Some(key) = parse_key_or_legacy_muse(v)
        .filter(|k| k.provider_id.is_muse())
      {
        if !pending_cleanup.contains(&key) {
          pending_cleanup.push(key);
        }
      } else if !v.is_null() {
        dirty = true;
      }
    }
  }

  let mut settings = AppSettings::default();
  if let Some(settings_obj) = obj.get("settings").and_then(|v| v.as_object()) {
    settings.download_directory = settings_obj
      .get("downloadDirectory")
      .and_then(|value| value.as_str())
      .map(PathBuf::from)
      .filter(|path| path.is_absolute());
    if let Some(minimize) = settings_obj
      .get("minimizeToTray")
      .or_else(|| settings_obj.get("minimize_to_tray"))
      .and_then(|v| v.as_bool())
    {
      settings.minimize_to_tray = minimize;
    }
    if let Some(prevent_sleep) = settings_obj
      .get("preventSleep")
      .or_else(|| settings_obj.get("prevent_sleep"))
      .and_then(|v| v.as_bool())
    {
      settings.prevent_sleep = prevent_sleep;
    }
    if let Some(shortcut) = settings_obj
      .get("globalShortcut")
      .or_else(|| settings_obj.get("global_shortcut"))
      .and_then(|v| v.as_str())
    {
      settings.global_shortcut = shortcut.trim().to_string();
    }
    if let Some(auto_approve) = settings_obj
      .get("autoApprove")
      .or_else(|| settings_obj.get("auto_approve"))
      .and_then(|v| v.as_bool())
    {
      settings.auto_approve = auto_approve;
    }
    if let Some(shared_ip_warn) = settings_obj
      .get("sharedIpWarningEnabled")
      .or_else(|| settings_obj.get("shared_ip_warning_enabled"))
      .and_then(|v| v.as_bool())
    {
      settings.shared_ip_warning_enabled = shared_ip_warn;
    }
    if let Some(max_warm) = settings_obj
      .get("maxWarmDesktopViews")
      .or_else(|| settings_obj.get("max_warm_desktop_views"))
      .and_then(|v| v.as_u64())
    {
      settings.max_warm_desktop_views = normalize_max_warm_desktop_views(max_warm.min(u8::MAX as u64) as u8);
    }
    if let Some(reclaim_mins) = settings_obj
      .get("idleReclaimMins")
      .or_else(|| settings_obj.get("idle_reclaim_mins"))
      .and_then(|v| v.as_u64())
    {
      settings.idle_reclaim_mins = normalize_idle_reclaim_mins(reclaim_mins.min(u16::MAX as u64) as u16);
    }
    if let Some(interval) = settings_obj
      .get("silentSyncIntervalMins")
      .or_else(|| settings_obj.get("silent_sync_interval_mins"))
      .and_then(|v| v.as_u64())
    {
      settings.silent_sync_interval_mins = interval.min(120) as u16;
    }
    if let Some(proto) = settings_obj
      .get("enableProtocolTransport")
      .or_else(|| settings_obj.get("enable_protocol_transport"))
      .and_then(|v| v.as_bool())
    {
      settings.enable_protocol_transport = proto;
    }
    if let Some(notif) = settings_obj
      .get("replyNotificationEnabled")
      .or_else(|| settings_obj.get("reply_notification_enabled"))
      .and_then(|v| v.as_bool())
    {
      settings.reply_notification_enabled = notif;
    }
    if let Some(sound) = settings_obj
      .get("replySoundEnabled")
      .or_else(|| settings_obj.get("reply_sound_enabled"))
      .and_then(|v| v.as_bool())
    {
      settings.reply_sound_enabled = sound;
    }
    if let Some(preset) = settings_obj
      .get("replySoundPreset")
      .or_else(|| settings_obj.get("reply_sound_preset"))
      .and_then(|v| v.as_str())
    {
      settings.reply_sound_preset = normalize_reply_sound_preset(preset);
    }
    if let Some(vol) = settings_obj
      .get("replySoundVolume")
      .or_else(|| settings_obj.get("reply_sound_volume"))
      .and_then(|v| v.as_u64())
    {
      settings.reply_sound_volume = vol.min(100) as u8;
    }
    if let Some(name) = settings_obj
      .get("replySoundCustomName")
      .or_else(|| settings_obj.get("reply_sound_custom_name"))
      .and_then(|v| v.as_str())
      .map(str::trim)
      .filter(|s| !s.is_empty())
    {
      settings.reply_sound_custom_name = Some(name.chars().take(120).collect());
    }
    if let Some(data_url) = settings_obj
      .get("replySoundCustomDataUrl")
      .or_else(|| settings_obj.get("reply_sound_custom_data_url"))
      .and_then(|v| v.as_str())
      .map(str::trim)
      .filter(|s| s.starts_with("data:audio/") && s.len() <= 2_900_000)
    {
      settings.reply_sound_custom_data_url = Some(data_url.to_string());
    }
    if settings.reply_sound_custom_data_url.is_none() {
      settings.reply_sound_custom_name = None;
    }
    if let Some(zoom) = settings_obj
      .get("uiZoomPercent")
      .or_else(|| settings_obj.get("ui_zoom_percent"))
      .and_then(|v| v.as_u64())
    {
      settings.ui_zoom_percent = normalize_ui_zoom_percent(zoom.min(u16::MAX as u64) as u16);
    }
    if let Some(bg_only) = settings_obj
      .get("notifyOnlyWhenBackground")
      .or_else(|| settings_obj.get("notify_only_when_background"))
      .and_then(|v| v.as_bool())
    {
      settings.notify_only_when_background = bg_only;
    }
    if let Some(eng) = settings_obj
      .get("translationEngine")
      .or_else(|| settings_obj.get("translation_engine"))
      .and_then(|v| v.as_str())
      .map(str::trim)
      .filter(|s| matches!(*s, "free" | "muse_side_chat"))
    {
      settings.translation_engine = eng.to_string();
    }
    if let Some(lang) = settings_obj
      .get("translationTargetLang")
      .or_else(|| settings_obj.get("translation_target_lang"))
      .and_then(|v| v.as_str())
      .map(str::trim)
      .filter(|s| !s.is_empty())
    {
      settings.translation_target_lang = lang.chars().take(24).collect();
    }
    if let Some(lang2) = settings_obj
      .get("translationSecondaryLang")
      .or_else(|| settings_obj.get("translation_secondary_lang"))
      .and_then(|v| v.as_str())
      .map(str::trim)
      .filter(|s| !s.is_empty())
    {
      settings.translation_secondary_lang = lang2.chars().take(24).collect();
    }
    if let Some(arr) = settings_obj
      .get("translationMuseUuids")
      .or_else(|| settings_obj.get("translation_muse_uuids"))
      .and_then(|v| v.as_array())
    {
      settings.translation_muse_uuids = arr
        .iter()
        .filter_map(|x| x.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    }
    if let Some(order_arr) = settings_obj
      .get("providerOrder")
      .or_else(|| settings_obj.get("provider_order"))
      .and_then(|v| v.as_array())
    {
      let mut seen_provider_ids = HashSet::new();
      for item in order_arr {
        if let Some(id) = item
          .as_str()
          .map(|s| s.trim().to_ascii_lowercase())
          .filter(|s| !s.is_empty())
        {
          if seen_provider_ids.insert(id.clone()) {
            settings.provider_order.push(id);
          } else {
            dirty = true;
          }
        } else {
          dirty = true;
        }
      }
    }
  }

  let mut valid_account_keys: HashSet<(ProviderId, String)> = accounts
    .iter()
    .map(|a| (a.provider_id.clone(), a.uuid.clone()))
    .collect();
  let mut group_chats = Vec::new();
  let mut seen_group_ids = HashSet::new();
  if let Some(arr) = obj
    .get("groupChats")
    .or_else(|| obj.get("group_chats"))
    .and_then(|v| v.as_array())
  {
    for item in arr {
      let Some(item_obj) = item.as_object() else {
        dirty = true;
        continue;
      };
      let raw_name = item_obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .unwrap_or("");
      if raw_name.is_empty() {
        dirty = true;
        continue;
      }
      let name: String = raw_name.chars().take(32).collect();
      let raw_id = item_obj
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
      let id = match raw_id {
        Some(existing) if !seen_group_ids.contains(&existing) => existing,
        _ => {
          dirty = true;
          Uuid::new_v4().hyphenated().to_string()
        }
      };
      seen_group_ids.insert(id.clone());

      let mut members = Vec::new();
      if let Some(m_arr) = item_obj.get("members").and_then(|v| v.as_array()) {
        for mv in m_arr {
          if let Some(key) = parse_key_or_legacy_muse(mv) {
            let base = base_account_key(&key);
            if valid_account_keys.contains(&(base.provider_id, base.uuid))
              && !members.contains(&key)
            {
              members.push(key);
            } else {
              dirty = true;
            }
          } else {
            dirty = true;
          }
        }
      }

      let created_at_ms = item_obj
        .get("createdAtMs")
        .or_else(|| item_obj.get("created_at_ms"))
        .and_then(|v| v.as_u64())
        .unwrap_or_else(now_ms);

      let mut messages = Vec::new();
      if let Some(msg_arr) = item_obj.get("messages").and_then(|v| v.as_array()) {
        for msg_val in msg_arr {
          let Some(msg_obj) = msg_val.as_object() else {
            dirty = true;
            continue;
          };
          let role = msg_obj
            .get("role")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| *s == "user" || *s == "assistant")
            .unwrap_or("assistant")
            .to_string();
          let msg_id = msg_obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| Uuid::new_v4().hyphenated().to_string());
          let sender = msg_obj
            .get("sender")
            .filter(|v| !v.is_null())
            .and_then(parse_key_or_legacy_muse);
          let sender_name = msg_obj
            .get("senderName")
            .or_else(|| msg_obj.get("sender_name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
          let content = msg_obj
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
          let msg_created = msg_obj
            .get("createdAtMs")
            .or_else(|| msg_obj.get("created_at_ms"))
            .and_then(|v| v.as_u64())
            .unwrap_or(created_at_ms);
          let raw_status = msg_obj
            .get("status")
            .and_then(|v| serde_json::from_value::<GroupReplyStatus>(v.clone()).ok())
            .unwrap_or(GroupReplyStatus::Done);
          let mut error = msg_obj
            .get("error")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty());
          let mut task = msg_obj
            .get("task")
            .and_then(|value| serde_json::from_value::<Box<GroupReplyTask>>(value.clone()).ok());
          let status = match raw_status {
            GroupReplyStatus::Queued | GroupReplyStatus::Sending | GroupReplyStatus::Streaming => {
              dirty = true;
              if let Some(task) = task.as_mut() {
                task.submission_unconfirmed |= raw_status == GroupReplyStatus::Streaming;
                error.get_or_insert_with(|| "上次应用退出时未完成生成".to_string());
                GroupReplyStatus::Error
              } else if content.trim().is_empty() {
                error.get_or_insert_with(|| "上次应用退出时未完成生成".to_string());
                GroupReplyStatus::Error
              } else {
                GroupReplyStatus::Done
              }
            }
            other => other,
          };
          let mut targets = Vec::new();
          if let Some(t_arr) = msg_obj.get("targets").and_then(|v| v.as_array()) {
            for tv in t_arr {
              if let Some(k) = parse_key_or_legacy_muse(tv) {
                if !targets.contains(&k) {
                  targets.push(k);
                }
              }
            }
          }
          let stage_label = msg_obj
            .get("stageLabel")
            .or_else(|| msg_obj.get("stage_label"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
          let hop_depth = msg_obj
            .get("hopDepth")
            .or_else(|| msg_obj.get("hop_depth"))
            .and_then(|v| v.as_u64())
            .map(|n| n.min(8) as u8)
            .unwrap_or(0);
          let auto_routed_channel = msg_obj
            .get("autoRoutedChannel")
            .or_else(|| msg_obj.get("auto_routed_channel"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
          let pending_approval = msg_obj
            .get("pendingApproval")
            .or_else(|| msg_obj.get("pending_approval"))
            .and_then(|v| serde_json::from_value::<DirectApprovalRequest>(v.clone()).ok());
          let note_actions = msg_obj
            .get("noteActions")
            .or_else(|| msg_obj.get("note_actions"))
            .and_then(|v| serde_json::from_value::<Vec<AiNoteActionRecord>>(v.clone()).ok())
            .unwrap_or_default();
          let mut media = Vec::new();
          if let Some(m_arr) = msg_obj.get("media").and_then(|v| v.as_array()) {
            for mv in m_arr {
              if media.len() >= 16 {
                dirty = true;
                break;
              }
              if let Ok(item) = serde_json::from_value::<GroupMediaAttachment>(mv.clone()) {
                let has_url = !item.url.trim().is_empty();
                let has_local = item
                  .local_path
                  .as_deref()
                  .is_some_and(|p| !p.trim().is_empty());
                if has_url || has_local {
                  media.push(item);
                } else {
                  dirty = true;
                }
              } else {
                dirty = true;
              }
            }
          }
          let remote_id = msg_obj
            .get("remoteId")
            .or_else(|| msg_obj.get("remote_id"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
          let reply_to_id = msg_obj
            .get("replyToId")
            .or_else(|| msg_obj.get("reply_to_id"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
          let status = if status == GroupReplyStatus::WaitingApproval && pending_approval.is_none() {
            dirty = true;
            error.get_or_insert_with(|| "上次授权请求状态不完整".to_string());
            GroupReplyStatus::Error
          } else {
            status
          };
          messages.push(GroupChatMessage {
            id: msg_id,
            role,
            sender,
            sender_name,
            content,
            created_at_ms: msg_created,
            status,
            targets,
            error,
            stage_label,
            hop_depth,
            auto_routed_channel,
            media,
            pending_approval,
            remote_id,
            note_actions,
            reply_to_id,
            task,
          });
        }
      }
      let shared_context: String = item_obj
        .get("sharedContext")
        .or_else(|| item_obj.get("shared_context"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().chars().take(8000).collect())
        .unwrap_or_default();

      let mut shared_skills = Vec::new();
      let mut seen_skill_ids = HashSet::new();
      if let Some(sk_arr) = item_obj
        .get("sharedSkills")
        .or_else(|| item_obj.get("shared_skills"))
        .and_then(|v| v.as_array())
      {
        for sk_val in sk_arr {
          if shared_skills.len() >= 30 {
            dirty = true;
            break;
          }
          let Some(sk_obj) = sk_val.as_object() else {
            dirty = true;
            continue;
          };
          let sk_name: String = sk_obj
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().chars().take(40).collect())
            .unwrap_or_default();
          let sk_content: String = sk_obj
            .get("content")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().chars().take(2000).collect())
            .unwrap_or_default();
          if sk_name.is_empty() || sk_content.is_empty() {
            dirty = true;
            continue;
          }
          let sk_desc: String = sk_obj
            .get("description")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().chars().take(120).collect())
            .unwrap_or_default();
          let sk_enabled = sk_obj
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
          let raw_sk_id = sk_obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
          let sk_id = match raw_sk_id {
            Some(existing) if !seen_skill_ids.contains(&existing) => existing,
            _ => {
              dirty = true;
              Uuid::new_v4().hyphenated().to_string()
            }
          };
          seen_skill_ids.insert(sk_id.clone());
          shared_skills.push(GroupSharedSkill {
            id: sk_id,
            name: sk_name,
            description: sk_desc,
            content: sk_content,
            enabled: sk_enabled,
          });
        }
      }

      let mut member_roles = Vec::new();
      if let Some(r_arr) = item_obj
        .get("memberRoles")
        .or_else(|| item_obj.get("member_roles"))
        .and_then(|v| v.as_array())
      {
        for r_val in r_arr {
          let Some(r_obj) = r_val.as_object() else {
            dirty = true;
            continue;
          };
          let Some(m_key) = r_obj.get("member").and_then(parse_key_or_legacy_muse) else {
            dirty = true;
            continue;
          };
          if !members.contains(&m_key)
            || member_roles
              .iter()
              .any(|mr: &GroupMemberRole| mr.member == m_key)
          {
            dirty = true;
            continue;
          }
          let role_str: String = r_obj
            .get("role")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().chars().take(120).collect())
            .unwrap_or_default();
          let work_note: String = r_obj
            .get("workNote")
            .or_else(|| r_obj.get("work_note"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().chars().take(4000).collect())
            .unwrap_or_default();
          let work_note_updated_at_ms = r_obj
            .get("workNoteUpdatedAtMs")
            .or_else(|| r_obj.get("work_note_updated_at_ms"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
          let muse_session_mode = if m_key.provider_id.is_muse() {
            normalize_muse_session_mode(
              r_obj
                .get("museSessionMode")
                .or_else(|| r_obj.get("muse_session_mode"))
                .and_then(|v| v.as_str()),
            )
          } else {
            None
          };
          if !role_str.is_empty()
            || !work_note.is_empty()
            || muse_session_mode.is_some()
          {
            member_roles.push(GroupMemberRole {
              member: m_key,
              role: role_str,
              work_note,
              work_note_updated_at_ms,
              muse_session_mode,
            });
          }
        }
      }

      let workflow_mode = item_obj
        .get("workflowMode")
        .or_else(|| item_obj.get("workflow_mode"))
        .and_then(|v| serde_json::from_value::<GroupWorkflowMode>(v.clone()).ok())
        .unwrap_or_default();
      let max_relay_hops = item_obj
        .get("maxRelayHops")
        .or_else(|| item_obj.get("max_relay_hops"))
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, MAX_GROUP_RELAY_HOPS as u64) as u8)
        .unwrap_or_else(default_relay_hops);
      let commander = item_obj
        .get("commander")
        .filter(|v| !v.is_null())
        .and_then(parse_key_or_legacy_muse)
        .filter(|k| members.contains(k));

      let mut thread_bindings = Vec::new();
      if let Some(tb_arr) = item_obj
        .get("threadBindings")
        .or_else(|| item_obj.get("thread_bindings"))
        .and_then(|v| v.as_array())
      {
        for tb_val in tb_arr {
          let Some(tb_obj) = tb_val.as_object() else {
            dirty = true;
            continue;
          };
          let Some(m_key) = tb_obj.get("member").and_then(parse_key_or_legacy_muse) else {
            dirty = true;
            continue;
          };
          let thread_url = tb_obj
            .get("threadUrl")
            .or_else(|| tb_obj.get("thread_url"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            .unwrap_or_default();
          if thread_url.is_empty()
            || !members.contains(&m_key)
            || thread_bindings
              .iter()
              .any(|tb: &GroupThreadBinding| tb.member == m_key)
          {
            dirty = true;
            continue;
          }
          let updated_at_ms = tb_obj
            .get("updatedAtMs")
            .or_else(|| tb_obj.get("updated_at_ms"))
            .and_then(|v| v.as_u64())
            .unwrap_or_else(now_ms);
          thread_bindings.push(GroupThreadBinding {
            member: m_key,
            thread_url,
            updated_at_ms,
          });
        }
      }

      if let Some(mm) = item_obj
        .get("memberModels")
        .or_else(|| item_obj.get("member_models"))
      {
        if mm.as_array().is_some_and(|a| !a.is_empty()) {
          dirty = true;
        }
      }

      let cross_member_context = item_obj
        .get("crossMemberContext")
        .or_else(|| item_obj.get("cross_member_context"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
      let allow_relay_return = item_obj
        .get("allowRelayReturn")
        .or_else(|| item_obj.get("allow_relay_return"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
      let max_revisits_per_member = item_obj
        .get("maxRevisitsPerMember")
        .or_else(|| item_obj.get("max_revisits_per_member"))
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, 10) as u8)
        .unwrap_or_else(default_relay_max_revisits);
      let task_cards = item_obj
        .get("taskCards")
        .or_else(|| item_obj.get("task_cards"))
        .and_then(|v| v.as_array())
        .map(|arr| {
          arr
            .iter()
            .filter_map(|item| serde_json::from_value::<GroupTaskCard>(item.clone()).ok())
            .collect()
        })
        .unwrap_or_default();
      let relay_templates = item_obj
        .get("relayTemplates")
        .or_else(|| item_obj.get("relay_templates"))
        .and_then(|v| v.as_array())
        .map(|arr| {
          arr
            .iter()
            .filter_map(|item| serde_json::from_value::<GroupRelayTemplate>(item.clone()).ok())
            .collect()
        })
        .unwrap_or_default();
      let automation = item_obj
        .get("automation")
        .and_then(|v| serde_json::from_value::<GroupAutomationConfig>(v.clone()).ok())
        .unwrap_or_default();
      let muse_session_mode = normalize_muse_session_mode(
        item_obj
          .get("museSessionMode")
          .or_else(|| item_obj.get("muse_session_mode"))
          .and_then(|v| v.as_str()),
      );

      group_chats.push(GroupChatRecord {
        id,
        name,
        members,
        created_at_ms,
        messages,
        shared_context,
        shared_skills,
        member_roles,
        workflow_mode,
        max_relay_hops,
        commander,
        thread_bindings,
        cross_member_context,
        allow_relay_return,
        max_revisits_per_member,
        task_cards,
        relay_templates,
        automation,
        muse_session_mode,
      });
    }
  }

  let mut direct_chats: Vec<DirectChatRecord> = root
    .get("directChats")
    .or_else(|| root.get("direct_chats"))
    .and_then(|v| serde_json::from_value::<Vec<DirectChatRecord>>(v.clone()).ok())
    .unwrap_or_default();
  direct_chats.retain(|chat| {
    let keep = chat.provider_id.as_ref().is_some_and(|pid| {
      accounts.iter().any(|a| &a.provider_id == pid && a.uuid == chat.account_uuid)
    });
    if !keep {
      dirty = true;
    }
    keep
  });

  let prompt_templates = root
    .get("promptTemplates")
    .or_else(|| root.get("prompt_templates"))
    .and_then(|v| serde_json::from_value::<Vec<PromptTemplate>>(v.clone()).ok())
    .unwrap_or_else(default_prompt_templates);

  let mut seen_note_ids = std::collections::HashSet::new();
  let mut notes: Vec<NoteRecord> = root
    .get("notes")
    .and_then(|v| v.as_array())
    .map(|arr| {
      arr
        .iter()
        .filter_map(|item| serde_json::from_value::<NoteRecord>(item.clone()).ok())
        .filter(|n| !n.id.trim().is_empty() && seen_note_ids.insert(n.id.clone()))
        .collect()
    })
    .unwrap_or_default();
  notes.sort_by(|a, b| {
    b.pinned
      .cmp(&a.pinned)
      .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
  });
  if notes.len() > 500 {
    notes.truncate(500);
  }

  Ok((
    AccountsStoreFile {
      version: STORE_VERSION,
      accounts,
      last_committed,
      pending_cleanup,
      group_chats,
      direct_chats,
      prompt_templates,
      notes,
      settings,
    },
    dirty,
  ))
}

pub fn save_store_atomic(path: &Path, store: &AccountsStoreFile) -> Result<(), String> {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
  }
  let bytes = serde_json::to_vec_pretty(store).map_err(|e| format!("序列化配置失败: {e}"))?;
  let tmp_name = format!(
    ".accounts.json.tmp.{}",
    Uuid::new_v4().simple()
  );
  let tmp_path = path.with_file_name(tmp_name);

  {
    let mut file = File::create(&tmp_path).map_err(|e| format!("创建临时配置文件失败: {e}"))?;
    file
      .write_all(&bytes)
      .map_err(|e| format!("写入临时配置文件失败: {e}"))?;
    file
      .sync_all()
      .map_err(|e| format!("同步临时配置文件失败: {e}"))?;
  }

  fs::rename(&tmp_path, path).map_err(|e| {
    let _ = fs::remove_file(&tmp_path);
    format!("原子替换 accounts.json 失败: {e}")
  })
}

fn read_legacy(path: &Path) -> Result<AccountsStoreFile, String> {
  let bytes = fs::read(path).map_err(|error| format!("读取旧账号文件失败：{error}"))?;
  let raw: Value = serde_json::from_slice(&bytes).map_err(|error| format!("旧账号文件格式错误：{error}"))?;
  drop(bytes);
  let version = raw.get("version").map_or(Some(1), Value::as_u64)
    .ok_or_else(|| "旧账号文件版本无效".to_string())?;
  if version > u64::from(STORE_VERSION) || !raw.get("accounts").is_some_and(Value::is_array) {
    return Err("旧账号文件版本或账号列表无效".to_string());
  }
  let uses_legacy_keys = |value: &Value| value.as_object().is_some_and(|obj| {
    obj.keys().any(|name| name.contains('_'))
  });
  if version == u64::from(STORE_VERSION) && !uses_legacy_keys(&raw)
    && !raw.get("settings").is_some_and(uses_legacy_keys)
    && !raw["accounts"].as_array().is_some_and(|items| items.iter().any(uses_legacy_keys))
    && raw.get("lastOpened").is_none()
  {
    if let Ok(store) = AccountsStoreFile::deserialize(&raw) {
      if store.accounts.iter().all(|account| {
        normalize_uuid(&account.uuid).as_ref() == Some(&account.uuid)
          && ProviderId::parse(account.provider_id.as_str()).as_ref() == Some(&account.provider_id)
      }) {
        validate_legacy_counts(&raw, &store)?;
        return Ok(store);
      }
    }
  }
  let (store, _) = migrate_from_value(&raw)?;
  validate_legacy_counts(&raw, &store)?;
  Ok(store)
}

fn validate_legacy_counts(raw: &Value, store: &AccountsStoreFile) -> Result<(), String> {
  fn checked<'a>(raw: &'a Value, field: &str, alias: &str, count: usize) -> Result<&'a [Value], String> {
    let Some(records) = raw.get(field).or_else(|| raw.get(alias)) else {
      return Ok(&[]);
    };
    records.as_array().filter(|items| items.len() == count).map(Vec::as_slice)
      .ok_or_else(|| format!("旧数据 {field} 条数校验失败"))
  }

  for (field, alias, count) in [
    ("accounts", "accounts", store.accounts.len()),
    ("notes", "notes", store.notes.len()),
    ("promptTemplates", "prompt_templates", store.prompt_templates.len()),
  ] {
    checked(raw, field, alias, count)?;
  }
  let groups = checked(raw, "groupChats", "group_chats", store.group_chats.len())?;
  for (item, group) in groups.iter().zip(&store.group_chats) {
    let messages = checked(item, "messages", "messages", group.messages.len())?;
    for (entry, message) in messages.iter().zip(&group.messages) {
      if entry.get("task").is_some_and(|task| !task.is_null()) && message.task.is_none() {
        return Err("旧数据群聊任务校验失败".to_string());
      }
    }
  }
  Ok(())
}

pub fn load_or_migrate_store(path: &Path, key: crate::secure::DataKey) -> LoadedAccountsStore {
  let (mut storage, mut store, mut startup_notice) = AccountStorage::open(path, key);
  let conflicts = detect_conflicts(&store.accounts);
  if !conflicts.is_empty() {
    store.last_committed = None;
    startup_notice = Some("检测到账号 UUID 归属冲突，已停留在管理页等待处理".to_string());
  }
  LoadedAccountsStore { storage, store, conflicts, startup_notice }
}

#[cfg(test)]
mod tests {
  use super::{migrate_from_value, GroupWorkflowMode, STORE_VERSION};
  use serde_json::json;


  #[test]
  fn migrate_cookie_expiry_supports_camel_snake_and_clears_logged_out() {
    let raw = json!({
      "version": 2,
      "accounts": [
        {
          "providerId": "muse",
          "uuid": "00000000-0000-4000-8000-000000000021",
          "alias": "auth_camel",
          "authState": "authenticated",
          "cookieExpiresAtMs": 1800000000000u64,
          "cookieSessionOnly": false
        },
        {
          "providerId": "muse",
          "uuid": "00000000-0000-4000-8000-000000000022",
          "alias": "session_snake",
          "auth_state": "authenticated",
          "cookie_session_only": true
        },
        {
          "providerId": "muse",
          "uuid": "00000000-0000-4000-8000-000000000023",
          "alias": "logged_out_cleared",
          "authState": "logged_out",
          "quotaText": "已使用 7%",
          "quotaPercent": 93,
          "cookieExpiresAtMs": 1800000000000u64,
          "cookieSessionOnly": true
        }
      ]
    });

    let (store, _) = migrate_from_value(raw).expect("migrate cookie expiry should succeed");
    assert_eq!(store.accounts.len(), 3);
    assert_eq!(store.accounts[0].cookie_expires_at_ms, Some(1_800_000_000_000));
    assert!(!store.accounts[0].cookie_session_only);
    assert_eq!(store.accounts[1].cookie_expires_at_ms, None);
    assert!(store.accounts[1].cookie_session_only);
    assert_eq!(store.accounts[2].cookie_expires_at_ms, None);
    assert!(!store.accounts[2].cookie_session_only);
    assert_eq!(store.accounts[2].quota_text.as_deref(), Some("已使用 7%"));
    assert_eq!(store.accounts[2].quota_percent, Some(93));
  }

  #[test]
  fn migrate_group_chats_prunes_orphans_and_recovers_inflight_messages() {
    use super::GroupReplyStatus;

    let raw = json!({
      "version": 2,
      "accounts": [
        {
          "providerId": "muse",
          "uuid": "00000000-0000-4000-8000-000000000031",
          "alias": "m1",
          "authState": "authenticated"
        }
      ],
      "groupChats": [
        {
          "id": "g1",
          "name": "研究群",
          "members": [
            { "providerId": "muse", "uuid": "00000000-0000-4000-8000-000000000031" },
            { "providerId": "muse", "uuid": "00000000-0000-4000-8000-000000000031" },
          ],
          "sharedContext": "  使用简体中文回答  ",
          "sharedSkills": [
            {
              "id": "sk1",
              "name": "严谨校验",
              "description": "检查边界条件",
              "content": "给出结论前说明前置条件",
              "enabled": true
            }
          ],
          "memberRoles": [
            {
              "member": { "providerId": "muse", "uuid": "00000000-0000-4000-8000-000000000031" },
              "role": "主架构师"
            },
            {
              "role": "已移除成员角色"
            }
          ],
          "messages": [
            {
              "id": "m_stream_partial",
              "role": "assistant",
              "senderName": "m1",
              "content": "partial reply",
              "status": "streaming"
            },
            {
              "id": "m_sending_empty",
              "role": "assistant",
              "senderName": "m1",
              "content": "",
              "status": "sending"
            },
            {
              "id": "m_queued_empty",
              "role": "assistant",
              "senderName": "m1",
              "content": "",
              "status": "queued"
            }
          ]
        }
      ]
    });

    let (store, dirty) = migrate_from_value(raw).expect("migrate groupChats should succeed");
    assert!(dirty);
    assert_eq!(store.group_chats.len(), 1);
    let g = &store.group_chats[0];
    assert_eq!(g.members.len(), 1);
    assert_eq!(g.members[0].uuid, "00000000-0000-4000-8000-000000000031");
    assert_eq!(g.shared_context, "使用简体中文回答");
    assert_eq!(g.shared_skills.len(), 1);
    assert_eq!(g.shared_skills[0].name, "严谨校验");
    assert_eq!(g.member_roles.len(), 1);
    assert_eq!(g.member_roles[0].role, "主架构师");
    assert_eq!(g.messages.len(), 3);
    assert_eq!(g.messages[0].status, GroupReplyStatus::Done);
    assert_eq!(g.messages[1].status, GroupReplyStatus::Error);
    assert!(g.messages[1].error.is_some());
    assert_eq!(g.messages[2].status, GroupReplyStatus::Error);
  }
}
