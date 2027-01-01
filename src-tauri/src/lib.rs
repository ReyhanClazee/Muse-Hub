mod doc_extract;
mod group_orchestrator;
mod group_transport;
mod platform;
mod protocol_client;
mod protocol_muse;
mod quota_sync;
mod reply_text;
mod secure;
mod providers;
mod session_manager;
mod storage;
mod tahap3;

use session_manager::{CachedMediaPayload, ManagerSnapshot, ScanQrResult, SessionManager, APP_TITLE};
use storage::{AccountKey, GroupMemberRole, GroupSharedSkill, GroupWorkflowMode, SubscriptionNode};
#[cfg(desktop)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};


#[cfg(desktop)]
static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(desktop)]
static MANAGER_UI_MOUNTED: AtomicBool = AtomicBool::new(false);

#[cfg(desktop)]
struct TrayItems {
  toggle: tauri::menu::MenuItem<tauri::Wry>,
  quit: tauri::menu::MenuItem<tauri::Wry>,
}

#[tauri::command]
async fn get_manager_state(mgr: State<'_, Arc<SessionManager>>) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  // Spawn + timeout: lock yang macet atau panic di task tidak boleh membuat
  // invoke frontend menggantung selamanya. Error berkode ringkas dan aman
  // untuk screenshot (tanpa path/cookie/isi data).
  let mgr = Arc::clone(&mgr);
  let task = tauri::async_runtime::spawn(async move {
    if mgr.storage_error().await.is_some() {
      return Err("MH-STORAGE-01".to_string());
    }
    Ok(mgr.get_snapshot().await)
  });
  match tokio::time::timeout(std::time::Duration::from_secs(10), task).await {
    Ok(Ok(result)) => result,
    Ok(Err(_join_error)) => Err("MH-BACKEND-PANIC".to_string()),
    Err(_elapsed) => Err("MH-BACKEND-TIMEOUT".to_string()),
  }
}

#[tauri::command]
async fn get_lock_state(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
) -> Result<serde_json::Value, String> {
  let mut state = serde_json::to_value(mgr.app_lock.state()).map_err(|_| "MH-LOCK-07")?;
  #[cfg(target_os = "android")]
  {
    let status = platform::mobile::biometric_status(&app)
      .await
      .unwrap_or_else(|_| "unsupported".to_string());
    state["biometricStatus"] = serde_json::Value::String(status);
  }
  #[cfg(not(target_os = "android"))]
  {
    let _ = &app;
    state["biometricStatus"] = serde_json::Value::String("unsupported".to_string());
  }
  Ok(state)
}

#[tauri::command]
async fn set_app_pin(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  pin: String,
  biometric_enabled: bool,
) -> Result<secure::LockState, String> {
  let state = mgr.app_lock.set_pin(&pin, biometric_enabled)?;
  // set_pin hanya saat tidak terkunci: cermin ke plugin = false.
  mgr.sync_app_locked_to_plugin(&app).await;
  Ok(state)
}

/// Startup yang tertunda karena aplikasi terkunci saat boot dijalankan
/// sekali setelah unlock sukses (idempoten di run_startup_tasks).
fn spawn_startup_after_unlock(app: &AppHandle, mgr: &Arc<SessionManager>) {
  let app = app.clone();
  let mgr = Arc::clone(mgr);
  tauri::async_runtime::spawn(async move {
    mgr.run_startup_tasks(&app).await;
  });
}

#[tauri::command]
async fn unlock_with_pin(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  pin: String,
) -> Result<secure::LockState, String> {
  let state = mgr.app_lock.unlock_with_pin(&pin)?;
  mgr.sync_app_locked_to_plugin(&app).await;
  spawn_startup_after_unlock(&app, &mgr);
  Ok(state)
}

#[tauri::command]
async fn unlock_with_biometric(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
) -> Result<secure::LockState, String> {
  #[cfg(target_os = "android")]
  {
    if !mgr.app_lock.state().biometric_enabled {
      return Err("MH-LOCK-06".to_string());
    }
    match platform::mobile::authenticate_biometric(&app).await?.as_str() {
      "ok" => {
        let state = mgr.app_lock.unlock_with_biometric()?;
        mgr.sync_app_locked_to_plugin(&app).await;
        spawn_startup_after_unlock(&app, &mgr);
        Ok(state)
      }
      "cancelled" => Err("MH-LOCK-04".to_string()),
      "lockout" => Err("MH-LOCK-05".to_string()),
      _ => Err("MH-LOCK-06".to_string()),
    }
  }
  #[cfg(not(target_os = "android"))]
  {
    let _ = (&app, &mgr);
    Err("MH-LOCK-06".to_string())
  }
}

#[tauri::command]
async fn lock_app(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
) -> Result<secure::LockState, String> {
  let state = mgr.app_lock.lock();
  mgr.sync_app_locked_to_plugin(&app).await;
  Ok(state)
}

#[tauri::command]
async fn disable_app_lock(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  pin: String,
) -> Result<secure::LockState, String> {
  let state = mgr.app_lock.disable_with_pin(&pin)?;
  mgr.sync_app_locked_to_plugin(&app).await;
  spawn_startup_after_unlock(&app, &mgr);
  Ok(state)
}

#[tauri::command]
async fn disable_app_lock_biometric(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
) -> Result<secure::LockState, String> {
  #[cfg(target_os = "android")]
  {
    if !mgr.app_lock.state().biometric_enabled {
      return Err("MH-LOCK-06".to_string());
    }
    match platform::mobile::authenticate_biometric(&app).await?.as_str() {
      "ok" => {
        let state = mgr.app_lock.disable_verified()?;
        mgr.sync_app_locked_to_plugin(&app).await;
        spawn_startup_after_unlock(&app, &mgr);
        Ok(state)
      }
      "cancelled" => Err("MH-LOCK-04".to_string()),
      "lockout" => Err("MH-LOCK-05".to_string()),
      _ => Err("MH-LOCK-06".to_string()),
    }
  }
  #[cfg(not(target_os = "android"))]
  {
    let _ = (&app, &mgr);
    Err("MH-LOCK-06".to_string())
  }
}

#[tauri::command]
fn set_biometric_enabled(
  mgr: State<'_, Arc<SessionManager>>,
  enabled: bool,
) -> Result<secure::LockState, String> {
  mgr.app_lock.set_biometric_enabled(enabled)
}

#[tauri::command]
fn mark_manager_ui_painted(app: AppHandle) {
  #[cfg(desktop)]
  MANAGER_UI_MOUNTED.store(true, Ordering::SeqCst);
  if let Ok(dir) = app.path().app_data_dir() {
  }
}



#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn add_account(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  provider_id: String,
  alias: String,
  timezone: Option<String>,
  group_name: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  mgr
    .add_account(
      &app,
      &provider_id,
      &alias,
      timezone.as_deref(),
      group_name.as_deref(),
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn rename_account(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  provider_id: String,
  uuid: String,
  alias: String,
  timezone: Option<String>,
  group_name: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  mgr
    .update_account_settings(
      &app,
      &provider_id,
      &uuid,
      &alias,
      timezone.as_deref(),
      group_name.as_deref(),
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn update_account_profile(
  mgr: State<'_, Arc<SessionManager>>,
  provider_id: String,
  uuid: String,
  alias: String,
  role: Option<String>,
  avatar_color: Option<String>,
  profile_avatar_url: Option<String>,
  avatar_choice: Option<String>,
  background_url: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  mgr
    .update_account_profile(
      &provider_id,
      &uuid,
      &alias,
      role,
      avatar_color,
      profile_avatar_url,
      avatar_choice,
      background_url,
    )
    .await
}

#[tauri::command]
async fn batch_set_account_group(
  mgr: State<'_, Arc<SessionManager>>,
  account_keys: Vec<storage::AccountKey>,
  group_name: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  mgr
    .batch_set_account_group(&account_keys, group_name.as_deref())
    .await
}

#[tauri::command]
async fn rename_account_group(
  mgr: State<'_, Arc<SessionManager>>,
  old_name: String,
  new_name: Option<String>,
  provider_id: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  mgr
    .rename_account_group(&old_name, new_name.as_deref(), provider_id.as_deref())
    .await
}









#[tauri::command]
async fn set_account_lightweight_chat(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
  enabled: bool,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以切换轻量单聊模式".to_string());
  }
  mgr
    .set_account_lightweight_chat(&app, &provider_id, &uuid, enabled)
    .await
}

#[tauri::command]
async fn prewarm_account(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
) -> Result<(), String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以预热账号".to_string());
  }
  mgr.prewarm_account(&app, &provider_id, &uuid).await
}

#[tauri::command]
async fn batch_set_lightweight_chat(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  enabled: bool,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以批量切换轻量模式".to_string());
  }
  mgr.batch_set_lightweight_chat(&app, enabled).await
}

#[tauri::command]
async fn send_direct_message(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
  content: String,
  attachments: Option<Vec<crate::protocol_client::DirectUploadAttachment>>,
  client_msg_id: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以发送单聊消息".to_string());
  }
  mgr
    .send_direct_message_with_client_id(
      &app, &provider_id, &uuid, &content, attachments, None, client_msg_id,
    )
    .await
}

#[tauri::command]
async fn resolve_direct_approval(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
  msg_id: String,
  decision: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以处理单聊授权".to_string());
  }
  mgr
    .resolve_direct_approval(&app, &provider_id, &uuid, &msg_id, &decision)
    .await
}

#[tauri::command]
async fn clear_direct_chat(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以开启新对话".to_string());
  }
  mgr.clear_direct_chat(&app, &provider_id, &uuid).await
}

#[tauri::command]
async fn cancel_direct_message(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
  msg_id: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以停止单聊回复".to_string());
  }
  mgr
    .cancel_direct_message(&app, &provider_id, &uuid, &msg_id)
    .await
}

#[tauri::command]
async fn retry_direct_message(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
  msg_id: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以重试单聊回复".to_string());
  }
  mgr
    .retry_direct_message(&app, &provider_id, &uuid, &msg_id)
    .await
}

#[tauri::command]
async fn export_chat_markdown(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  filename: String,
  content: String,
) -> Result<session_manager::ExportChatMarkdownResponse, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以导出对话记录".to_string());
  }
  mgr.export_chat_markdown(&app, &filename, &content).await
}

#[tauri::command]
async fn export_encrypted_backup(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  password: String,
) -> Result<session_manager::ExportEncryptedBackupResponse, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以导出加密备份".to_string());
  }
  mgr.export_encrypted_backup(&app, &password).await
}

#[tauri::command]
async fn preview_encrypted_backup(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  content: String,
  password: String,
) -> Result<session_manager::BackupPreview, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("MH-BACKUP-02".to_string());
  }
  mgr.preview_encrypted_backup(&content, &password).await
}

#[tauri::command]
async fn restore_encrypted_backup(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  content: String,
  password: String,
  mode: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("MH-BACKUP-02".to_string());
  }
  mgr.restore_encrypted_backup(&app, &content, &password, &mode).await
}

#[tauri::command]
async fn set_protocol_capture_enabled(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  enabled: bool,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以切换协议抓包诊断".to_string());
  }
  mgr.set_protocol_capture_enabled(&app, enabled).await
}

#[tauri::command]
async fn export_protocol_capture(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
) -> Result<session_manager::ExportProtocolCaptureResponse, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以导出协议抓包日志".to_string());
  }
  mgr.export_protocol_capture(&app).await
}

#[tauri::command]
async fn remove_account(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  provider_id: String,
  uuid: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  mgr.remove_account(&app, &provider_id, &uuid).await
}

#[tauri::command]
async fn batch_remove_accounts(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  account_keys: Vec<storage::AccountKey>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  mgr.batch_remove_accounts(&app, &account_keys).await
}

#[tauri::command]
async fn reorder_accounts(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  ordered_uuids: Vec<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以调整账号顺序".to_string());
  }
  mgr.reorder_accounts(&provider_id, ordered_uuids).await
}



#[tauri::command]
async fn reorder_group_chats(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  ordered_group_ids: Vec<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以调整群聊顺序".to_string());
  }
  mgr.reorder_group_chats(ordered_group_ids).await
}

#[tauri::command]
async fn reveal_downloaded_file(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  download_id: u64,
) -> Result<(), String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以打开下载文件夹".to_string());
  }
  mgr.reveal_downloaded_file(download_id).await
}

#[tauri::command]
async fn pick_download_directory(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  current_directory: Option<std::path::PathBuf>,
) -> Result<Option<String>, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以选择下载目录".to_string());
  }
  #[cfg(desktop)]
  {
    use tauri_plugin_dialog::DialogExt;

    let mut dialog = app.dialog().file().set_parent(&webview.window());
    if let Some(directory) = current_directory
      .filter(|path| path.is_absolute() && path.is_dir())
      .or_else(|| app.path().download_dir().ok())
    {
      dialog = dialog.set_directory(directory);
    }
    let (sender, receiver) = tokio::sync::oneshot::channel();
    dialog.pick_folder(move |path| {
      let _ = sender.send(path);
    });
    receiver
      .await
      .map_err(|_| "无法打开目录选择器".to_string())?
      .map(|path| {
        path.into_path()
          .map_err(|err| err.to_string())?
          .into_os_string()
          .into_string()
          .map_err(|_| "下载目录路径包含不支持的字符".to_string())
      })
      .transpose()
  }
  #[cfg(not(desktop))]
  {
    let _ = (app, current_directory);
    Err("当前平台不支持选择下载目录".to_string())
  }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PickedLocalAttachment {
  name: String,
  mime_type: String,
  size: u64,
  is_binary: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  text_content: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  data_base64: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  preview_data_url: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  local_path: Option<String>,
}

#[cfg(desktop)]
fn infer_picked_mime(path: &std::path::Path) -> &'static str {
  let ext = path
    .extension()
    .and_then(|s| s.to_str())
    .map(|s| s.to_ascii_lowercase())
    .unwrap_or_default();
  match ext.as_str() {
    "png" => "image/png",
    "jpg" | "jpeg" => "image/jpeg",
    "webp" => "image/webp",
    "gif" => "image/gif",
    "bmp" => "image/bmp",
    "svg" => "image/svg+xml",
    "avif" => "image/avif",
    "heic" => "image/heic",
    "heif" => "image/heif",
    "ico" => "image/x-icon",
    "mp4" | "m4v" => "video/mp4",
    "webm" => "video/webm",
    "mov" => "video/quicktime",
    "mkv" => "video/x-matroska",
    "avi" => "video/x-msvideo",
    "mp3" => "audio/mpeg",
    "wav" => "audio/wav",
    "ogg" | "opus" => "audio/ogg",
    "m4a" => "audio/mp4",
    "flac" => "audio/flac",
    "aac" => "audio/aac",
    "pdf" => "application/pdf",
    "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "doc" => "application/msword",
    "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "xls" => "application/vnd.ms-excel",
    "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "ppt" => "application/vnd.ms-powerpoint",
    "zip" => "application/zip",
    "7z" => "application/x-7z-compressed",
    "tar" => "application/x-tar",
    "gz" | "tgz" => "application/gzip",
    "json" => "application/json",
    "md" | "markdown" => "text/markdown",
    "csv" => "text/csv",
    "xml" => "application/xml",
    "html" | "htm" => "text/html",
    "txt" | "log" | "py" | "rs" | "ts" | "tsx" | "js" | "jsx" | "css" | "sql" | "sh"
    | "yaml" | "yml" | "toml" | "ini" => "text/plain",
    _ => "application/octet-stream",
  }
}

#[cfg(desktop)]
fn is_heic_mime_or_name(mime: &str, name: &str) -> bool {
  let m = mime.trim().to_ascii_lowercase();
  if m == "image/heic" || m == "image/heif" || m == "image/heic-sequence" || m == "image/heif-sequence" {
    return true;
  }
  let lower = name.trim().to_ascii_lowercase();
  lower.ends_with(".heic") || lower.ends_with(".heif")
}

#[cfg(desktop)]
fn run_cmd_with_timeout(cmd: &mut std::process::Command, timeout: std::time::Duration) -> bool {
  let Ok(mut child) = cmd
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .spawn()
  else {
    return false;
  };
  let deadline = std::time::Instant::now() + timeout;
  loop {
    match child.try_wait() {
      Ok(Some(status)) => return status.success(),
      Ok(None) => {
        if std::time::Instant::now() >= deadline {
          let _ = child.kill();
          let _ = child.wait();
          return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
      }
      Err(_) => {
        let _ = child.kill();
        let _ = child.wait();
        return false;
      }
    }
  }
}

#[cfg(desktop)]
fn convert_heic_bytes_to_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
  let token = uuid::Uuid::new_v4().simple().to_string();
  let tmp = std::env::temp_dir();
  let in_path = tmp.join(format!("musehub-heic-{token}.heic"));
  let out_path = tmp.join(format!("musehub-heic-{token}.jpg"));
  if std::fs::write(&in_path, bytes).is_err() {
    return None;
  }

  let cmd_timeout = std::time::Duration::from_secs(15);
  #[allow(unused_assignments)]
  let mut converted = false;
  #[cfg(target_os = "macos")]
  {
    let mut cmd = std::process::Command::new("/usr/bin/sips");
    cmd
      .args(["-s", "format", "jpeg", "-s", "formatOptions", "90"])
      .arg(&in_path)
      .arg("--out")
      .arg(&out_path);
    converted = run_cmd_with_timeout(&mut cmd, cmd_timeout);
  }
  #[cfg(windows)]
  {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd
      .args(["-y", "-i"])
      .arg(&in_path)
      .args(["-frames:v", "1", "-q:v", "2"])
      .arg(&out_path)
      .creation_flags(CREATE_NO_WINDOW);
    converted = run_cmd_with_timeout(&mut cmd, cmd_timeout);
    if !converted {
      let ps = r#"
$ErrorActionPreference='Stop'
$src = $env:MUSEHUB_HEIC_SRC
$dst = $env:MUSEHUB_HEIC_DST
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
$asTaskAction = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncAction' })[0]
function Await($op,$t){ $m=$asTaskGeneric.MakeGenericMethod($t); $task=$m.Invoke($null,@($op)); $task.Wait(); $task.Result }
function AwaitAction($op){ $task=$asTaskAction.Invoke($null,@($op)); $task.Wait() }
[Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime] | Out-Null
[Windows.Graphics.Imaging.BitmapDecoder,Windows.Graphics.Imaging,ContentType=WindowsRuntime] | Out-Null
[Windows.Graphics.Imaging.BitmapEncoder,Windows.Graphics.Imaging,ContentType=WindowsRuntime] | Out-Null
$inFile = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($src)) ([Windows.Storage.StorageFile])
$inStream = Await ($inFile.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
$decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($inStream)) ([Windows.Graphics.Imaging.BitmapDecoder])
$bmp = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
$outDir = Split-Path -Parent $dst
$outName = Split-Path -Leaf $dst
$folder = Await ([Windows.Storage.StorageFolder]::GetFolderFromPathAsync($outDir)) ([Windows.Storage.StorageFolder])
$outFile = Await ($folder.CreateFileAsync($outName, [Windows.Storage.CreationCollisionOption]::ReplaceExisting)) ([Windows.Storage.StorageFile])
$outStream = Await ($outFile.OpenAsync([Windows.Storage.FileAccessMode]::ReadWrite)) ([Windows.Storage.Streams.IRandomAccessStream])
$encoder = Await ([Windows.Graphics.Imaging.BitmapEncoder]::CreateAsync([Windows.Graphics.Imaging.BitmapEncoder]::JpegEncoderId, $outStream)) ([Windows.Graphics.Imaging.BitmapEncoder])
$encoder.SetSoftwareBitmap($bmp)
AwaitAction ($encoder.FlushAsync())
$inStream.Dispose(); $outStream.Dispose()
"#;
      let mut ps_cmd = std::process::Command::new("powershell");
      ps_cmd
        .args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .env("MUSEHUB_HEIC_SRC", &in_path)
        .env("MUSEHUB_HEIC_DST", &out_path)
        .creation_flags(CREATE_NO_WINDOW);
      converted = run_cmd_with_timeout(&mut ps_cmd, cmd_timeout);
    }
  }
  #[cfg(all(not(target_os = "macos"), not(windows)))]
  {
    let mut cmd = std::process::Command::new("heif-convert");
    cmd.arg(&in_path).arg(&out_path);
    converted = run_cmd_with_timeout(&mut cmd, cmd_timeout);
    if !converted {
      let mut ff_cmd = std::process::Command::new("ffmpeg");
      ff_cmd
        .args(["-y", "-i"])
        .arg(&in_path)
        .args(["-frames:v", "1", "-q:v", "2"])
        .arg(&out_path);
      converted = run_cmd_with_timeout(&mut ff_cmd, cmd_timeout);
    }
  }

  let out_bytes = if converted {
    std::fs::read(&out_path).ok().filter(|b| !b.is_empty())
  } else {
    None
  };
  let _ = std::fs::remove_file(&in_path);
  let _ = std::fs::remove_file(&out_path);
  out_bytes
}

#[cfg(desktop)]
fn replace_ext_with_jpg(name: &str) -> String {
  match name.rfind('.') {
    Some(idx) if idx > 0 => format!("{}.jpg", &name[..idx]),
    _ => format!("{name}.jpg"),
  }
}

#[cfg(desktop)]
fn can_preview_image_mime(mime: &str) -> bool {
  let m = mime.to_ascii_lowercase();
  if m == "image/heic"
    || m == "image/heif"
    || m == "image/heic-sequence"
    || m == "image/heif-sequence"
  {
    return cfg!(target_os = "macos");
  }
  m.starts_with("image/")
}

#[tauri::command]
async fn read_clipboard_image(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
) -> Result<Option<PickedLocalAttachment>, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以读取剪贴板图片".to_string());
  }
  #[cfg(desktop)]
  {
    use base64::Engine as _;
    let res = tokio::task::spawn_blocking(|| -> Result<Option<PickedLocalAttachment>, String> {
      let mut cb = match arboard::Clipboard::new() {
        Ok(c) => c,
        Err(_) => return Ok(None),
      };
      let img = match cb.get_image() {
        Ok(i) => i,
        Err(_) => return Ok(None),
      };
      if img.width == 0 || img.height == 0 || img.bytes.is_empty() {
        return Ok(None);
      }
      let rgba = image::RgbaImage::from_raw(
        img.width as u32,
        img.height as u32,
        img.bytes.into_owned(),
      )
      .ok_or_else(|| "剪贴板图片像素数据无效".to_string())?;
      let mut png_bytes = Vec::new();
      let mut cursor = std::io::Cursor::new(&mut png_bytes);
      image::DynamicImage::ImageRgba8(rgba)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| format!("编码剪贴板图片失败: {e}"))?;
      if png_bytes.is_empty() || png_bytes.len() > 50 * 1024 * 1024 {
        return Ok(None);
      }
      let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
      let name = format!("screenshot-{ts}.png");
      let size = png_bytes.len() as u64;
      let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
      let preview_data_url = if png_bytes.len() <= 12 * 1024 * 1024 {
        Some(format!("data:image/png;base64,{b64}"))
      } else {
        None
      };
      Ok(Some(PickedLocalAttachment {
        name,
        mime_type: "image/png".to_string(),
        size,
        is_binary: true,
        text_content: None,
        data_base64: Some(b64),
        preview_data_url,
        local_path: None,
      }))
    })
    .await
    .map_err(|e| format!("读取剪贴板图片失败: {e}"))??;
    Ok(res)
  }
  #[cfg(not(desktop))]
  {
    Ok(None)
  }
}

#[tauri::command]
async fn convert_heic_to_jpeg(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  name: String,
  data_base64: String,
) -> Result<Option<PickedLocalAttachment>, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以转换图片".to_string());
  }
  #[cfg(desktop)]
  {
    use base64::Engine as _;
    if data_base64.len() > 70_000_000 {
      return Err("HEIC melebihi batas 50 MB".to_string());
    }
    let raw = base64::engine::general_purpose::STANDARD
      .decode(data_base64.trim())
      .map_err(|e| format!("解码 HEIC 数据失败: {e}"))?;
    if raw.is_empty() || raw.len() > 50 * 1024 * 1024 {
      return Ok(None);
    }
    let converted = tokio::task::spawn_blocking(move || convert_heic_bytes_to_jpeg(&raw))
      .await
      .map_err(|e| format!("转换 HEIC 失败: {e}"))?;
    let Some(jpg_bytes) = converted else {
      return Ok(None);
    };
    let size = jpg_bytes.len() as u64;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&jpg_bytes);
    let preview_data_url = if jpg_bytes.len() <= 12 * 1024 * 1024 {
      Some(format!("data:image/jpeg;base64,{b64}"))
    } else {
      None
    };
    Ok(Some(PickedLocalAttachment {
      name: replace_ext_with_jpg(&name),
      mime_type: "image/jpeg".to_string(),
      size,
      is_binary: true,
      text_content: None,
      data_base64: Some(b64),
      preview_data_url,
      local_path: None,
    }))
  }
  #[cfg(not(desktop))]
  {
    let _ = (name, data_base64);
    // Android belum punya konverter HEIC: tolak jujur, jangan kirim apa adanya.
    Err("HEIC/HEIF belum didukung di Android; ubah ke JPG/PNG dulu".to_string())
  }
}

#[tauri::command]
async fn pick_local_attachment_files(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  max_count: Option<usize>,
) -> Result<Vec<PickedLocalAttachment>, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以选择附件".to_string());
  }
  #[cfg(desktop)]
  {
    use base64::Engine as _;
    use tauri_plugin_dialog::DialogExt;

    let cap = max_count.unwrap_or(6).clamp(1, 6);
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app
      .dialog()
      .file()
      .set_parent(&webview.window())
      .pick_files(move |paths| {
        let _ = sender.send(paths);
      });
    let picked = receiver
      .await
      .map_err(|_| "无法打开文件选择器".to_string())?;
    let Some(file_paths) = picked else {
      return Ok(Vec::new());
    };
    const INLINE_UPLOAD_LIMIT: u64 = 50 * 1024 * 1024;
    let paths: Vec<std::path::PathBuf> = file_paths
      .into_iter()
      .take(cap)
      .filter_map(|fp| fp.into_path().ok())
      .collect();
    let out = tokio::task::spawn_blocking(move || {
      let mut out = Vec::new();
      for path in paths {
        let Ok(meta) = std::fs::metadata(&path) else {
          continue;
        };
        if !meta.is_file() {
          continue;
        }
        let size = meta.len();
        let name = path
          .file_name()
          .map(|s| s.to_string_lossy().to_string())
          .filter(|s| !s.is_empty())
          .unwrap_or_else(|| "file.bin".to_string());
        let abs_str = path.to_string_lossy().to_string();
        let mime = infer_picked_mime(&path).to_string();
        let is_img = mime.starts_with("image/");
        let is_media = is_img || mime.starts_with("video/") || mime.starts_with("audio/");

        if size > INLINE_UPLOAD_LIMIT {
          out.push(PickedLocalAttachment {
            name,
            mime_type: mime,
            size,
            is_binary: true,
            text_content: None,
            data_base64: None,
            preview_data_url: None,
            local_path: Some(abs_str),
          });
          continue;
        }

        let Ok(mut bytes) = std::fs::read(&path) else {
          continue;
        };
        let mut name = name;
        let mut mime = mime;
        let mut size = size;
        let mut local_path = Some(abs_str);
        if is_heic_mime_or_name(&mime, &name) {
          if let Some(jpg) = convert_heic_bytes_to_jpeg(&bytes) {
            name = replace_ext_with_jpg(&name);
            mime = "image/jpeg".to_string();
            size = jpg.len() as u64;
            bytes = jpg;
            local_path = None;
          }
        }
        if !is_media && bytes.len() <= 60 * 1024 && !bytes.contains(&0) {
          if let Ok(text) = std::str::from_utf8(&bytes) {
            out.push(PickedLocalAttachment {
              name,
              mime_type: mime,
              size,
              is_binary: false,
              text_content: Some(text.to_string()),
              data_base64: None,
              preview_data_url: None,
              local_path,
            });
            continue;
          }
        }
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let preview_data_url = if can_preview_image_mime(&mime) && bytes.len() <= 12 * 1024 * 1024 {
          Some(format!("data:{mime};base64,{b64}"))
        } else {
          None
        };
        out.push(PickedLocalAttachment {
          name,
          mime_type: mime,
          size,
          is_binary: true,
          text_content: None,
          data_base64: Some(b64),
          preview_data_url,
          local_path,
        });
      }
      out
    })
    .await
    .map_err(|e| format!("读取附件失败: {e}"))?;
    Ok(out)
  }
  #[cfg(not(desktop))]
  {
    let _ = (app, max_count);
    Err("移动端请使用系统文件选择器".to_string())
  }
}

#[tauri::command]
async fn switch_account(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  provider_id: String,
  uuid: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  mgr.switch_account(&app, &provider_id, &uuid).await
}

/// 0.9.43: sembunyikan webview login tanpa logout/hapus sesi.
/// Frontend memanggilnya saat pindah halaman / tombol Tutup.
#[tauri::command]
async fn hide_login_view(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以隐藏登录窗口".to_string());
  }
  mgr.hide_login_view(&app).await
}

#[tauri::command]
async fn set_modal_active(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  active: bool,
) -> Result<(), String> {
  mgr.ensure_unlocked()?;
  mgr.set_modal_active(&app, active).await
}

#[tauri::command]
async fn focus_manager_webview(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
) -> Result<(), String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以请求焦点".to_string());
  }
  #[cfg(desktop)]
  platform::focus_desktop_webview(&webview);
  Ok(())
}

#[tauri::command]
async fn open_muse_network_url(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  uuid: String,
  url: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以打开 Muse 互联链接".to_string());
  }
  mgr.open_muse_network_url(&app, &uuid, url).await
}

#[tauri::command]
async fn set_ui_zoom(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  zoom_percent: u16,
  persist: Option<bool>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以修改缩放比例".to_string());
  }
  mgr
    .set_ui_zoom(&app, zoom_percent, persist.unwrap_or(true))
    .await
}

#[tauri::command]
async fn set_desktop_drawer_open(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  open: bool,
) -> Result<(), String> {
  mgr.ensure_unlocked()?;
  mgr.set_desktop_drawer_open(&app, open).await
}

#[tauri::command]
async fn set_desktop_resizing(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  active: bool,
) -> Result<(), String> {
  mgr.ensure_unlocked()?;
  mgr.set_desktop_resizing(&app, active).await
}

#[tauri::command]
async fn set_desktop_left_pane_width(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  width: f64,
  top_offset: Option<f64>,
  right_inset: Option<f64>,
  bottom_inset: Option<f64>,
  viewport_width: Option<f64>,
  viewport_height: Option<f64>,
) -> Result<(), String> {
  mgr.ensure_unlocked()?;
  mgr
    .set_desktop_left_pane_width(
      &app,
      width,
      top_offset,
      right_inset,
      bottom_inset,
      viewport_width,
      viewport_height,
    )
    .await
}

#[tauri::command]
async fn set_app_theme(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  mode: String,
  effective_dark: bool,
) -> Result<(), String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以切换应用主题".to_string());
  }
  mgr.set_app_theme(&app, &mode, effective_dark).await
}

#[tauri::command]
async fn set_app_language(
  app: AppHandle,
  webview: tauri::Webview,
  language: String,
) -> Result<(), String> {
  if webview.label() != "manager" {
    return Err("Only the account manager can change the app language".to_string());
  }
  let english = language.trim().eq_ignore_ascii_case("en") || language.trim().to_ascii_lowercase().starts_with("en-");
  app.state::<Arc<SessionManager>>().set_ui_language(english);

  #[cfg(desktop)]
  {
    let (toggle, quit, tooltip) = if english {
      ("Show / Hide Window", "Quit Muse Hub", "Muse Hub · AI Account Manager")
    } else {
      ("Tampilkan / Sembunyikan Jendela", "Keluar Muse Hub", "Muse Hub · Semua akun Muse, satu tempat.")
    };
    let items = app.state::<TrayItems>();
    items.toggle.set_text(toggle).map_err(|err| err.to_string())?;
    items.quit.set_text(quit).map_err(|err| err.to_string())?;
    if let Some(tray) = app.tray_by_id("main-tray") {
      tray.set_tooltip(Some(tooltip)).map_err(|err| err.to_string())?;
    }
  }

  #[cfg(mobile)]
  platform::mobile::set_ui_language(&app, english).await?;

  Ok(())
}


#[tauri::command]
async fn resolve_uuid_conflict(
  mgr: State<'_, Arc<SessionManager>>,
  keep_provider_id: String,
  uuid: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  mgr.resolve_uuid_conflict(&keep_provider_id, &uuid).await
}

#[tauri::command]
async fn dismiss_notice(mgr: State<'_, Arc<SessionManager>>) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  Ok(mgr.dismiss_notice().await)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct QuotaSyncResult {
  snapshot: ManagerSnapshot,
  attempted: usize,
  succeeded: usize,
}

/// Sinkron kuota manual sungguhan (sebelumnya stub no-op sisa
/// pembersihan trigger_silent_sync: toast sukses tanpa fetch).
/// Gagal/kosong/timeout berkode MH-KUOTA-*; data terakhir valid di
/// snapshot tidak dihapus oleh kegagalan.
#[tauri::command]
async fn trigger_quota_sync(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
) -> Result<QuotaSyncResult, String> {
  mgr.ensure_unlocked()?;
  let mgr = Arc::clone(&mgr);
  let mut waited_ms = 0u64;
  let (attempted, succeeded, first_failure) = loop {
    let (attempted, succeeded, busy, first_failure) =
      mgr.refresh_web_accounts_quota_via_api(&app, true).await;
    if !busy {
      break (attempted, succeeded, first_failure);
    }
    if waited_ms >= 30_000 {
      return Err("MH-KUOTA-03".to_string());
    }
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    waited_ms += 500;
  };
  use crate::quota_sync::QuotaSyncOutcome as Outcome;
  match crate::quota_sync::quota_sync_outcome(attempted, succeeded, false) {
    Outcome::Success | Outcome::Partial => Ok(QuotaSyncResult {
      snapshot: mgr.get_snapshot().await,
      attempted,
      succeeded,
    }),
    Outcome::Empty => Err("MH-KUOTA-02".to_string()),
    // 0.9.41: kegagalan total meneruskan alasan spesifik pertama
    // (mis. "MH-KUOTA-05 HTTP 404") ke toast UI, bukan generik.
    Outcome::Failed | Outcome::Timeout => Err(
      first_failure
        .filter(|r| r.starts_with("MH-KUOTA-0"))
        .unwrap_or_else(|| "MH-KUOTA-01".to_string()),
    ),
  }
}


#[tauri::command]
async fn reload_account(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以刷新账号".to_string());
  }
  mgr.reload_account(&app, &provider_id, &uuid).await
}

#[tauri::command]
async fn clear_account_data(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
  force: Option<bool>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以清理账号缓存".to_string());
  }
  mgr.clear_account_data_with_options(&app, &provider_id, &uuid, force.unwrap_or(true)).await
}


#[tauri::command]
async fn set_user_avatar(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  avatar_url: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以修改头像".to_string());
  }
  mgr.set_user_avatar(&app, avatar_url).await
}

#[tauri::command]
async fn clear_account_video_cooldown(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以管理视频冷却".to_string());
  }
  let pid = providers::ProviderId::parse(&provider_id).ok_or_else(|| "无效的服务标识".to_string())?;
  mgr.clear_account_video_cooldown(&app, &pid, &uuid).await
}

#[tauri::command]
async fn update_app_settings(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  minimize_to_tray: bool,
  prevent_sleep: Option<bool>,
  global_shortcut: String,
  auto_approve: Option<bool>,
  shared_ip_warning_enabled: Option<bool>,
  max_warm_desktop_views: Option<u8>,
  idle_reclaim_mins: Option<u16>,
  silent_sync_interval_mins: Option<u16>,
  enable_protocol_transport: Option<bool>,
  ui_zoom_percent: Option<u16>,
  reply_notification_enabled: Option<bool>,
  reply_sound_enabled: Option<bool>,
  reply_sound_preset: Option<String>,
  reply_sound_volume: Option<u8>,
  reply_sound_custom_name: Option<String>,
  reply_sound_custom_data_url: Option<String>,
  clear_reply_sound_custom: Option<bool>,
  notify_only_when_background: Option<bool>,
  download_directory: Option<String>,
  translation_engine: Option<String>,
  translation_target_lang: Option<String>,
  translation_secondary_lang: Option<String>,
  translation_muse_uuids: Option<Vec<String>>,
  muse_video_auto_switch_enabled: Option<bool>,
  muse_direct_include_history: Option<bool>,
  muse_video_switch_scope: Option<String>,
  muse_video_switch_group: Option<String>,
  muse_video_cooldown_hours: Option<u16>,
  muse_video_max_switches: Option<u8>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以修改应用设置".to_string());
  }
  mgr
    .update_app_settings(
      &app,
      minimize_to_tray,
      prevent_sleep,
      &global_shortcut,
      auto_approve,
      shared_ip_warning_enabled,
      max_warm_desktop_views,
      idle_reclaim_mins,
      silent_sync_interval_mins,
      enable_protocol_transport,
      ui_zoom_percent,
      reply_notification_enabled,
      reply_sound_enabled,
      reply_sound_preset,
      reply_sound_volume,
      reply_sound_custom_name,
      reply_sound_custom_data_url,
      clear_reply_sound_custom,
      notify_only_when_background,
      download_directory,
      translation_engine,
      translation_target_lang,
      translation_secondary_lang,
      translation_muse_uuids,
      muse_video_auto_switch_enabled,
      muse_direct_include_history,
      muse_video_switch_scope,
      muse_video_switch_group,
      muse_video_cooldown_hours,
      muse_video_max_switches,
    )
    .await
}



#[tauri::command]
async fn test_reply_notification(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  enable_popup: bool,
  enable_sound: bool,
) -> Result<(), String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以测试通知".to_string());
  }
  mgr.test_reply_notification(&app, enable_popup, enable_sound).await
}

#[tauri::command]
async fn switch_direct_chat_topic(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
  topic_id: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以切换对话话题".to_string());
  }
  mgr
    .switch_direct_chat_topic(&app, &provider_id, &uuid, &topic_id)
    .await
}

#[tauri::command]
async fn delete_direct_chat_topic(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  provider_id: String,
  uuid: String,
  topic_id: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以删除历史话题".to_string());
  }
  mgr
    .delete_direct_chat_topic(&app, &provider_id, &uuid, &topic_id)
    .await
}

#[tauri::command]
async fn save_prompt_template(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  id: Option<String>,
  shortcut: String,
  title: String,
  content: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以保存提示词模板".to_string());
  }
  mgr
    .save_prompt_template(&app, id.as_deref(), &shortcut, &title, &content)
    .await
}

#[tauri::command]
async fn delete_prompt_template(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  id: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以删除提示词模板".to_string());
  }
  mgr.delete_prompt_template(&app, &id).await
}






























#[tauri::command]
async fn select_group_chat(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以切换群聊".to_string());
  }
  mgr.select_group_chat(&app, group_id).await
}

#[tauri::command]
async fn create_group_chat(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  name: String,
  members: Vec<AccountKey>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以创建群聊".to_string());
  }
  mgr.create_group_chat(&app, name, members).await
}

#[tauri::command]
async fn update_group_chat(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
  name: String,
  members: Vec<AccountKey>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以编辑群聊".to_string());
  }
  mgr.update_group_chat(&app, group_id, name, members).await
}

#[tauri::command]
async fn delete_group_chat(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以删除群聊".to_string());
  }
  mgr.delete_group_chat(&app, group_id).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn send_group_message(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
  content: String,
  target_members: Option<Vec<AccountKey>>,
  auto_channels: Option<Vec<String>>,
  attachments: Option<Vec<crate::protocol_client::DirectUploadAttachment>>,
  reply_to_id: Option<String>,
  template_id: Option<String>,
  client_msg_id: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以发送群聊消息".to_string());
  }
  mgr
    .send_group_message(&app, group_id, content, target_members, auto_channels, attachments, reply_to_id, template_id, client_msg_id)
    .await
}

#[tauri::command]
async fn retry_group_message(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
  msg_id: String,
  resume_commander: Option<bool>,
  force_retry: Option<bool>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以重试群聊消息".to_string());
  }
  mgr
    .retry_group_message(
      &app,
      group_id,
      msg_id,
      resume_commander.unwrap_or(false),
      force_retry.unwrap_or(false),
    )
    .await
}

#[tauri::command]
async fn resolve_group_approval(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
  msg_id: String,
  decision: String,
  input_text: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以处理群聊授权".to_string());
  }
  mgr
    .resolve_group_approval(&app, group_id, msg_id, decision, input_text)
    .await
}

#[tauri::command]
async fn load_chat_history(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  owner: String,
  before: usize,
) -> Result<Vec<storage::GroupChatMessage>, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以读取历史消息".to_string());
  }
  mgr.load_chat_history(owner, before).await
}

#[tauri::command]
async fn load_cached_media(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  cache_file: String,
) -> Result<CachedMediaPayload, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以读取媒体缓存".to_string());
  }
  mgr.load_cached_media(&app, cache_file).await
}

#[tauri::command]
async fn save_cached_media_to_downloads(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  cache_file: String,
  suggested_name: Option<String>,
) -> Result<String, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以保存附件".to_string());
  }
  mgr
    .save_cached_media_to_downloads(&app, cache_file, suggested_name)
    .await
}

#[tauri::command]
async fn save_media_url_to_downloads(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  url: String,
  suggested_name: Option<String>,
  mime_type: Option<String>,
  provider_id: Option<String>,
  account_uuid: Option<String>,
) -> Result<String, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以保存附件".to_string());
  }
  mgr
    .save_media_url_to_downloads(&app, url, suggested_name, mime_type, provider_id, account_uuid)
    .await
}

#[cfg(desktop)]
const DEFAULT_DESKTOP_WINDOW_WIDTH: f64 = 1360.0;
#[cfg(desktop)]
const DEFAULT_DESKTOP_WINDOW_HEIGHT: f64 = 860.0;

#[cfg(desktop)]
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct DesktopWindowState {
  width: f64,
  height: f64,
  #[serde(default)]
  maximized: bool,
}

#[cfg(desktop)]
fn desktop_window_state_path(app_data_dir: &std::path::Path) -> std::path::PathBuf {
  app_data_dir.join("desktop-window-state.json")
}

#[cfg(desktop)]
fn load_desktop_window_state(path: &std::path::Path) -> Option<DesktopWindowState> {
  let raw = std::fs::read_to_string(path).ok()?;
  let st: DesktopWindowState = serde_json::from_str(&raw).ok()?;
  if !st.width.is_finite()
    || !st.height.is_finite()
    || !(760.0..=7680.0).contains(&st.width)
    || !(520.0..=4320.0).contains(&st.height)
  {
    return None;
  }
  Some(st)
}

#[cfg(desktop)]
fn save_desktop_window_state(win: &tauri::Window, path: &std::path::Path) {
  if win.is_minimized().unwrap_or(false) || !win.is_visible().unwrap_or(true) {
    return;
  }
  let maximized = win.is_maximized().unwrap_or(false);
  let state = if maximized {
    let prev = load_desktop_window_state(path);
    DesktopWindowState {
      width: prev.as_ref().map(|s| s.width).unwrap_or(DEFAULT_DESKTOP_WINDOW_WIDTH),
      height: prev.as_ref().map(|s| s.height).unwrap_or(DEFAULT_DESKTOP_WINDOW_HEIGHT),
      maximized: true,
    }
  } else {
    let Ok(size) = win.inner_size() else {
      return;
    };
    let scale = win.scale_factor().unwrap_or(1.0).max(0.5);
    let w = (size.width as f64) / scale;
    let h = (size.height as f64) / scale;
    if !w.is_finite() || !h.is_finite() || w < 760.0 || h < 520.0 {
      return;
    }
    DesktopWindowState {
      width: w.round(),
      height: h.round(),
      maximized: false,
    }
  };
  if let Some(parent) = path.parent() {
    let _ = std::fs::create_dir_all(parent);
  }
  if let Ok(raw) = serde_json::to_string(&state) {
    let _ = std::fs::write(path, raw);
  }
}

fn cleanup_stale_dropped_attachments(app_data_dir: std::path::PathBuf) {
  let dir = app_data_dir.join("dropped_attachments");
  let Ok(entries) = std::fs::read_dir(&dir) else {
    return;
  };
  let now = std::time::SystemTime::now();
  let max_age = std::time::Duration::from_secs(24 * 3600);
  for entry in entries.flatten() {
    let Ok(meta) = entry.metadata() else {
      continue;
    };
    if !meta.is_file() {
      continue;
    }
    let Ok(modified) = meta.modified() else {
      continue;
    };
    if now
      .duration_since(modified)
      .is_ok_and(|age| age > max_age)
    {
      let _ = std::fs::remove_file(entry.path());
    }
  }
}

#[tauri::command]
async fn stage_dropped_attachment_chunk(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  upload_id: String,
  file_name: String,
  mime_type: String,
  chunk_base64: String,
  append: bool,
  is_last: bool,
) -> Result<Option<PickedLocalAttachment>, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以暂存附件".to_string());
  }
  if upload_id.is_empty()
    || upload_id.len() > 64
    || !upload_id
      .chars()
      .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
  {
    return Err("无效的上传标识".to_string());
  }
  let safe_name = std::path::Path::new(file_name.trim())
    .file_name()
    .and_then(|n| n.to_str())
    .filter(|s| !s.is_empty() && *s != "." && *s != "..")
    .unwrap_or("video.bin")
    .to_string();
  // Batas chunk sebelum decode: chunk sah <=2 MiB (base64 ~2,8 juta char).
  if chunk_base64.len() > 2_900_000 {
    return Err("Chunk lampiran melebihi batas 2 MB".to_string());
  }
  let dir = app
    .path()
    .app_data_dir()
    .map_err(|e| format!("获取应用数据目录失败: {e}"))?
    .join("dropped_attachments");
  std::fs::create_dir_all(&dir).map_err(|e| format!("创建附件暂存目录失败: {e}"))?;
  // Kuota agregat folder staging 600 MiB (termasuk berkas ini).
  let staged_total: u64 = std::fs::read_dir(&dir)
    .map(|rd| {
      rd.flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
    })
    .unwrap_or(0);
  if staged_total > 600 * 1024 * 1024 {
    return Err("Kuota staging lampiran penuh (600 MB)".to_string());
  }
  let target_path = dir.join(format!("{upload_id}_{safe_name}"));
  use base64::Engine as _;
  let bytes = base64::engine::general_purpose::STANDARD
    .decode(chunk_base64.trim())
    .map_err(|e| format!("解码附件分片失败: {e}"))?;
  if bytes.len() > 2 * 1024 * 1024 {
    return Err("Chunk lampiran melebihi batas 2 MB".to_string());
  }
  use std::io::Write;
  let mut file = if append {
    std::fs::OpenOptions::new()
      .create(true)
      .append(true)
      .open(&target_path)
      .map_err(|e| format!("打开暂存附件失败: {e}"))?
  } else {
    std::fs::File::create(&target_path).map_err(|e| format!("创建暂存附件失败: {e}"))?
  };
  let cur_len = file
    .metadata()
    .map_err(|e| format!("读取暂存附件大小失败: {e}"))?
    .len();
  const MAX_STAGED_BYTES: u64 = 500 * 1024 * 1024;
  if cur_len.saturating_add(bytes.len() as u64) > MAX_STAGED_BYTES {
    let _ = std::fs::remove_file(&target_path);
    return Err("拖入文件超过 500MB 上限".to_string());
  }
  file
    .write_all(&bytes)
    .map_err(|e| format!("写入暂存附件失败: {e}"))?;
  let total_size = cur_len.saturating_add(bytes.len() as u64);
  if !is_last {
    return Ok(None);
  }
  let resolved_mime = if mime_type.trim().is_empty() {
    "application/octet-stream".to_string()
  } else {
    mime_type.trim().to_ascii_lowercase()
  };
  // Magic bytes: mime yang mengklaim tipe dikenal harus cocok isinya.
  {
    use std::io::Read as _;
    let mut head = [0u8; 16];
    let n = std::fs::File::open(&target_path)
      .and_then(|mut f| f.read(&mut head))
      .unwrap_or(0);
    let head = &head[..n];
    let magic_ok = match resolved_mime.as_str() {
      "image/png" => head.starts_with(&[0x89, b'P', b'N', b'G']),
      "image/jpeg" => head.starts_with(&[0xFF, 0xD8, 0xFF]),
      "image/gif" => head.starts_with(b"GIF8"),
      "image/webp" => head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP",
      "application/pdf" => head.starts_with(b"%PDF-"),
      "application/zip"
      | "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
      | "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
      | "application/vnd.openxmlformats-officedocument.presentationml.presentation" => {
        head.starts_with(b"PK\x03\x04")
      }
      "video/mp4" => head.len() >= 8 && &head[4..8] == b"ftyp",
      _ => true,
    };
    if !magic_ok {
      let _ = std::fs::remove_file(&target_path);
      return Err("Isi berkas tidak cocok dengan tipe yang dinyatakan".to_string());
    }
  }
  Ok(Some(PickedLocalAttachment {
    name: safe_name,
    mime_type: resolved_mime,
    size: total_size,
    is_binary: true,
    text_content: None,
    data_base64: None,
    preview_data_url: None,
    local_path: Some(target_path.to_string_lossy().to_string()),
  }))
}

#[tauri::command]
async fn sync_group_message_reply(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
  msg_id: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以同步群聊回复".to_string());
  }
  mgr.sync_group_message_reply(&app, group_id, msg_id).await
}

#[tauri::command]
async fn clear_group_messages(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以清空群聊记录".to_string());
  }
  mgr.clear_group_messages(group_id).await
}

#[tauri::command]
async fn start_group_new_topic(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
  keep_shared_context: bool,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以开启新话题".to_string());
  }
  mgr.start_group_new_topic(group_id, keep_shared_context).await
}

#[tauri::command]
async fn update_group_knowledge(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
  shared_context: String,
  shared_skills: Vec<GroupSharedSkill>,
  member_roles: Vec<GroupMemberRole>,
  muse_session_mode: Option<String>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以保存群聊知识配置".to_string());
  }
  let snap = mgr
    .update_group_knowledge(
      group_id.clone(),
      shared_context,
      shared_skills,
      member_roles,
      muse_session_mode,
    )
    .await?;
  Ok(snap)
}

#[tauri::command]
async fn append_group_shared_context(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
  snippet: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以沉淀群聊上下文".to_string());
  }
  let snap = mgr
    .append_group_shared_context(group_id.clone(), snippet)
    .await?;
  Ok(snap)
}








#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn update_group_workflow(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
  workflow_mode: GroupWorkflowMode,
  max_relay_hops: u8,
  commander: Option<AccountKey>,
  cross_member_context: Option<bool>,
  allow_relay_return: Option<bool>,
  max_revisits_per_member: Option<u8>,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以修改协作模式".to_string());
  }
  mgr
    .update_group_workflow(
      group_id,
      workflow_mode,
      max_relay_hops,
      commander,
      cross_member_context,
      allow_relay_return,
      max_revisits_per_member,
    )
    .await
}

#[tauri::command]
async fn stop_group_relay(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以停止群聊接力".to_string());
  }
  mgr.stop_group_relay(&app, group_id).await
}

#[tauri::command]
async fn reset_group_thread_binding(
  mgr: State<'_, Arc<SessionManager>>,
  webview: tauri::Webview,
  group_id: String,
  member: AccountKey,
) -> Result<ManagerSnapshot, String> {
  mgr.ensure_unlocked()?;
  if webview.label() != "manager" {
    return Err("仅账号管理页可以重置成员绑定会话".to_string());
  }
  mgr.reset_group_thread_binding(group_id, member).await
}





#[tauri::command]
async fn open_external_url(
  app: AppHandle,
  mgr: State<'_, Arc<SessionManager>>,
  url: String,
) -> Result<(), String> {
  mgr.ensure_unlocked()?;
  let clean = url.trim();
  if !clean.starts_with("https://") {
    return Err("MH-UMUM-01".to_string());
  }
  #[cfg(desktop)]
  {
    platform::open_external_browser(clean)
  }
  #[cfg(mobile)]
  {
    crate::platform::mobile::open_external_url(&app, clean).await
  }
  #[cfg(not(any(desktop, mobile)))]
  {
    Err("当前平台不支持打开外部链接".to_string())
  }
}





#[tauri::command]
async fn window_control(
  app: AppHandle,
  webview: tauri::Webview,
  action: String,
) -> Result<(), String> {
  // Drag/minimize/close jendela tetap boleh saat terkunci (kontrol
  // jendela OS, bukan data); label manager tetap wajib.
  if webview.label() != "manager" {
    return Err("仅账号管理页可以控制主窗口".to_string());
  }
  #[cfg(desktop)]
  {
    let Some(win) = app.get_window("main") else {
      return Ok(());
    };
    match action.as_str() {
      "start_dragging" => {
        win.start_dragging().map_err(|e| format!("窗口拖拽失败: {e}"))?;
      }
      "minimize" => {
        win.minimize().map_err(|e| format!("最小化失败: {e}"))?;
      }
      "maximize" => {
        win.maximize().map_err(|e| format!("最大化失败: {e}"))?;
      }
      "unmaximize" => {
        win.unmaximize().map_err(|e| format!("还原窗口失败: {e}"))?;
      }
      "toggle_maximize" => {
        let max = win.is_maximized().unwrap_or(false);
        if max {
          win.unmaximize().map_err(|e| format!("还原窗口失败: {e}"))?;
        } else {
          win.maximize().map_err(|e| format!("最大化失败: {e}"))?;
        }
      }
      "close" => {
        win.close().map_err(|e| format!("关闭窗口失败: {e}"))?;
      }
      _ => {}
    }
  }
  #[cfg(not(desktop))]
  let _ = (app, action);
  Ok(())
}

#[cfg(desktop)]
fn resolve_default_app_data_dir() -> Option<std::path::PathBuf> {
  #[cfg(target_os = "macos")]
  {
    return std::env::var_os("HOME").map(|home| {
      std::path::PathBuf::from(home)
        .join("Library")
        .join("Application Support")
        .join("com.clazepl.musehub")
    });
  }
  #[cfg(windows)]
  {
    return std::env::var_os("APPDATA")
      .map(|dir| std::path::PathBuf::from(dir).join("com.clazepl.musehub"));
  }
  #[cfg(all(not(target_os = "macos"), not(windows)))]
  {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
    }
    std::env::var_os("HOME").map(|home| {
      std::path::PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("com.clazepl.musehub")
    })
  }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  // Panic hook aman: hanya lokasi panic ke stderr/logcat, tanpa payload
  // (payload bisa memuat data sensitif). Membantu diagnosa crash startup.
  std::panic::set_hook(Box::new(|info| {
    let location = info
      .location()
      .map(|l| format!("{}:{}", l.file(), l.line()))
      .unwrap_or_else(|| "unknown".to_string());
    eprintln!("muse-hub panic at {location}");
  }));
  let _ = crate::platform::default_rustls_crypto_provider().install_default();

  let _tokio_runtime = tokio::runtime::Builder::new_multi_thread()
    .enable_all()
    .thread_stack_size(8 * 1024 * 1024)
    .build()
    .ok()
    .inspect(|rt| {
      tauri::async_runtime::set(rt.handle().clone());
    });

  let builder = tauri::Builder::default();


  #[cfg(desktop)]
  let builder = builder.register_uri_scheme_protocol("musespace", |_ctx, req| {
    let raw_path = req.uri().path();
    let token = raw_path.strip_prefix("/preview/").unwrap_or("").trim();
    if let Some(html) = protocol_muse::lookup_muse_space_preview_html(token) {
      tauri::http::Response::builder()
        .status(200)
        .header("Content-Type", "text/html; charset=utf-8")
        .header("Cache-Control", "no-store")
        .header(
          "Content-Security-Policy",
          "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' https: data: blob:; style-src 'unsafe-inline' https: data: blob:; img-src https: data: blob:; font-src https: data: blob:; media-src https: data: blob:; connect-src https: data: blob:; frame-src 'none'; form-action 'none'; base-uri 'none';",
        )
        .body(html.into_bytes())
        .unwrap_or_else(|_| {
          tauri::http::Response::builder()
            .status(500)
            .body(b"preview response error".to_vec())
            .expect("static response")
        })
    } else {
      tauri::http::Response::builder()
        .status(404)
        .header("Content-Type", "text/plain; charset=utf-8")
        .body(b"Muse Space preview not found".to_vec())
        .expect("static 404 response")
    }
  });

  #[cfg(desktop)]
  let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
    if let Some(win) = app.get_window("main") {
      let _ = win.unminimize();
      let _ = win.show();
      let _ = win.set_focus();
    }
  }));

  let builder = builder.plugin(tauri_plugin_notification::init());

  #[cfg(desktop)]
  let builder = builder
    .plugin(tauri_plugin_global_shortcut::Builder::new().build())
    .plugin(tauri_plugin_dialog::init());

  #[cfg(mobile)]
  let builder = builder.plugin(platform::mobile::init());


  builder
    .setup(|app| {
      let app_data_dir = app.path().app_data_dir()?;
      let cleanup_dir = app_data_dir.clone();
      #[cfg(desktop)]
      let win_state_path = desktop_window_state_path(&app_data_dir);
      std::thread::spawn(move || cleanup_stale_dropped_attachments(cleanup_dir));
      // Tahap 3: kunci data dari Android Keystore (dibungkus di Kotlin);
      // platform lain memakai file kunci izin ketat di folder data.
      #[cfg(target_os = "android")]
      let data_key = platform::mobile::get_data_key(app.handle())
        .and_then(|encoded| secure::decode_data_key(&encoded))
        .map_err(|_| tauri::Error::Setup(Box::<dyn std::error::Error>::from("MH-KEY-01").into()))?;
      #[cfg(not(target_os = "android"))]
      let data_key = secure::load_or_create_key_file(&app_data_dir)
        .map_err(|_| tauri::Error::Setup(Box::<dyn std::error::Error>::from("MH-KEY-01").into()))?;
      app.manage(tahap3::Tahap3State::new(app_data_dir.clone(), data_key));
      let session_mgr = Arc::new(SessionManager::new(app_data_dir, data_key));
      session_mgr.set_app_handle(app.handle().clone());
      app.manage(Arc::clone(&session_mgr));

      #[cfg(desktop)]
      {
        use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
        use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

        let (toggle_label, quit_label, tooltip_label) = if session_mgr.is_ui_english() {
          ("Tampilkan / Sembunyikan", "Keluar Muse Hub", "Muse Hub")
        } else {
          ("Tampilkan / Sembunyikan", "Keluar Muse Hub", "Muse Hub")
        };
        let toggle_item = MenuItem::with_id(app, "tray_toggle", toggle_label, true, None::<&str>)?;
        let sep_item = PredefinedMenuItem::separator(app)?;
        let quit_item = MenuItem::with_id(app, "tray_quit", quit_label, true, None::<&str>)?;
        let tray_menu = Menu::with_items(app, &[&toggle_item, &sep_item, &quit_item])?;
        let tray_icon = match app.default_window_icon().cloned() {
          Some(icon) => icon,
          None => tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?,
        };
        let win_state_path_tray = win_state_path.clone();
        let _tray = TrayIconBuilder::with_id("main-tray")
          .icon(tray_icon)
          .menu(&tray_menu)
          .tooltip(tooltip_label)
          .show_menu_on_left_click(false)
          .on_menu_event(move |app_handle, event| match event.id().as_ref() {
            "tray_toggle" => SessionManager::toggle_main_window(app_handle),
            "tray_quit" => {
              if let Some(win) = app_handle.get_window("main") {
                save_desktop_window_state(&win, &win_state_path_tray);
              }
              QUIT_REQUESTED.store(true, Ordering::SeqCst);
              app_handle.exit(0);
            }
            _ => {}
          })
          .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
              button: MouseButton::Left,
              button_state: MouseButtonState::Up,
              ..
            } = event
            {
              SessionManager::toggle_main_window(tray.app_handle());
            }
          })
          .build(app)?;
        app.manage(TrayItems {
          toggle: toggle_item,
          quit: quit_item,
        });
        #[cfg(target_os = "macos")]
        platform::disable_macos_app_nap();
        SessionManager::register_desktop_stop_shortcut(app.handle());

        let saved_win_state = load_desktop_window_state(&win_state_path);
        let init_win_w = saved_win_state
          .as_ref()
          .map(|s| s.width)
          .unwrap_or(DEFAULT_DESKTOP_WINDOW_WIDTH);
        let init_win_h = saved_win_state
          .as_ref()
          .map(|s| s.height)
          .unwrap_or(DEFAULT_DESKTOP_WINDOW_HEIGHT);
        let restore_maximized = saved_win_state.as_ref().is_some_and(|s| s.maximized);

        let main_window_builder = tauri::window::WindowBuilder::new(app, "main")
          .title(APP_TITLE)
          .inner_size(init_win_w, init_win_h)
          .min_inner_size(760.0, 520.0);
        #[cfg(target_os = "macos")]
        let main_window_builder = main_window_builder
          .title_bar_style(tauri::TitleBarStyle::Overlay)
          .hidden_title(true);
        // Custom titlebar frontend: tanpa dekorasi OS di Windows+Linux
        // (macOS tetap overlay traffic-lights di atas). Resize tepi
        // lewat start-resize-dragging frontend; shadow Windows memberi
        // border/resize hit-test pada jendela undecorated.
        #[cfg(any(windows, target_os = "linux"))]
        let main_window_builder = main_window_builder.decorations(false).resizable(true);
        #[cfg(windows)]
        let main_window_builder = main_window_builder.shadow(true);
        let main_window = main_window_builder.build()?;
        if let Some(monitor) = main_window
          .current_monitor()
          .ok()
          .flatten()
          .or_else(|| main_window.primary_monitor().ok().flatten())
        {
          let scale = monitor.scale_factor().max(0.5);
          let wa = monitor.work_area();
          let wa_w = (wa.size.width as f64) / scale;
          let wa_h = (wa.size.height as f64) / scale;
          if wa_w > 100.0 && wa_h > 100.0 {
            let cur_w = main_window
              .inner_size()
              .ok()
              .map(|s| (s.width as f64) / scale)
              .unwrap_or(init_win_w);
            let cur_h = main_window
              .inner_size()
              .ok()
              .map(|s| (s.height as f64) / scale)
              .unwrap_or(init_win_h);
            let max_w = (wa_w - 16.0).max(wa_w.min(760.0)).min(wa_w);
            let max_h = (wa_h - 16.0).max(wa_h.min(520.0)).min(wa_h);
            let target_w = cur_w.min(max_w).max(1.0);
            let target_h = cur_h.min(max_h).max(1.0);
            let shrunk = target_w + 1.0 < cur_w || target_h + 1.0 < cur_h;
            if shrunk {
              let _ = main_window.set_size(tauri::LogicalSize::new(target_w, target_h));
            }
            let target_phys_w = (target_w * scale).round() as i32;
            let target_phys_h = (target_h * scale).round() as i32;
            let pos_x = wa.position.x + ((wa.size.width as i32 - target_phys_w) / 2).max(0);
            let pos_y = wa.position.y + ((wa.size.height as i32 - target_phys_h) / 2).max(0);
            if shrunk || cfg!(windows) {
              let _ = main_window.set_position(tauri::PhysicalPosition::new(pos_x, pos_y));
            }
          }
        }
        let initial_zoom = session_mgr.ui_zoom_factor();
        #[cfg(target_os = "macos")]
        platform::position_macos_traffic_lights(
          &main_window,
          28.0 * initial_zoom,
          39.0 * initial_zoom,
        );

        #[cfg(windows)]
        let win_wv_base_dir = app
          .path()
          .app_local_data_dir()
          .or_else(|_| app.path().app_data_dir())?;
        #[cfg(windows)]
        let win_use_sw = platform::windows_manager_should_use_sw_render(&win_wv_base_dir);
        #[cfg(windows)]
        let win_sw_flag_path = platform::windows_manager_sw_flag_path(&win_wv_base_dir);

        let build_manager_wv = |#[allow(unused_variables)] sw_mode: bool| {
          let builder =
            tauri::webview::WebviewBuilder::new("manager", tauri::WebviewUrl::App("index.html".into()))
              .disable_drag_drop_handler()
              .on_navigation(|url| {
                url.as_str() == "about:blank"
                  || url.as_str() == "about:srcdoc"
                  || url.scheme() == "tauri"
                  || url.scheme() == "musespace"
                  || url.domain() == Some("tauri.localhost")
                  || url.domain() == Some("musespace.localhost")
                  || (cfg!(dev) && url.host_str() == Some("localhost"))
              });
          #[cfg(windows)]
          let builder = {
            let args = platform::windows_manager_webview_args(sw_mode);
            if sw_mode {
              let wv_dir = win_wv_base_dir.join("manager-webview2-safe");
              let _ = std::fs::create_dir_all(&wv_dir);
              builder
                .data_directory(wv_dir)
                .additional_browser_args(&args)
                .initialization_script("window.__musehubForcePerfMode = true;")
            } else {
              builder.additional_browser_args(&args)
            }
          };
          builder
        };

        #[cfg(windows)]
        let init_child_size: tauri::Size = main_window
          .inner_size()
          .ok()
          .filter(|s| s.width > 0 && s.height > 0)
          .map(Into::into)
          .unwrap_or_else(|| tauri::LogicalSize::new(1240.0, 800.0).into());

        #[cfg(windows)]
        let (win_in_sw, _manager_wv) = match main_window.add_child(
          build_manager_wv(win_use_sw),
          tauri::PhysicalPosition::new(0, 0),
          init_child_size,
        ) {
          Ok(wv) => (win_use_sw, wv),
          Err(_) if !win_use_sw => {
            if let Some(parent) = win_sw_flag_path.parent() {
              let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&win_sw_flag_path, b"1");
            (
              true,
              main_window.add_child(
                build_manager_wv(true),
                tauri::PhysicalPosition::new(0, 0),
                init_child_size,
              )?,
            )
          }
          Err(err) => return Err(err.into()),
        };
        #[cfg(not(windows))]
        let _manager_wv = main_window.add_child(
          build_manager_wv(false),
          tauri::LogicalPosition::new(0.0, 0.0),
          main_window
            .inner_size()
            .ok()
            .filter(|s| s.width > 0 && s.height > 0)
            .map(|s| {
              let sc = main_window.scale_factor().unwrap_or(1.0).max(0.5);
              tauri::LogicalSize::new((s.width as f64) / sc, (s.height as f64) / sc)
            })
            .unwrap_or_else(|| tauri::LogicalSize::new(1240.0, 800.0)),
        )?;
        #[cfg(windows)]
        {
          let sw_recreate_started = Arc::new(AtomicBool::new(win_in_sw));
          let trigger_sw_recreate: Arc<dyn Fn() + Send + Sync> = {
            let app_rec = app.handle().clone();
            let mgr_rec = Arc::clone(&session_mgr);
            let wv_base_rec = win_wv_base_dir.clone();
            let sw_flag_rec = win_sw_flag_path.clone();
            let gate_rec = Arc::clone(&sw_recreate_started);
            Arc::new(move || {
              if gate_rec.swap(true, Ordering::SeqCst) {
                return;
              }
              let app_inner = app_rec.clone();
              let mgr_inner = Arc::clone(&mgr_rec);
              let wv_base_inner = wv_base_rec.clone();
              let sw_flag_inner = sw_flag_rec.clone();
              tauri::async_runtime::spawn(async move {
                if let Some(parent) = sw_flag_inner.parent() {
                  let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&sw_flag_inner, b"1");
                if let Some(old_wv) = app_inner.get_webview("manager") {
                  let _ = old_wv.close();
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                let Some(win) = app_inner.get_window("main") else {
                  return;
                };
                let size: tauri::Size = win
                  .inner_size()
                  .ok()
                  .filter(|s| s.width > 0 && s.height > 0)
                  .map(Into::into)
                  .unwrap_or_else(|| tauri::LogicalSize::new(1240.0, 800.0).into());
                let safe_dir = wv_base_inner.join("manager-webview2-safe");
                let _ = std::fs::create_dir_all(&safe_dir);
                let safe_args = platform::windows_manager_webview_args(true);
                let safe_builder =
                  tauri::webview::WebviewBuilder::new("manager", tauri::WebviewUrl::App("index.html".into()))
                    .disable_drag_drop_handler()
                    .data_directory(safe_dir)
                    .additional_browser_args(&safe_args)
                    .initialization_script("window.__musehubForcePerfMode = true;")
                    .on_navigation(|url| {
                      url.as_str() == "about:blank"
                        || url.as_str() == "about:srcdoc"
                        || url.scheme() == "tauri"
                        || url.scheme() == "musespace"
                        || url.domain() == Some("tauri.localhost")
                        || url.domain() == Some("musespace.localhost")
                        || (cfg!(dev) && url.host_str() == Some("localhost"))
                    });
                if let Ok(new_wv) = win.add_child(
                  safe_builder,
                  tauri::PhysicalPosition::new(0, 0),
                  size,
                ) {
                  platform::configure_windows_manager_webview_background(&new_wv);
                  platform::lock_windows_manager_webview_zoom(&new_wv, mgr_inner.ui_zoom_factor());
                  platform::attach_windows_manager_recovery(&new_wv, sw_flag_inner, None);
                  mgr_inner.recompute_desktop_bounds(&app_inner).await;
                }
              });
            })
          };

          platform::configure_windows_manager_webview_background(&_manager_wv);
          platform::lock_windows_manager_webview_zoom(&_manager_wv, initial_zoom);
          platform::attach_windows_manager_recovery(
            &_manager_wv,
            win_sw_flag_path.clone(),
            if win_in_sw {
              None
            } else {
              Some(Arc::clone(&trigger_sw_recreate))
            },
          );
          let app_wd = app.handle().clone();
          let mgr_wd = Arc::clone(&session_mgr);
          let trigger_wd = Arc::clone(&trigger_sw_recreate);
          tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(12)).await;
            if MANAGER_UI_MOUNTED.load(Ordering::SeqCst) {
              return;
            }
            mgr_wd.recompute_desktop_bounds(&app_wd).await;
            if let Some(wv) = app_wd.get_webview("manager") {
              platform::force_show_and_reload_windows_webview(&wv);
            }
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            if MANAGER_UI_MOUNTED.load(Ordering::SeqCst) {
              return;
            }
            if let Some(win) = app_wd.get_window("main") {
              if win.is_minimized().unwrap_or(false) || !win.is_visible().unwrap_or(true) {
                return;
              }
            }
            trigger_wd();
          });
        }
        #[cfg(not(windows))]
        let _ = _manager_wv.set_zoom(initial_zoom);

        platform::focus_desktop_webview(&_manager_wv);

        if restore_maximized {
          let _ = main_window.maximize();
        }

        let app_for_resize = app.handle().clone();
        let mgr_for_resize = Arc::clone(&session_mgr);
        let resize_seq = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let save_win_seq = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let win_state_path_evt = win_state_path.clone();
        main_window.on_window_event(move |event| match event {
          tauri::WindowEvent::Resized(_)
          | tauri::WindowEvent::ScaleFactorChanged { .. } => {
            #[cfg(target_os = "macos")]
            if let Some(win) = app_for_resize.get_window("main") {
              let z = mgr_for_resize.ui_zoom_factor();
              platform::position_macos_traffic_lights(&win, 28.0 * z, 39.0 * z);
            }
            let seq = resize_seq.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
            let seq_ref = Arc::clone(&resize_seq);
            let app_inner = app_for_resize.clone();
            let mgr_inner = Arc::clone(&mgr_for_resize);
            tauri::async_runtime::spawn(async move {
              tokio::time::sleep(std::time::Duration::from_millis(16)).await;
              if seq_ref.load(Ordering::SeqCst) == seq {
                mgr_inner.recompute_desktop_bounds(&app_inner).await;
              }
            });
            let save_seq = save_win_seq.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
            let save_seq_ref = Arc::clone(&save_win_seq);
            let app_save = app_for_resize.clone();
            let path_save = win_state_path_evt.clone();
            tauri::async_runtime::spawn(async move {
              tokio::time::sleep(std::time::Duration::from_millis(400)).await;
              if save_seq_ref.load(Ordering::SeqCst) == save_seq {
                if let Some(win) = app_save.get_window("main") {
                  save_desktop_window_state(&win, &path_save);
                }
              }
            });
          }
          tauri::WindowEvent::Focused(focused) => {
            mgr_for_resize.set_main_window_focused(*focused);
            #[cfg(target_os = "macos")]
            if let Some(win) = app_for_resize.get_window("main") {
              let z = mgr_for_resize.ui_zoom_factor();
              platform::position_macos_traffic_lights(&win, 28.0 * z, 39.0 * z);
            }
            if *focused {
              let app_inner = app_for_resize.clone();
              let mgr_inner = Arc::clone(&mgr_for_resize);
              tauri::async_runtime::spawn(async move {
                mgr_inner.recompute_desktop_bounds(&app_inner).await;
              });
            }
          }
          tauri::WindowEvent::CloseRequested { api, .. } => {
            if let Some(win) = app_for_resize.get_window("main") {
              save_desktop_window_state(&win, &win_state_path_evt);
            }
            if !QUIT_REQUESTED.load(Ordering::SeqCst) && mgr_for_resize.minimize_to_tray_enabled() {
              api.prevent_close();
              mgr_for_resize.set_main_window_focused(false);
              if let Some(win) = app_for_resize.get_window("main") {
                let _ = win.hide();
              }
            }
          }
          _ => {}
        });
      }

      #[cfg(mobile)]
      {
        let _ = APP_TITLE;
        let mobile_wv = tauri::WebviewWindowBuilder::new(
          app,
          "manager",
          tauri::WebviewUrl::App("index.html".into()),
        )
        .build()?;
        #[cfg(target_os = "ios")]
        let _ = mobile_wv.set_zoom(session_mgr.ui_zoom_factor());
        let app_for_mobile = app.handle().clone();
        let mgr_for_mobile = Arc::clone(&session_mgr);
        mobile_wv.on_window_event(move |event| {
          if let tauri::WindowEvent::Focused(true) = event {
          }
        });
      }

      {
        use tauri::Emitter;
        use tauri_plugin_notification::NotificationExt;
        let app_notif = app.handle().clone();
        let mgr_notif = Arc::clone(&session_mgr);
        let _ = app.notification().on_action(move |performed| {
          if performed.action_id() == "dismiss" {
            return;
          }
          #[cfg(desktop)]
          if let Some(win) = app_notif.get_window("main") {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
          }
          if let Some(notif_id) = performed.notification().map(|n| n.id()) {
            if let Some(target) = mgr_notif.take_notification_target(notif_id) {
              let _ = app_notif.emit("notification-open-target", &target);
            }
          }
        });
      }

      let app_for_boot = app.handle().clone();
      let mgr_for_boot = Arc::clone(&session_mgr);
      tauri::async_runtime::spawn(async move {
        // Boot: cermin setAppLocked sekali dengan nilai get_lock_state
        // (pin_set && locked) sebelum startup/account activity apa pun.
        mgr_for_boot.sync_app_locked_to_plugin(&app_for_boot).await;
        mgr_for_boot.run_startup_tasks(&app_for_boot).await;
      });

      Ok(())
    })
    .invoke_handler(tauri::generate_handler![
      get_manager_state,
      get_lock_state,
      set_app_pin,
      unlock_with_pin,
      unlock_with_biometric,
      lock_app,
      disable_app_lock,
      disable_app_lock_biometric,
      set_biometric_enabled,
      mark_manager_ui_painted,
      add_account,
      rename_account,
      update_account_profile,
      batch_set_account_group,
      rename_account_group,
      set_account_lightweight_chat,
      prewarm_account,
      batch_set_lightweight_chat,
      send_direct_message,
      resolve_direct_approval,
      clear_direct_chat,
      cancel_direct_message,
      retry_direct_message,
      export_chat_markdown,
      export_encrypted_backup,
      preview_encrypted_backup,
      restore_encrypted_backup,
      set_protocol_capture_enabled,
      export_protocol_capture,
      remove_account,
      batch_remove_accounts,
      reorder_accounts,
      reorder_group_chats,
      reveal_downloaded_file,
      pick_download_directory,
      read_clipboard_image,
      convert_heic_to_jpeg,
      pick_local_attachment_files,
      switch_account,
      hide_login_view,
      set_modal_active,
      focus_manager_webview,
      open_muse_network_url,
      set_ui_zoom,
      set_desktop_drawer_open,
      set_desktop_resizing,
      set_desktop_left_pane_width,
      set_app_theme,
      set_app_language,
      resolve_uuid_conflict,
      dismiss_notice,
      trigger_quota_sync,
      reload_account,
      clear_account_data,
      set_user_avatar,
      clear_account_video_cooldown,
      update_app_settings,
      test_reply_notification,
      switch_direct_chat_topic,
      delete_direct_chat_topic,
      save_prompt_template,
      delete_prompt_template,
      select_group_chat,
      create_group_chat,
      update_group_chat,
      delete_group_chat,
      send_group_message,
      retry_group_message,
      resolve_group_approval,
      load_chat_history,
      load_cached_media,
      save_cached_media_to_downloads,
      save_media_url_to_downloads,
      stage_dropped_attachment_chunk,
      sync_group_message_reply,
      clear_group_messages,
      start_group_new_topic,
      update_group_knowledge,
      append_group_shared_context,
      update_group_workflow,
      stop_group_relay,
      reset_group_thread_binding,
      open_external_url,
      window_control,
      tahap3::computer_use_status,
      tahap3::computer_use_set_enabled,
      tahap3::computer_use_request,
      tahap3::computer_use_resolve,
      tahap3::computer_use_kill,
      tahap3::extension_bridge_status,
      tahap3::extension_bridge_set_enabled,
      tahap3::extension_bridge_rotate_token,
      tahap3::remote_access_status,
      tahap3::remote_access_set_enabled,
      tahap3::remote_pairing_create_code,
      tahap3::remote_pairing_join,
      tahap3::remote_requests_list,
      tahap3::remote_request_resolve,
      tahap3::remote_session_revoke,
      tahap3::backup_auto_status,
      tahap3::backup_auto_set,
      tahap3::catatan_list,
      tahap3::catatan_simpan,
      tahap3::catatan_hapus,
    ])
    .build(tauri::generate_context!())
    .expect("error while building tauri application")
    .run(|app_handle, event| {
      if matches!(event, tauri::RunEvent::Exit) {
        #[cfg(desktop)]
        if let Some(mgr) = app_handle.try_state::<Arc<SessionManager>>() {
          mgr.shutdown_local_services();
        }
      }
      #[cfg(target_os = "macos")]
      if let tauri::RunEvent::Reopen {
        has_visible_windows: false,
        ..
      } = event
      {
        if let Some(win) = app_handle.get_window("main") {
          let _ = win.unminimize();
          let _ = win.show();
          let _ = win.set_focus();
        }
      }
      #[cfg(mobile)]
      if let tauri::RunEvent::Resumed = event {
        if let Some(mgr) = app_handle.try_state::<Arc<SessionManager>>() {
        }
      }
      #[cfg(all(not(target_os = "macos"), not(mobile)))]
      let _ = app_handle;
    });
}
