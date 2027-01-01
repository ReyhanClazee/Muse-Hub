use super::*;

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct DeferredWindowsCookieImport {
  pub clear_hosts: Vec<String>,
  pub specs: Vec<platform::ImportedCookieSpec>,
  pub saved_at_ms: u64,
}

pub(super) const DEFERRED_WINDOWS_COOKIES_FILE: &str = ".deferred-sync-cookies.json";

impl SessionManager {


  pub async fn add_account(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_alias: &str,
    raw_timezone: Option<&str>,
    raw_group_name: Option<&str>,
  ) -> Result<ManagerSnapshot, String> {
    let (snap_opt, _, _, _) = self
      .add_account_core(app, raw_provider, raw_alias, raw_timezone, raw_group_name, true)
      .await?;
    Ok(snap_opt.unwrap_or(self.get_snapshot().await))
  }

  #[allow(dead_code)]
  pub(crate) async fn add_account_inner(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_alias: &str,
    raw_timezone: Option<&str>,
    switch_and_sync: bool,
  ) -> Result<(Option<ManagerSnapshot>, AccountKey, String, bool), String> {
    self
      .add_account_core(app, raw_provider, raw_alias, raw_timezone, None, switch_and_sync)
      .await
  }

  async fn add_account_core(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_alias: &str,
    raw_timezone: Option<&str>,
    raw_group_name: Option<&str>,
    switch_and_sync: bool,
  ) -> Result<(Option<ManagerSnapshot>, AccountKey, String, bool), String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let spec = resolve_provider(&provider_id)
      .ok_or_else(|| "未找到对应的服务配置".to_string())?;
    if !spec.info.enabled {
      return Err(format!("{} 当前待接入，暂不支持添加内嵌账号", spec.info.name));
    }
    let trimmed = raw_alias.trim();
    let (alias, auto_alias) = if trimmed.is_empty() {
      ("待登录账号".to_string(), true)
    } else {
      (trimmed.to_string(), false)
    };
    let timezone = platform::parse_account_timezone(raw_timezone.unwrap_or_default())?;
    let group_name = raw_group_name.and_then(crate::storage::normalize_account_group_name);

    let created_key = {
      let mut locked = self.inner.lock().await;
      if !locked.conflicts.is_empty() {
        return Err("请先处理 UUID 归属冲突后再新增账号".to_string());
      }
      let uuid = loop {
        let candidate = Uuid::new_v4().hyphenated().to_string();
        let used_in_accounts = locked.store.accounts.iter().any(|a| a.uuid == candidate);
        let used_in_cleanup = locked.store.pending_cleanup.iter().any(|k| k.uuid == candidate);
        if !used_in_accounts && !used_in_cleanup {
          break candidate;
        }
      };
      let new_record = AccountRecord {
        provider_id: provider_id.clone(),
        uuid: uuid.clone(),
        alias,
        account_email: None,
        group_name,
        created_at_ms: now_ms(),
        auto_alias,
        timezone,
        avatar_url: None,
        role: None,
        avatar_color: None,
        profile_avatar_url: None,
        avatar_choice: None,
        background_url: None,
        quota_text: None,
        quota_percent: None,
        quota_detail: None,
        quota_synced_at_ms: None,
        auth_state: AuthState::LoggedOut,
        auth_updated_at_ms: 0,
        cookie_expires_at_ms: None,
        cookie_session_only: false,
        lightweight_chat: provider_id.is_muse(),
        video_quota_cooldown_until_ms: None,
        video_quota_cooldown_kind: None,
        video_quota_cooldown_reason: None,
        video_quota_streak: 0,
        video_completed_timestamps_ms: Vec::new(),
        video_observed_daily_cap: None,
      };
      locked.store.accounts.push(new_record);
      if let Err(err) = locked.persist_metadata() {
        locked.store.accounts.pop();
        return Err(err);
      }
      self.mark_store_dirty();
      locked.selected_provider_id = provider_id.clone();
      AccountKey { provider_id, uuid }
    };

    let resolved_alias = {
      let locked = self.inner.lock().await;
      locked
        .store
        .accounts
        .iter()
        .find(|a| a.provider_id == created_key.provider_id && a.uuid == created_key.uuid)
        .map(|a| a.alias.clone())
        .unwrap_or_else(|| "待登录账号".to_string())
    };
    if switch_and_sync {
      {
        let mut locked = self.inner.lock().await;
        locked.login_view_key = Some(created_key.clone());
      }
      let snap = self.switch_account_internal(app, created_key.clone(), false).await?;
      Ok((Some(snap), created_key, resolved_alias, false))
    } else {
      Ok((None, created_key, resolved_alias, false))
    }
  }

  #[allow(clippy::too_many_arguments)]
  pub async fn update_account_settings(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    raw_alias: &str,
    raw_timezone: Option<&str>,
    raw_group_name: Option<&str>,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let alias = raw_alias.trim();
    if alias.is_empty()
      && raw_timezone.is_none()
      && raw_group_name.is_none()
    {
      return Err("账号别名不能为空".to_string());
    }
    let timezone_update = raw_timezone.map(platform::parse_account_timezone).transpose()?;

    let mut locked = self.inner.lock().await;
    let spec = resolve_provider(&provider_id)
      .ok_or_else(|| "未找到对应的服务配置".to_string())?;
    let index = locked
      .store
      .accounts
      .iter()
      .position(|a| a.provider_id == provider_id && a.uuid == uuid)
      .ok_or_else(|| "未找到匹配的账号记录".to_string())?;
    let mut updated = locked.store.accounts[index].clone();
    if !alias.is_empty() {
      if updated.account_email.is_none() {
        updated.account_email = crate::storage::normalize_account_email(&updated.alias);
      }
      updated.alias = alias.to_string();
      updated.auto_alias = false;
    }
    if let Some(tz) = timezone_update {
      updated.timezone = tz;
    }
    if let Some(raw_group) = raw_group_name {
      updated.group_name = crate::storage::normalize_account_group_name(raw_group);
    }
    let timezone_changed = updated.timezone != locked.store.accounts[index].timezone;
    if updated == locked.store.accounts[index] {
      return Ok(Self::snapshot_from_locked(&locked));
    }
    let previous = std::mem::replace(&mut locked.store.accounts[index], updated);
    if let Err(err) = locked.persist_metadata() {
      locked.store.accounts[index] = previous;
      return Err(err);
    }

    #[cfg(desktop)]

    if let Some(slot) = &locked.active_slot {
      if slot.committed && slot.account_key.provider_id == provider_id && slot.account_key.uuid == uuid {
        let title = format!("{} · {}", spec.info.short_name, locked.store.accounts[index].alias);
        #[cfg(desktop)]
        if let Some(main_win) = app.get_window("main") {
          let _ = main_win.set_title(&title);
        }
        #[cfg(mobile)]
        {
          let _ = crate::platform::mobile::update_account_title(app, slot.switch_seq, &title).await;
        }
      }
    }

    let snap = Self::snapshot_from_locked(&locked);
    drop(locked);
    Ok(snap)
  }




  #[allow(clippy::too_many_arguments)]
  pub async fn update_account_profile(
    &self,
    raw_provider: &str,
    raw_uuid: &str,
    raw_alias: &str,
    raw_role: Option<String>,
    raw_avatar_color: Option<String>,
    raw_profile_avatar_url: Option<String>,
    raw_avatar_choice: Option<String>,
    raw_background_url: Option<String>,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let alias = raw_alias.trim();
    if alias.is_empty() {
      return Err("Alias tidak boleh kosong".to_string());
    }
    let role = raw_role
      .map(|v| v.trim().to_string())
      .filter(|v| !v.is_empty());
    if role.as_ref().is_some_and(|v| v.chars().count() > 60) {
      return Err("Role maksimal 60 karakter".to_string());
    }
    let avatar_color = raw_avatar_color
      .map(|v| v.trim().to_string())
      .filter(|v| !v.is_empty());
    if let Some(color) = &avatar_color {
      let valid = color.len() == 7
        && color.starts_with('#')
        && color[1..].bytes().all(|b| b.is_ascii_hexdigit());
      if !valid {
        return Err("Warna avatar harus format #RRGGBB".to_string());
      }
    }
    let clean_image = |raw: Option<String>, label: &str| -> Result<Option<String>, String> {
      let Some(value) = raw.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else {
        return Ok(None);
      };
      if !value.starts_with("data:image/") || value.chars().count() > 2_000_000 {
        return Err(format!("{label} harus gambar data:image/ maksimal 2000000 karakter"));
      }
      Ok(Some(value))
    };
    let profile_avatar_url = clean_image(raw_profile_avatar_url, "Avatar profil")?;
    let avatar_choice = raw_avatar_choice
      .map(|v| v.trim().to_string())
      .filter(|v| !v.is_empty());
    if let Some(choice) = &avatar_choice {
      const PILIHAN: [&str; 8] = ["muse", "unggah", "Kucing", "Anjing",
        "Jerapah", "Kelinci", "Panda", "Katak"];
      if !PILIHAN.contains(&choice.as_str()) {
        return Err("Pilihan avatar tidak dikenal".to_string());
      }
    }
    let background_url = clean_image(raw_background_url, "Background profil")?;

    let mut locked = self.inner.lock().await;
    let index = locked
      .store
      .accounts
      .iter()
      .position(|a| a.provider_id == provider_id && a.uuid == uuid)
      .ok_or_else(|| "未找到匹配的账号记录".to_string())?;
    let mut updated = locked.store.accounts[index].clone();
    if updated.account_email.is_none() {
      updated.account_email = crate::storage::normalize_account_email(&updated.alias);
    }
    updated.alias = alias.to_string();
    updated.auto_alias = false;
    updated.role = role;
    updated.avatar_color = avatar_color;
    updated.profile_avatar_url = profile_avatar_url;
    updated.avatar_choice = avatar_choice;
    updated.background_url = background_url;
    if updated == locked.store.accounts[index] {
      return Ok(Self::snapshot_from_locked(&locked));
    }
    let previous = std::mem::replace(&mut locked.store.accounts[index], updated);
    if let Err(err) = locked.persist_metadata() {
      locked.store.accounts[index] = previous;
      return Err(err);
    }
    Ok(Self::snapshot_from_locked(&locked))
  }

  pub(super) fn invalidate_windows_protocol_cookie_cache(&self, key: &AccountKey) {
    if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
      cache.remove(key);
    }
  }

  #[cfg(windows)]
  pub(super) async fn read_windows_webview_cookies(
    webview: tauri::Webview,
    url: Url,
  ) -> Result<(String, platform::CookieExpirySummary), String> {
    let host = url.host_str().unwrap_or("").trim().to_ascii_lowercase();
    let allowed_hosts = if host.is_empty() {
      Vec::new()
    } else {
      vec![host]
    };
    let specs = platform::read_windows_cookie_specs(&webview, allowed_hosts).await?;
    let current_ms = now_ms();
    let mut pairs = Vec::with_capacity(specs.len());
    let mut metas = Vec::with_capacity(specs.len());
    for spec in specs {
      let name = spec.name.trim();
      if name.is_empty() {
        continue;
      }
      let (session_only, expires_at_ms) = match spec.max_age_secs {
        None => (true, None),
        Some(secs) if secs > 0 => (false, Some(current_ms.saturating_add((secs as u64).saturating_mul(1000)))),
        Some(_) => continue,
      };
      metas.push(platform::CookieMeta {
        name: name.to_string(),
        http_only: spec.http_only,
        session_only,
        expires_at_ms,
      });
      pairs.push(format!("{name}={}", spec.value));
    }
    let header = pairs.join("; ");
    let summary = platform::summarize_cookie_expiry(&metas, current_ms);
    Ok((header, summary))
  }

  #[cfg(target_os = "linux")]
  pub(super) async fn read_windows_webview_cookies(
    webview: tauri::Webview,
    url: Url,
  ) -> Result<(String, platform::CookieExpirySummary), String> {
    let task = tauri::async_runtime::spawn_blocking(move || {
      let current_ms = now_ms();
      let cookies = webview
        .cookies_for_url(url)
        .map_err(|_| "读取账号 Cookie 失败".to_string())?;
      let mut pairs = Vec::with_capacity(cookies.len());
      let mut metas = Vec::with_capacity(cookies.len());
      for cookie in &cookies {
        let (session_only, expires_at_ms) = match cookie.expires_datetime() {
          None => (true, None),
          Some(dt) => match platform::unix_secs_i64_to_ms(dt.unix_timestamp()) {
            Some(exp) if exp > current_ms => (false, Some(exp)),
            _ => continue,
          },
        };
        let name = cookie.name().to_string();
        metas.push(platform::CookieMeta {
          name: name.clone(),
          http_only: cookie.http_only().unwrap_or(false),
          session_only,
          expires_at_ms,
        });
        pairs.push(format!("{}={}", cookie.name(), cookie.value()));
      }
      let header = pairs.join("; ");
      let summary = platform::summarize_cookie_expiry(&metas, current_ms);
      Ok((header, summary))
    });
    tokio::time::timeout(std::time::Duration::from_secs(12), task)
      .await
      .map_err(|_| "读取账号 Cookie 超时".to_string())?
      .map_err(|_| "读取账号 Cookie 中断".to_string())?
  }

  #[cfg(any(windows, target_os = "linux"))]
  pub(super) async fn resolve_or_create_windows_cookie_webview(
    &self,
    app: &AppHandle,
    key: &AccountKey,
    label_prefix: &str,
  ) -> Result<Option<(PathBuf, Uuid, tauri::Webview, Option<tokio::sync::OwnedSemaphorePermit>)>, String> {
    self
      .resolve_or_create_windows_cookie_webview_inner(app, key, label_prefix, true)
      .await
  }

  #[cfg(any(windows, target_os = "linux"))]
  async fn resolve_or_create_windows_cookie_webview_inner(
    &self,
    app: &AppHandle,
    key: &AccountKey,
    label_prefix: &str,
    allow_cold_spawn: bool,
  ) -> Result<Option<(PathBuf, Uuid, tauri::Webview, Option<tokio::sync::OwnedSemaphorePermit>)>, String> {
    let uuid = Uuid::parse_str(&key.uuid).map_err(|_| "账号资料标识无效".to_string())?;
    let (profile_dir, existing) = {
      let locked = self.inner.lock().await;
      let p_dir = locked.app_data_dir.join("profiles").join(&key.uuid);
      let existing_wv = locked
        .warm_pool
        .get(key)
        .and_then(|entry| app.get_webview(&entry.webview_label));
      if existing_wv.is_none() && allow_cold_spawn {
        locked
          .store
          .accounts
          .iter()
          .find(|account| account.provider_id == key.provider_id && account.uuid == key.uuid)
          .ok_or_else(|| "未找到可用的账号".to_string())?;
      }
      (p_dir, existing_wv)
    };

    if let Some(webview) = existing {
      return Ok(Some((profile_dir, uuid, webview, None)));
    }
    if !allow_cold_spawn || !profile_dir.is_dir() {
      return Ok(None);
    }

    let permit = Arc::clone(&self.windows_cookie_read_semaphore)
      .acquire_owned()
      .await
      .map_err(|_| "Cookie 读取队列不可用".to_string())?;
    {
      let locked = self.inner.lock().await;
      if let Some(webview) = locked
        .warm_pool
        .get(key)
        .and_then(|entry| app.get_webview(&entry.webview_label))
      {
        return Ok(Some((profile_dir, uuid, webview, None)));
      }
    }

    let window = app.get_window("main").ok_or_else(|| "主窗口不存在".to_string())?;
    let (position, size) = Self::initial_hidden_child_rect(&window);
    let instance_id = self.view_counter.fetch_add(1, Ordering::SeqCst);
    #[cfg(windows)]
    let webview = platform::create_windows_account_webview(&window, &profile_dir, position, size, || {
      let builder = tauri::webview::WebviewBuilder::new(
        format!("{label_prefix}-{instance_id}"),
        tauri::WebviewUrl::External("about:blank".parse().expect("valid blank url")),
      )
      .data_directory(profile_dir.clone())
      .on_navigation(|url| url.as_str() == "about:blank")
      .focused(false);
      Ok(builder)
    }).await?;
    #[cfg(target_os = "linux")]
    let webview = {
      let mut builder = tauri::webview::WebviewBuilder::new(
        format!("{label_prefix}-{instance_id}"),
        tauri::WebviewUrl::External("about:blank".parse().expect("valid blank url")),
      )
      .data_directory(profile_dir.clone())
      .on_navigation(|url| url.as_str() == "about:blank")
      .focused(false);
      
      window
        .add_child(builder, position, size)
        .map_err(|err| format!("创建 Linux Cookie 读取视图失败: {err}"))?
    };
    let _ = webview.hide();
    Ok(Some((profile_dir, uuid, webview, Some(permit))))
  }

  #[cfg(any(windows, target_os = "linux"))]
  pub(super) async fn read_windows_cookies_for_url(
    &self,
    app: &AppHandle,
    key: &AccountKey,
    url: Url,
  ) -> Result<(String, platform::CookieExpirySummary), String> {
    let Some((profile_dir, uuid, webview, permit)) = self
      .resolve_or_create_windows_cookie_webview(app, key, "cookie")
      .await?
    else {
      return Err("该账号暂无可复制的 Cookie，请先登录".to_string());
    };

    let result = async {
      platform::verify_desktop_profile_binding(&webview, uuid, &profile_dir).await?;
      Self::read_windows_webview_cookies(webview.clone(), url).await
    }
    .await;
    if permit.is_some() {
      #[cfg(windows)]
      {
        let wv_close = webview.clone();
        let _ = app.run_on_main_thread(move || {
          let _ = wv_close.close();
        });
        if result.is_err() {
          tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }
      }
      #[cfg(not(windows))]
      {
        let _ = webview.close();
      }
    }
    drop(permit);
    result
  }

  #[cfg(any(windows, target_os = "linux"))]
  pub(super) async fn read_windows_cookie_specs_for_hosts(
    &self,
    app: &AppHandle,
    key: &AccountKey,
    allowed_hosts: Vec<String>,
  ) -> Result<Vec<platform::ImportedCookieSpec>, String> {
    self
      .read_windows_cookie_specs_for_hosts_with_spawn(app, key, allowed_hosts, true)
      .await
  }

  #[cfg(any(windows, target_os = "linux"))]
  pub(super) async fn read_windows_cookie_specs_for_hosts_with_spawn(
    &self,
    app: &AppHandle,
    key: &AccountKey,
    allowed_hosts: Vec<String>,
    allow_cold_spawn: bool,
  ) -> Result<Vec<platform::ImportedCookieSpec>, String> {
    let Some((profile_dir, uuid, webview, permit)) = self
      .resolve_or_create_windows_cookie_webview_inner(app, key, "sync-cookie", allow_cold_spawn)
      .await?
    else {
      return Ok(Vec::new());
    };

    let result = async {
      platform::verify_desktop_profile_binding(&webview, uuid, &profile_dir).await?;
      #[cfg(windows)]
      let res = platform::read_windows_cookie_specs(&webview, allowed_hosts).await;
      #[cfg(target_os = "linux")]
      let res = platform::read_linux_cookie_specs(&webview, allowed_hosts).await;
      res
    }
    .await;

    if permit.is_some() {
      #[cfg(windows)]
      {
        let wv_close = webview.clone();
        let _ = app.run_on_main_thread(move || {
          let _ = wv_close.close();
        });
        if result.is_err() {
          tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }
      }
      #[cfg(not(windows))]
      {
        let _ = webview.close();
      }
    }
    drop(permit);
    result
  }

  /// Vault cookie tertunda: kunci data di folder app, AAD terikat
  /// uuid profile (`profiles/<uuid>`), jadi file akun A yang disalin
  /// ke folder B gagal didekripsi. Tanpa struktur itu: fail closed.
  fn deferred_cookie_vault(profile_dir: &Path) -> Option<(PathBuf, String)> {
    let uuid = profile_dir.file_name()?.to_str()?;
    Uuid::parse_str(uuid).ok()?;
    let profiles = profile_dir.parent()?;
    if profiles.file_name()?.to_str()? != "profiles" {
      return None;
    }
    Some((profiles.parent()?.to_path_buf(), uuid.to_string()))
  }

  #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
  pub(super) fn save_deferred_windows_cookies(
    profile_dir: &Path,
    specs: &[platform::ImportedCookieSpec],
    clear_hosts: &[String],
  ) -> Result<(), String> {
    Self::save_deferred_windows_cookies_at(profile_dir, specs, clear_hosts, now_ms())
  }

  fn save_deferred_windows_cookies_at(
    profile_dir: &Path,
    specs: &[platform::ImportedCookieSpec],
    clear_hosts: &[String],
    saved_at_ms: u64,
  ) -> Result<(), String> {
    if specs.is_empty() {
      return Ok(());
    }
    let (app_data_dir, uuid) = Self::deferred_cookie_vault(profile_dir)
      .ok_or_else(|| "Folder profile cookie tidak valid".to_string())?;
    std::fs::create_dir_all(profile_dir)
      .map_err(|e| format!("创建账号缓存目录失败: {e}"))?;
    let payload = DeferredWindowsCookieImport {
      clear_hosts: clear_hosts.to_vec(),
      specs: specs.to_vec(),
      saved_at_ms,
    };
    let json = serde_json::to_string(&payload)
      .map_err(|e| format!("序列化延迟 Cookie 缓存失败: {e}"))?;
    // Cookie sesi tidak pernah plaintext di disk.
    let key = crate::secure::load_or_create_key_file(&app_data_dir)?;
    let stored = crate::secure::encrypt_text_aad(
      &key,
      &format!("deferred-cookies:{uuid}"),
      &json,
    )?;
    let dest = profile_dir.join(DEFERRED_WINDOWS_COOKIES_FILE);
    let tmp = profile_dir.join(format!("{DEFERRED_WINDOWS_COOKIES_FILE}.tmp"));
    {
      use std::io::Write;
      let mut options = std::fs::OpenOptions::new();
      options.write(true).create(true).truncate(true);
      #[cfg(unix)]
      {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
      }
      let mut file = options
        .open(&tmp)
        .map_err(|e| format!("写入延迟 Cookie 缓存失败: {e}"))?;
      file
        .write_all(stored.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("写入延迟 Cookie 缓存失败: {e}"))?;
    }
    if let Err(e) = std::fs::rename(&tmp, &dest) {
      let _ = std::fs::remove_file(&tmp);
      return Err(format!("落盘延迟 Cookie 缓存失败: {e}"));
    }
    Ok(())
  }

  #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
  pub(super) fn load_deferred_windows_cookies(
    profile_dir: &Path,
  ) -> Option<DeferredWindowsCookieImport> {
    let path = profile_dir.join(DEFERRED_WINDOWS_COOKIES_FILE);
    let raw = std::fs::read_to_string(&path).ok()?;
    let (json, legacy_plaintext) = if crate::secure::is_encrypted(raw.trim()) {
      let (app_data_dir, uuid) = Self::deferred_cookie_vault(profile_dir)?;
      let key = crate::secure::load_or_create_key_file(&app_data_dir).ok()?;
      let plain = crate::secure::decrypt_text_aad(
        &key,
        &format!("deferred-cookies:{uuid}"),
        raw.trim(),
      )
      .ok()?;
      (plain, false)
    } else {
      // Plaintext lama diterima sekali untuk migrasi, lalu ditulis
      // ulang terenkripsi dengan saved_at asli (expiry tidak molor).
      (raw, true)
    };
    let parsed = serde_json::from_str::<DeferredWindowsCookieImport>(&json).ok()?;
    // Cookie tertunda kedaluwarsa 7 hari; yang lebih tua
    // (atau dari masa depan) dibuang, bukan dihidupkan lagi.
    let now = now_ms();
    if parsed.saved_at_ms > now.saturating_add(60_000)
      || now.saturating_sub(parsed.saved_at_ms) > 7 * 86_400_000
    {
      let _ = std::fs::remove_file(&path);
      return None;
    }
    if legacy_plaintext && !parsed.specs.is_empty() {
      let _ = Self::save_deferred_windows_cookies_at(
        profile_dir,
        &parsed.specs,
        &parsed.clear_hosts,
        parsed.saved_at_ms,
      );
    }
    (!parsed.specs.is_empty()).then_some(parsed)
  }

  pub(super) fn clear_deferred_windows_cookies(profile_dir: &Path) {
    let _ = std::fs::remove_file(profile_dir.join(DEFERRED_WINDOWS_COOKIES_FILE));
  }

  #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
  pub(super) fn build_cookie_header_for_hosts(
    specs: &[platform::ImportedCookieSpec],
    cookie_hosts: &[String],
  ) -> String {
    let hosts: Vec<String> = cookie_hosts
      .iter()
      .map(|h| h.trim().trim_start_matches('.').to_ascii_lowercase())
      .filter(|h| !h.is_empty())
      .collect();
    let filtered = specs
      .iter()
      .filter(|c| {
        if c.name.trim().is_empty() {
          return false;
        }
        if hosts.is_empty() {
          // Host kosong = header kosong, tidak pernah semua cookie.
          return false;
        }
        let d = c.domain.trim().trim_start_matches('.').to_ascii_lowercase();
        hosts.iter().any(|h| d == *h || d.ends_with(&format!(".{h}")))
      })
      .map(|c| format!("{}={}", c.name.trim(), c.value))
      .collect::<Vec<_>>()
      .join("; ");
    // Tanpa cookie host protokol = header kosong. Fallback "semua
    // cookie" lama membocorkan cookie layanan lain ke muse.ai.
    filtered
  }

  #[cfg(any(windows, target_os = "linux"))]
  pub(super) async fn flush_deferred_windows_cookies_to_webview(
    &self,
    key: &AccountKey,
    profile_dir: &Path,
    webview: &tauri::Webview,
  ) {
    let Some(deferred) = Self::load_deferred_windows_cookies(profile_dir) else {
      return;
    };
    #[cfg(windows)]
    let write_res =
      platform::write_windows_cookie_specs(webview, &deferred.specs, &deferred.clear_hosts).await;
    #[cfg(target_os = "linux")]
    let write_res =
      platform::write_linux_cookie_specs(webview, &deferred.specs, &deferred.clear_hosts).await;
    match write_res {
      Ok(()) => {
        Self::clear_deferred_windows_cookies(profile_dir);
        let base_key = base_account_key(key);
        let cookie_hosts = resolve_provider(&key.provider_id)
          .map(|s| s.cookie_hosts())
          .unwrap_or_default();
        let seeded_header = Self::build_cookie_header_for_hosts(&deferred.specs, &cookie_hosts);
        if !seeded_header.is_empty() {
          if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
            cache.insert(base_key, (seeded_header, now_ms()));
          }
        }
      }
      Err(err) => {
        eprintln!(
          "[sync-deferred-cookie] flush failed {:?} {}: {}",
          key.provider_id, key.uuid, err
        );
      }
    }
  }

  pub(super) async fn write_imported_cookies_to_store(
    &self,
    app: &AppHandle,
    key: &AccountKey,
    url: &Url,
    profile_dir: &Path,
    specs: &[platform::ImportedCookieSpec],
    clear_hosts: &[String],
  ) -> Result<Option<platform::CookieExpirySummary>, String> {
    #[cfg(target_os = "macos")]
    {
      let parsed_uuid = Uuid::parse_str(&key.uuid).map_err(|_| "账号资料标识无效".to_string())?;
      platform::write_macos_cookies_to_store(app, parsed_uuid, specs, clear_hosts).await?;
      let cookie_hosts = resolve_provider(&key.provider_id)
        .map(|s| s.cookie_hosts())
        .unwrap_or_default();
      let seeded_header = Self::build_cookie_header_for_hosts(specs, &cookie_hosts);
      if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
        let cache_key = base_account_key(key);
        if seeded_header.is_empty() {
          cache.remove(&cache_key);
        } else {
          cache.insert(cache_key, (seeded_header, now_ms()));
        }
      }
      return Ok(None);
    }

    #[cfg(all(desktop, not(target_os = "macos")))]
    {
      let _ = url;
      let parsed_uuid = Uuid::parse_str(&key.uuid).map_err(|_| "账号资料标识无效".to_string())?;
      #[cfg(not(windows))]
      let tauri_cookies = specs
        .iter()
        .map(platform::imported_cookie_to_tauri)
        .collect::<Result<Vec<_>, _>>()?;

      let existing_wv = {
        let locked = self.inner.lock().await;
        locked
          .warm_pool
          .get(key)
          .and_then(|entry| app.get_webview(&entry.webview_label))
      };

      let (wv, created_temp) = match existing_wv {
        Some(wv) => (wv, false),
        None => {
          let window = app.get_window("main").ok_or_else(|| "主窗口不存在".to_string())?;
          let instance_id = self.view_counter.fetch_add(1, Ordering::SeqCst);
          let build = || tauri::webview::WebviewBuilder::new(
            format!("cookie-import-{instance_id}"),
            tauri::WebviewUrl::External("about:blank".parse().expect("valid blank url")),
          )
          .on_navigation(|nav_url| nav_url.as_str() == "about:blank")
          .focused(false)
          .data_directory(profile_dir.to_path_buf());
          let (position, size) = Self::initial_hidden_child_rect(&window);
          #[cfg(windows)]
          let temp_wv = platform::create_windows_account_webview(&window, profile_dir, position, size, || {
            Ok(build())
          }).await?;
          #[cfg(not(windows))]
          let temp_wv = {
            let mut b = build();
            #[cfg(target_os = "linux")]
            
            window
              .add_child(b, position, size)
              .map_err(|_| "无法创建 Cookie 导入视图，请重试".to_string())?
          };
          let _ = temp_wv.hide();
          (temp_wv, true)
        }
      };

      let apply_res: Result<Option<platform::CookieExpirySummary>, String> = async {
        platform::verify_desktop_profile_binding(&wv, parsed_uuid, profile_dir).await?;
        #[cfg(windows)]
        platform::write_windows_cookie_specs(&wv, specs, clear_hosts).await?;
        #[cfg(not(windows))]
        {
          if !clear_hosts.is_empty() {
            if let Ok(existing_cookies) = wv.cookies() {
              for old in existing_cookies {
                if let Some(dom) = old.domain() {
                  let clean_dom = dom.trim_start_matches('.').to_ascii_lowercase();
                  let matched = clear_hosts.iter().any(|h| {
                    let ch = h.trim().trim_start_matches('.').to_ascii_lowercase();
                    !ch.is_empty() && (clean_dom == ch || clean_dom.ends_with(&format!(".{ch}")))
                  });
                  if matched {
                    let _ = wv.delete_cookie(old);
                  }
                }
              }
            }
          }
          for cookie in tauri_cookies {
            wv.set_cookie(cookie)
              .map_err(|err| format!("写入 Cookie 失败: {err}"))?;
          }
        }
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        #[cfg(any(windows, target_os = "linux"))]
        {
          if created_temp {
            if let Ok((_, summary)) = Self::read_windows_webview_cookies(wv.clone(), url.clone()).await
            {
              return Ok(Some(summary));
            }
          }
        }
        Ok(None)
      }
      .await;

      if created_temp {
        let _ = wv.close();
      }
      if apply_res.is_ok() {
        Self::clear_deferred_windows_cookies(profile_dir);
        let seeded_header = specs
          .iter()
          .filter(|c| !c.name.trim().is_empty())
          .map(|c| format!("{}={}", c.name.trim(), c.value))
          .collect::<Vec<_>>()
          .join("; ");
        if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
          let cache_key = base_account_key(key);
          if seeded_header.is_empty() {
            cache.remove(&cache_key);
          } else {
            cache.insert(cache_key, (seeded_header, now_ms()));
          }
        }
      }
      apply_res
    }

    #[cfg(mobile)]
    {
      let headers = specs
        .iter()
        .map(platform::imported_cookie_to_set_cookie_header)
        .collect::<Vec<_>>();
      let mobile_specs = specs
        .iter()
        .map(|s| platform::mobile::MobileImportedCookie {
          name: s.name.clone(),
          value: s.value.clone(),
          domain: s.domain.clone(),
          path: s.path.clone(),
          secure: s.secure,
          http_only: s.http_only,
          same_site: s.same_site.clone(),
          max_age_secs: s.max_age_secs,
        })
        .collect::<Vec<_>>();
      platform::mobile::import_profile_cookies(
        app,
        &key.uuid,
        url.as_str(),
        headers,
        mobile_specs,
        clear_hosts.to_vec(),
      )
      .await?;
      let seeded_header = specs
        .iter()
        .filter(|c| !c.name.trim().is_empty())
        .map(|c| format!("{}={}", c.name.trim(), c.value))
        .collect::<Vec<_>>()
        .join("; ");
      if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
        let cache_key = base_account_key(key);
        if seeded_header.is_empty() {
          cache.remove(&cache_key);
        } else {
          cache.insert(cache_key, (seeded_header, now_ms()));
        }
      }
      Ok(None)
    }

    #[cfg(not(any(desktop, mobile)))]
    {
      Err("当前平台不支持读取登录态".to_string())
    }
  }


  pub(crate) fn remove_accounts_from_store(
    store: &mut crate::storage::AccountsStoreFile,
    key_set: &HashSet<AccountKey>,
  ) -> Vec<AccountRecord> {
    let mut removed = Vec::new();
    let mut kept = Vec::with_capacity(store.accounts.len());
    for acc in store.accounts.drain(..) {
      let key = AccountKey {
        provider_id: acc.provider_id.clone(),
        uuid: acc.uuid.clone(),
      };
      if key_set.contains(&key) {
        removed.push(acc);
      } else {
        kept.push(acc);
      }
    }
    store.accounts = kept;
    if removed.is_empty() {
      return removed;
    }
    let removed_keys: HashSet<AccountKey> = removed
      .iter()
      .map(|a| AccountKey {
        provider_id: a.provider_id.clone(),
        uuid: a.uuid.clone(),
      })
      .collect();
    store.direct_chats.retain(|chat| {
      !removed_keys.contains(&AccountKey {
        provider_id: chat.provider_id.clone().unwrap_or_else(ProviderId::muse),
        uuid: chat.account_uuid.clone(),
      })
    });
    for group in &mut store.group_chats {
      group
        .members
        .retain(|m| !removed_keys.contains(&base_account_key(m)));
      group
        .member_roles
        .retain(|mr| !removed_keys.contains(&base_account_key(&mr.member)));
      group
        .thread_bindings
        .retain(|tb| !removed_keys.contains(&base_account_key(&tb.member)));
      if group
        .commander
        .as_ref()
        .is_some_and(|c| removed_keys.contains(&base_account_key(c)))
      {
        group.commander = group.members.first().cloned();
      }
    }
    if store
      .last_committed
      .as_ref()
      .is_some_and(|k| removed_keys.contains(k))
    {
      store.last_committed = None;
    }
    for key in removed_keys {
      if !store.pending_cleanup.contains(&key) {
        store.pending_cleanup.push(key);
      }
    }
    removed
  }

  pub async fn batch_remove_accounts(
    &self,
    app: &AppHandle,
    account_keys: &[AccountKey],
  ) -> Result<ManagerSnapshot, String> {
    if account_keys.is_empty() {
      return Err("请至少选择一个账号".to_string());
    }
    let mut normalized_keys = Vec::new();
    let mut key_set = HashSet::new();
    for k in account_keys {
      let Some(uuid) = normalize_uuid(&k.uuid) else {
        continue;
      };
      let norm = AccountKey {
        provider_id: k.provider_id.clone(),
        uuid,
      };
      if key_set.insert(norm.clone()) {
        normalized_keys.push(norm);
      }
    }
    if key_set.is_empty() {
      return Err("未找到有效账号".to_string());
    }

    for key in &normalized_keys {
      self.cancel_group_turns_for_account(app, key).await;
      self.cancel_direct_turns_for_account(key);
      self.cancel_group_muse_watchers_for_account(&key.uuid);
      self.invalidate_windows_protocol_cookie_cache(key);
    }

    let (removed_keys, closed_desktop_view, all_profile_dirs, media_candidates) = {
      let mut locked = self.inner.lock().await;
      if !locked.conflicts.is_empty() {
        return Err("存在 UUID 归属冲突，请先完成归属裁决".to_string());
      }
      let media_candidates = Self::media_candidates_locked(
        &locked,
        &[],
        &normalized_keys.iter().map(|k| k.uuid.clone()).collect::<Vec<_>>(),
      );
      let previous = locked.store.clone();
      let removed = Self::remove_accounts_from_store(&mut locked.store, &key_set);
      if removed.is_empty() {
        return Err("未找到匹配的账号记录".to_string());
      }
      if let Err(error) = locked.persist_metadata() {
        locked.store = previous;
        return Err(error);
      }
      drop(previous);
      self.mark_store_dirty();

      let removed_keys: Vec<AccountKey> = removed
        .iter()
        .map(|a| AccountKey {
          provider_id: a.provider_id.clone(),
          uuid: a.uuid.clone(),
        })
        .collect();
      let removed_set: HashSet<AccountKey> = removed_keys.iter().cloned().collect();

      #[cfg(desktop)]
      locked
        .group_context_synced
        .retain(|(_, k), _| !removed_set.contains(&base_account_key(k)));
      locked
        .group_member_context_ids
        .retain(|(_, k), _| !removed_set.contains(&base_account_key(k)));
      locked
        .last_active_per_provider
        .retain(|_, v| !removed_set.contains(v));
      locked
        .account_page_errors
        .retain(|k, _| !removed_set.contains(k));
      locked
        .cookie_identity_hints
        .retain(|k, _| !removed_set.contains(k));


      let active_matches = locked
        .active_slot
        .as_ref()
        .is_some_and(|s| removed_set.contains(&s.account_key));
      if active_matches {
        let next_seq = self.current_seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.hide_foreground_slot(app, next_seq, &mut locked).await;
      }

      #[cfg(desktop)]
      let closed_desktop_view = {
        locked.prewarm_failed.retain(|k| !removed_set.contains(k));
        locked
          .cookie_checked_at
          .retain(|k, _| !removed_set.contains(k));
        let mut closed = false;
        for key in &removed_keys {
          if let Some(warm_entry) = locked.warm_pool.remove(key) {
            Self::close_warm_entry(app, warm_entry);
            closed = true;
          }
        }
        if closed {
          Self::apply_desktop_layout_locked(app, &locked);
        }
        closed
      };
      #[cfg(not(desktop))]
      let closed_desktop_view = false;

      let all_profile_dirs: Vec<PathBuf> = removed_keys
        .iter()
        .map(|k| locked.app_data_dir.join("profiles").join(&k.uuid))
        .collect();
      (removed_keys, closed_desktop_view, all_profile_dirs, media_candidates)
    };
    self.cleanup_unreferenced_media(media_candidates).await;

    for pdir in &all_profile_dirs {
      Self::clear_deferred_windows_cookies(pdir);
    }

    if closed_desktop_view {
      tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    }

    let mut deleted_keys = HashSet::new();
    for key in &removed_keys {
      if self.delete_profile_for_key(app, &key.uuid).await.is_ok() {
        deleted_keys.insert(key.clone());
      }
    }
    if !deleted_keys.is_empty() {
      let mut locked = self.inner.lock().await;
      locked.store.pending_cleanup.retain(|k| !deleted_keys.contains(k));
      locked.persist_or_notify(MessageWrites::Unchanged);
    }

    Ok(self.get_snapshot().await)
  }

  pub async fn remove_account(
    &self,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let key = AccountKey {
      provider_id: provider_id.clone(),
      uuid: uuid.clone(),
    };
    self.cancel_group_turns_for_account(app, &key).await;
    self.cancel_direct_turns_for_account(&key);
    self.cancel_group_muse_watchers_for_account(&key.uuid);
    self.invalidate_windows_protocol_cookie_cache(&key);

    let (closed_desktop_view, profile_dir_for_dot, media_candidates) = {
      let mut locked = self.inner.lock().await;
      let media_candidates =
        Self::media_candidates_locked(&locked, &[], std::slice::from_ref(&uuid));
      if !locked.conflicts.is_empty() {
        return Err("存在 UUID 归属冲突，请先完成归属裁决".to_string());
      }
      let idx = locked
        .store
        .accounts
        .iter()
        .position(|a| a.provider_id == provider_id && a.uuid == uuid)
        .ok_or_else(|| "账号归属核对失败，未找到该账号".to_string())?;

      let previous = locked.store.clone();
      // Tahap 3: record akun benar-benar dihapus (sebelumnya tertinggal),
      // beserta chat langsung dan keanggotaan grupnya, tanpa menyentuh
      // akun lain. Sesi/profile dihapus lewat pending_cleanup di bawah.
      locked.store.accounts.remove(idx);
      locked.store.direct_chats.retain(|chat| chat.account_uuid != uuid);
      for group in &mut locked.store.group_chats {
        group
          .members
          .retain(|m| base_account_key(m) != key);
        group
          .member_roles
          .retain(|mr| base_account_key(&mr.member) != key);
        group
          .thread_bindings
          .retain(|tb| base_account_key(&tb.member) != key);
        if group.commander.as_ref().is_some_and(|c| base_account_key(c) == key) {
          group.commander = group.members.first().cloned();
        }
      }
      if locked.store.last_committed.as_ref() == Some(&key) {
        locked.store.last_committed = None;
      }
      if !locked.store.pending_cleanup.contains(&key) {
        locked.store.pending_cleanup.push(key.clone());
      }
      if let Err(error) = locked.persist_metadata() {
        locked.store = previous;
        return Err(error);
      }
      drop(previous);
      self.mark_store_dirty();
      #[cfg(desktop)]
      locked
        .group_context_synced
        .retain(|(_, k), _| base_account_key(k) != key);
      locked
        .group_member_context_ids
        .retain(|(_, k), _| base_account_key(k) != key);
      if locked.last_active_per_provider.get(&provider_id) == Some(&key) {
        locked.last_active_per_provider.remove(&provider_id);
      }
      locked.account_page_errors.remove(&key);
      locked.cookie_identity_hints.remove(&key);
      let active_matches = locked
        .active_slot
        .as_ref()
        .map(|s| s.account_key == key)
        .unwrap_or(false);
      if active_matches {
        let next_seq = self.current_seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.hide_foreground_slot(app, next_seq, &mut locked).await;
      }

      #[cfg(desktop)]
      {
        locked.prewarm_failed.remove(&key);
        locked.cookie_checked_at.remove(&key);
        let closed = if let Some(warm_entry) = locked.warm_pool.remove(&key) {
          Self::close_warm_entry(app, warm_entry);
          Self::apply_desktop_layout_locked(app, &locked);
          true
        } else {
          false
        };
        let pdir = locked.app_data_dir.join("profiles").join(&uuid);
        (closed, pdir, media_candidates)
      }
      #[cfg(not(desktop))]
      {
        let pdir = locked.app_data_dir.join("profiles").join(&uuid);
        (false, pdir, media_candidates)
      }
    };
    self.cleanup_unreferenced_media(media_candidates).await;

    Self::clear_deferred_windows_cookies(&profile_dir_for_dot);
    

    if closed_desktop_view {
      tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    }

    if self.delete_profile_for_key(app, &uuid).await.is_ok() {
      let mut locked = self.inner.lock().await;
      locked.store.pending_cleanup.retain(|k| k != &key);
      locked.persist_or_notify(MessageWrites::Unchanged);
    }

    Ok(self.get_snapshot().await)
  }

  pub async fn reorder_accounts(
    &self,
    raw_provider: &str,
    ordered_uuids: Vec<String>,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let mut locked = self.inner.lock().await;
    if !locked.conflicts.is_empty() {
      return Err("存在 UUID 归属冲突，请先处理冲突后再调整顺序".to_string());
    }

    let slot_indices: Vec<usize> = locked
      .store
      .accounts
      .iter()
      .enumerate()
      .filter_map(|(idx, acc)| (acc.provider_id == provider_id).then_some(idx))
      .collect();

    if ordered_uuids.len() != slot_indices.len() {
      return Err("账号数量变化，请刷新后重试".to_string());
    }

    let existing_by_uuid: HashMap<String, usize> = slot_indices
      .iter()
      .map(|&idx| (locked.store.accounts[idx].uuid.clone(), idx))
      .collect();

    let mut seen = HashSet::with_capacity(ordered_uuids.len());
    let mut reordered = Vec::with_capacity(ordered_uuids.len());
    for raw_uuid in ordered_uuids {
      let uuid = normalize_uuid(&raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
      if !seen.insert(uuid.clone()) {
        return Err("存在重复的账号排序项".to_string());
      }
      let &src_idx = existing_by_uuid
        .get(&uuid)
        .ok_or_else(|| "账号列表已变更，请刷新后重试".to_string())?;
      reordered.push(locked.store.accounts[src_idx].clone());
    }

    let unchanged = slot_indices
      .iter()
      .zip(reordered.iter())
      .all(|(&idx, record)| locked.store.accounts[idx].uuid == record.uuid);
    if unchanged {
      return Ok(Self::snapshot_from_locked(&locked));
    }

    let previous = locked.store.accounts.clone();
    for (slot_idx, record) in slot_indices.into_iter().zip(reordered.into_iter()) {
      locked.store.accounts[slot_idx] = record;
    }
    if let Err(err) = locked.persist_metadata() {
      locked.store.accounts = previous;
      return Err(err);
    }
    self.mark_store_dirty();

    Ok(Self::snapshot_from_locked(&locked))
  }



  pub async fn reorder_group_chats(
    &self,
    ordered_group_ids: Vec<String>,
  ) -> Result<ManagerSnapshot, String> {
    let mut locked = self.inner.lock().await;
    let total = locked.store.group_chats.len();
    if ordered_group_ids.len() != total {
      return Err("群聊数量已变化，请刷新后重试".to_string());
    }
    let idx_by_id: HashMap<String, usize> = locked
      .store
      .group_chats
      .iter()
      .enumerate()
      .map(|(idx, g)| (g.id.clone(), idx))
      .collect();
    let mut seen = HashSet::with_capacity(total);
    let mut reordered = Vec::with_capacity(total);
    for raw_id in ordered_group_ids {
      let id = raw_id.trim().to_string();
      if id.is_empty() || !seen.insert(id.clone()) {
        return Err("存在无效或重复的群聊排序项".to_string());
      }
      let &src_idx = idx_by_id
        .get(&id)
        .ok_or_else(|| "群聊列表已变更，请刷新后重试".to_string())?;
      reordered.push(locked.store.group_chats[src_idx].clone());
    }

    let unchanged = locked
      .store
      .group_chats
      .iter()
      .zip(reordered.iter())
      .all(|(cur, next)| cur.id == next.id);
    if unchanged {
      return Ok(Self::snapshot_from_locked(&locked));
    }

    let previous = std::mem::replace(&mut locked.store.group_chats, reordered);
    if let Err(err) = locked.persist_metadata() {
      locked.store.group_chats = previous;
      return Err(err);
    }
    self.mark_store_dirty();
    Ok(Self::snapshot_from_locked(&locked))
  }

  pub async fn batch_set_account_group(
    &self,
    account_keys: &[AccountKey],
    raw_group_name: Option<&str>,
  ) -> Result<ManagerSnapshot, String> {
    if account_keys.is_empty() {
      return Err("请至少选择一个账号".to_string());
    }
    let next_group = raw_group_name.and_then(crate::storage::normalize_account_group_name);
    let key_set: HashSet<(ProviderId, String)> = account_keys
      .iter()
      .filter_map(|k| normalize_uuid(&k.uuid).map(|u| (k.provider_id.clone(), u)))
      .collect();
    if key_set.is_empty() {
      return Err("未找到有效账号".to_string());
    }
    let mut locked = self.inner.lock().await;
    if !locked.conflicts.is_empty() {
      return Err("请先处理 UUID 归属冲突后再调整分组".to_string());
    }
    let previous = locked.store.accounts.clone();
    let mut changed = false;
    let mut matched = 0usize;
    for acc in &mut locked.store.accounts {
      if key_set.contains(&(acc.provider_id.clone(), acc.uuid.clone())) {
        matched += 1;
        if acc.group_name != next_group {
          acc.group_name = next_group.clone();
          changed = true;
        }
      }
    }
    if matched == 0 {
      return Err("未找到匹配的账号记录".to_string());
    }
    if !changed {
      return Ok(Self::snapshot_from_locked(&locked));
    }
    if let Err(err) = locked.persist_metadata() {
      locked.store.accounts = previous;
      return Err(err);
    }
    self.mark_store_dirty();
    Ok(Self::snapshot_from_locked(&locked))
  }

  pub async fn rename_account_group(
    &self,
    old_name: &str,
    new_name: Option<&str>,
    raw_provider: Option<&str>,
  ) -> Result<ManagerSnapshot, String> {
    let target_old = crate::storage::normalize_account_group_name(old_name)
      .ok_or_else(|| "原分组名称不能为空".to_string())?;
    let next_group = new_name.and_then(crate::storage::normalize_account_group_name);
    let provider_filter = match raw_provider.map(str::trim).filter(|s| !s.is_empty()) {
      Some(raw) => Some(ProviderId::parse(raw).ok_or_else(|| "无效的服务标识".to_string())?),
      None => None,
    };
    let mut locked = self.inner.lock().await;
    if !locked.conflicts.is_empty() {
      return Err("请先处理 UUID 归属冲突后再管理分组".to_string());
    }
    let previous = locked.store.accounts.clone();
    let prev_switch_group = locked.store.settings.muse_video_switch_group.clone();
    let prev_switch_scope = locked.store.settings.muse_video_switch_scope.clone();
    let mut changed = false;
    let mut matched = 0usize;
    for acc in &mut locked.store.accounts {
      if let Some(ref pid) = provider_filter {
        if &acc.provider_id != pid {
          continue;
        }
      }
      if acc.group_name.as_deref() == Some(target_old.as_str()) {
        matched += 1;
        if acc.group_name != next_group {
          acc.group_name = next_group.clone();
          changed = true;
        }
      }
    }
    if matched == 0 {
      return Err("未找到匹配的分组".to_string());
    }
    let old_matches_setting = locked
      .store
      .settings
      .muse_video_switch_group
      .as_deref()
      .and_then(crate::storage::normalize_account_group_name)
      .as_deref()
      == Some(target_old.as_str());
    if old_matches_setting {
      locked.store.settings.muse_video_switch_group = next_group.clone();
      if next_group.is_none() && locked.store.settings.muse_video_switch_scope == "specific_group" {
        locked.store.settings.muse_video_switch_scope = "same_group".to_string();
      }
      changed = true;
    }
    if !changed {
      return Ok(Self::snapshot_from_locked(&locked));
    }
    if let Err(err) = locked.persist_metadata() {
      locked.store.accounts = previous;
      locked.store.settings.muse_video_switch_group = prev_switch_group;
      locked.store.settings.muse_video_switch_scope = prev_switch_scope;
      return Err(err);
    }
    self.mark_store_dirty();
    Ok(Self::snapshot_from_locked(&locked))
  }

  pub async fn mark_muse_video_quota_cooldown(&self, app: &AppHandle, uuid: &str) -> u64 {
    self.mark_muse_video_quota_cooldown_with_reason(app, uuid, None).await
  }

  pub async fn mark_muse_video_quota_cooldown_with_reason(
    &self,
    app: &AppHandle,
    uuid: &str,
    reason: Option<&str>,
  ) -> u64 {
    let target_uuid = normalize_uuid(uuid).unwrap_or_else(|| uuid.trim().to_ascii_lowercase());
    let now = now_ms();
    let (until_ms, snap_opt) = {
      let mut locked = self.inner.lock().await;
      let configured_hours = locked.store.settings.muse_video_cooldown_hours.clamp(1, 168) as u64;
      let configured_ms = configured_hours * 3_600_000;
      let limit_kind = reason.and_then(crate::protocol_muse::classify_muse_video_limit);
      let sanitized_reason = reason.and_then(sanitize_video_cooldown_reason);
      let mut until_out = now.saturating_add(configured_ms);
      let mut changed = false;
      for acc in &mut locked.store.accounts {
        if acc.provider_id.is_muse() && acc.uuid == target_uuid {
          let pruned = prune_video_timestamps(&acc.video_completed_timestamps_ms, now);
          if pruned != acc.video_completed_timestamps_ms {
            acc.video_completed_timestamps_ms = pruned;
          }
          let (cnt_24h, oldest_24h) = video_24h_stats(&acc.video_completed_timestamps_ms, now);
          let (until, kind_str) = match limit_kind {
            Some(crate::protocol_muse::MuseVideoLimitKind::Region) => {
              (now.saturating_add(12 * 3_600_000), "region")
            }
            Some(crate::protocol_muse::MuseVideoLimitKind::Weekly) => {
              acc.video_quota_streak = acc.video_quota_streak.saturating_add(1);
              let week_ms = 7 * 86_400_000u64;
              let parsed = parse_muse_weekly_reset_ms(
                acc.quota_detail.as_ref().and_then(|d| d.plan_subtext.as_deref()),
                now,
              );
              let target = parsed
                .unwrap_or_else(|| now.saturating_add(week_ms))
                .clamp(now.saturating_add(1_800_000), now.saturating_add(week_ms));
              (target, "weekly")
            }
            Some(crate::protocol_muse::MuseVideoLimitKind::Daily) => {
              acc.video_quota_streak = acc.video_quota_streak.saturating_add(1);
              if cnt_24h >= 1 {
                let obs = cnt_24h.min(u16::MAX as usize) as u16;
                if acc.video_observed_daily_cap != Some(obs) {
                  acc.video_observed_daily_cap = Some(obs);
                }
              }
              let rolling_wake = oldest_24h
                .map(|ts| ts.saturating_add(86_400_000 + 300_000))
                .unwrap_or(0);
              let max_cap = configured_ms.max(6 * 3_600_000);
              let esc_ms = [3_600_000u64, 7_200_000, 14_400_000, 21_600_000]
                [usize::from(acc.video_quota_streak.saturating_sub(1).min(3))];
              let target = if acc.video_quota_streak == 1 && rolling_wake > now {
                rolling_wake.clamp(now.saturating_add(1_800_000), now.saturating_add(max_cap))
              } else {
                now
                  .saturating_add(esc_ms)
                  .max(rolling_wake)
                  .min(now.saturating_add(max_cap))
              };
              (target, "daily")
            }
            None => {
              acc.video_quota_streak = acc.video_quota_streak.saturating_add(1);
              if cnt_24h >= 1 {
                let obs = cnt_24h.min(u16::MAX as usize) as u16;
                if acc.video_observed_daily_cap != Some(obs) {
                  acc.video_observed_daily_cap = Some(obs);
                }
              }
              (now.saturating_add(configured_ms), "daily")
            }
          };
          until_out = until;
          let existing_until = acc.video_quota_cooldown_until_ms.unwrap_or(0);
          if existing_until < until {
            acc.video_quota_cooldown_until_ms = Some(until);
          } else {
            until_out = existing_until;
          }
          if acc.video_quota_cooldown_kind.as_deref() != Some(kind_str) {
            acc.video_quota_cooldown_kind = Some(kind_str.to_string());
          }
          if sanitized_reason.is_some() && acc.video_quota_cooldown_reason != sanitized_reason {
            acc.video_quota_cooldown_reason = sanitized_reason;
          }
          changed = true;
          break;
        }
      }
      if changed {
        let _ = locked.persist_metadata();
        self.mark_store_dirty();
        (until_out, Some(Self::snapshot_from_locked(&locked)))
      } else {
        (until_out, None)
      }
    };
    if let Some(snap) = snap_opt {
      let _ = app.emit("manager-state", snap);
    }
    until_ms
  }

  pub async fn record_muse_video_success(&self, app: &AppHandle, uuid: &str) {
    let target_uuid = normalize_uuid(uuid).unwrap_or_else(|| uuid.trim().to_ascii_lowercase());
    let now = now_ms();
    let snap_opt = {
      let mut locked = self.inner.lock().await;
      let mut changed = false;
      for acc in &mut locked.store.accounts {
        if acc.provider_id.is_muse() && acc.uuid == target_uuid {
          let mut vts = prune_video_timestamps(&acc.video_completed_timestamps_ms, now);
          vts.push(now);
          if vts.len() > 256 {
            let drop_n = vts.len() - 256;
            vts.drain(0..drop_n);
          }
          let (cnt_24h, _) = video_24h_stats(&vts, now);
          acc.video_completed_timestamps_ms = vts;
          if acc.video_observed_daily_cap.is_some_and(|cap| cnt_24h > usize::from(cap)) {
            acc.video_observed_daily_cap = None;
          }
          acc.video_quota_cooldown_until_ms = None;
          acc.video_quota_cooldown_kind = None;
          acc.video_quota_cooldown_reason = None;
          acc.video_quota_streak = 0;
          changed = true;
          break;
        }
      }
      if changed {
        let _ = locked.persist_metadata();
        self.mark_store_dirty();
        Some(Self::snapshot_from_locked(&locked))
      } else {
        None
      }
    };
    if let Some(snap) = snap_opt {
      let _ = app.emit("manager-state", snap);
    }
  }

  pub async fn clear_account_video_cooldown(
    &self,
    app: &AppHandle,
    provider_id: &ProviderId,
    uuid: &str,
  ) -> Result<ManagerSnapshot, String> {
    let target_uuid = normalize_uuid(uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let snap = {
      let mut locked = self.inner.lock().await;
      let Some(acc) = locked
        .store
        .accounts
        .iter_mut()
        .find(|a| &a.provider_id == provider_id && a.uuid == target_uuid)
      else {
        return Err("未找到对应账号".to_string());
      };
      if acc.video_quota_cooldown_until_ms.is_some()
        || acc.video_quota_cooldown_kind.is_some()
        || acc.video_quota_cooldown_reason.is_some()
        || acc.video_quota_streak != 0
      {
        acc.video_quota_cooldown_until_ms = None;
        acc.video_quota_cooldown_kind = None;
        acc.video_quota_cooldown_reason = None;
        acc.video_quota_streak = 0;
        locked.persist_metadata()?;
        self.mark_store_dirty();
      }
      Self::snapshot_from_locked(&locked)
    };
    let _ = app.emit("manager-state", snap.clone());
    Ok(snap)
  }

  pub async fn is_account_video_cooled(&self, provider_id: &ProviderId, uuid: &str) -> bool {
    let Some(target_uuid) = normalize_uuid(uuid) else {
      return false;
    };
    let now = now_ms();
    let locked = self.inner.lock().await;
    locked
      .store
      .accounts
      .iter()
      .find(|a| &a.provider_id == provider_id && a.uuid == target_uuid)
      .and_then(|a| a.video_quota_cooldown_until_ms)
      .is_some_and(|until| until > now)
  }

  pub async fn muse_video_switch_config(&self) -> (bool, u8) {
    let locked = self.inner.lock().await;
    (
      locked.store.settings.muse_video_auto_switch_enabled,
      locked.store.settings.muse_video_max_switches.clamp(1, 10),
    )
  }

  pub async fn pick_next_muse_video_fallback(
    &self,
    origin_uuid: &str,
    excluded_uuids: &HashSet<String>,
    require_setting_enabled: bool,
  ) -> Option<(AccountKey, String)> {
    let norm_origin = normalize_uuid(origin_uuid).unwrap_or_else(|| origin_uuid.trim().to_ascii_lowercase());
    let now = now_ms();
    let locked = self.inner.lock().await;
    let s = &locked.store.settings;
    if require_setting_enabled && !s.muse_video_auto_switch_enabled {
      return None;
    }
    let origin_group = locked
      .store
      .accounts
      .iter()
      .find(|a| a.provider_id.is_muse() && a.uuid == norm_origin)
      .and_then(|a| a.group_name.as_deref())
      .and_then(crate::storage::normalize_account_group_name);
    let specific_group = s
      .muse_video_switch_group
      .as_deref()
      .and_then(crate::storage::normalize_account_group_name);
    let scope = s.muse_video_switch_scope.trim();

    let mut candidates: Vec<&AccountRecord> = locked
      .store
      .accounts
      .iter()
      .filter(|acc| {
        if !acc.provider_id.is_muse()
          || acc.auth_state != AuthState::Authenticated
          || excluded_uuids.contains(&acc.uuid)
        {
          return false;
        }
        if acc.video_quota_cooldown_until_ms.is_some_and(|u| u > now) {
          return false;
        }
        let acc_group = acc
          .group_name
          .as_deref()
          .and_then(crate::storage::normalize_account_group_name);
        match scope {
          "all" => true,
          "specific_group" => {
            if let Some(ref target) = specific_group {
              acc_group.as_deref() == Some(target.as_str())
            } else {
              acc_group == origin_group
            }
          }
          _ => acc_group == origin_group,
        }
      })
      .collect();

    candidates.sort_by(|a, b| {
      let a_24h = video_24h_stats(&a.video_completed_timestamps_ms, now).0;
      let b_24h = video_24h_stats(&b.video_completed_timestamps_ms, now).0;
      a_24h
        .cmp(&b_24h)
        .then_with(|| b.quota_percent.unwrap_or(50).cmp(&a.quota_percent.unwrap_or(50)))
        .then_with(|| a.created_at_ms.cmp(&b.created_at_ms))
    });
    candidates.first().map(|acc| {
      (
        AccountKey {
          provider_id: acc.provider_id.clone(),
          uuid: acc.uuid.clone(),
        },
        acc.alias.clone(),
      )
    })
  }

  pub async fn export_chat_markdown(
    &self,
    app: &AppHandle,
    raw_filename: &str,
    content: &str,
  ) -> Result<ExportChatMarkdownResponse, String> {
    let filename = {
      let mut cleaned = Self::sanitize_download_filename(raw_filename);
      if !cleaned.to_ascii_lowercase().ends_with(".md") {
        cleaned.push_str(".md");
      }
      cleaned
    };
    #[cfg(desktop)]
    let (saved_path, download_id) = {
      let base_dir = self
        .configured_download_directory()
        .or_else(|| app.path().download_dir().ok().filter(|p| p.is_dir()))
        .unwrap_or_else(|| app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from(".")));
      let dest = Self::write_download_file(&base_dir, &filename, |output| {
        std::io::Write::write_all(output, content.as_bytes())
      })
      .map_err(|err| format!("保存文件失败: {err}"))?;
      let id = self.download_counter.fetch_add(1, Ordering::SeqCst);
      self.record_recent_download(id, dest.clone());
      (Some(dest.to_string_lossy().to_string()), Some(id))
    };
    #[cfg(mobile)]
    let (saved_path, download_id) = (
      Some(Self::save_mobile_export(app, &filename, content.as_bytes(), "text/markdown").await?),
      None,
    );

    Ok(ExportChatMarkdownResponse {
      filename,
      saved_path,
      download_id,
    })
  }

  /// Backup lokal terenkripsi password. Isi hanya data lokal
  /// (accounts/groupChats/directChats/settings/promptTemplates/notes);
  /// field cookie/token/password/secret/auth dibuang rekursif, jadi
  /// tidak ada cookie/token/sesi di dalamnya.
  pub async fn export_encrypted_backup(
    &self,
    app: &AppHandle,
    password: &str,
  ) -> Result<ExportEncryptedBackupResponse, String> {
    if password.chars().count() < 8 || password.chars().count() > 1_024 {
      return Err("Password backup harus 8-1024 karakter".to_string());
    }
    let payload = {
      let locked = self.inner.lock().await;
      // Ekspor memuat full history (cold + window) pada clone khusus
      // ekspor; store aktif tetap window. Gagal muat = error jujur,
      // bukan backup parsial yang terlihat lengkap.
      let mut group_chats = locked.store.group_chats.clone();
      let mut direct_chats = locked.store.direct_chats.clone();
      locked
        .storage
        .include_history(&mut group_chats, &mut direct_chats)
        .map_err(|err| format!("MH-BACKUP-03 Riwayat lengkap gagal dimuat untuk ekspor: {err}"))?;
      let mut payload = serde_json::json!({
        "exportedAtMs": now_ms(),
        "accounts": locked.store.accounts,
        "groupChats": group_chats,
        "directChats": direct_chats,
        "settings": locked.store.settings,
        "promptTemplates": locked.store.prompt_templates,
        "notes": locked.store.notes,
      });
      backup_strip_sensitive(&mut payload);
      payload.to_string()
    };
    let content = crate::secure::encrypt_with_password(password, &payload)?;
    // Batas yang sama dengan restore (25 MiB): jangan hasilkan
    // backup yang tidak bisa dipulihkan aplikasi sendiri.
    if content.len() > 25 * 1024 * 1024 {
      return Err(
        "MH-BACKUP-04 Backup melebihi batas pemulihan 25 MiB; hapus riwayat/media lama lalu coba lagi"
          .to_string(),
      );
    }
    let filename = format!("muse-hub-backup-{}.json", now_ms());
    #[cfg(desktop)]
    let saved_path = {
      let base_dir = self
        .configured_download_directory()
        .or_else(|| app.path().download_dir().ok().filter(|p| p.is_dir()))
        .unwrap_or_else(|| app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from(".")));
      let dest = Self::write_download_file(&base_dir, &filename, |output| {
        std::io::Write::write_all(output, content.as_bytes())
      })
      .map_err(|err| format!("保存文件失败: {err}"))?;
      let id = self.download_counter.fetch_add(1, Ordering::SeqCst);
      self.record_recent_download(id, dest.clone());
      Some(dest.to_string_lossy().to_string())
    };
    #[cfg(mobile)]
    let saved_path =
      Some(Self::save_mobile_export(app, &filename, content.as_bytes(), "application/json").await?);

    Ok(ExportEncryptedBackupResponse {
      filename,
      saved_path,
    })
  }


  /// Pratinjau backup: dekripsi + validasi tanpa mengubah data lokal.
  pub async fn preview_encrypted_backup(
    &self,
    content: &str,
    password: &str,
  ) -> Result<BackupPreview, String> {
    let payload = parse_backup_payload(content, password)?;
    Ok(BackupPreview {
      exported_at_ms: payload.exported_at_ms,
      accounts: payload.accounts.len(),
      groups: payload.group_chats.len(),
      direct_chats: payload.direct_chats.len(),
    })
  }

  /// Pemulihan backup terenkripsi. Mode "gabung" menambah data yang
  /// belum ada (pesan digabung per id), mode "timpa" mengganti data
  /// lokal. Sesi login tidak ikut backup: akun hasil pulihan berstatus
  /// belum login. Gagal simpan = rollback ke data sebelum pemulihan.
  pub async fn restore_encrypted_backup(
    &self,
    app: &AppHandle,
    content: &str,
    password: &str,
    mode: &str,
  ) -> Result<ManagerSnapshot, String> {
    if mode != "gabung" && mode != "timpa" {
      return Err("MH-BACKUP-02".to_string());
    }
    let payload = parse_backup_payload(content, password)?;
    // Turn berjalan dibatalkan dulu: hasil terlambat tidak boleh
    // menulis ke store hasil restore dengan cookie lama.
    self.cancel_all_direct_turns();
    {
      let uuids: Vec<String> = {
        let locked = self.inner.lock().await;
        locked.store.accounts.iter().map(|a| a.uuid.clone()).collect()
      };
      for uuid in uuids {
        self.cancel_group_muse_watchers_for_account(&uuid);
      }
    }
    let (snap, cleanup_keys, app_data_dir) = {
      let mut locked = self.inner.lock().await;
      let before = locked.store.clone();
      let cleanup_keys = apply_backup_payload(&mut locked.store, payload, mode == "timpa");
      locked.conflicts = detect_conflicts(&locked.store.accounts);
      locked.active_group_id = None;
      // Tutup view akun yang sesinya akan dibersihkan.
      #[cfg(desktop)]
      for key in &cleanup_keys {
        if let Some(entry) = locked.warm_pool.remove(key) {
          Self::close_warm_entry(app, entry);
        }
        locked.cookie_checked_at.remove(key);
        locked.prewarm_failed.remove(key);
      }
      if locked
        .active_slot
        .as_ref()
        .is_some_and(|slot| cleanup_keys.contains(&slot.account_key))
      {
        let next_seq = self.current_seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.hide_foreground_slot(app, next_seq, &mut locked).await;
      }
      // Timpa: ReplaceAll menghapus baris cold owner lama dalam
      // transaksi yang sama; gabung mempertahankan cold lokal.
      let persist_result = if mode == "timpa" {
        locked.persist_replace_all()
      } else {
        locked.persist()
      };
      if let Err(err) = persist_result {
        locked.store = before;
        let _ = locked.persist();
        return Err(format!("MH-BACKUP-02 ({err})"));
      }
      self
        .auto_approve
        .store(locked.store.settings.auto_approve, Ordering::SeqCst);
      #[cfg(desktop)]
      {
        *self.download_directory.write().unwrap() =
          locked.store.settings.download_directory.clone();
      }
      (
        Self::snapshot_from_locked(&locked),
        cleanup_keys,
        locked.app_data_dir.clone(),
      )
    };
    // Bersihkan profile/vault sesi lama perangkat sebelum akun hasil
    // restore dibuka. Gagal = kunci tetap di pending_cleanup dan
    // dicoba lagi saat startup; akun tidak bisa dibuka sebelum bersih.
    let mut deleted = HashSet::new();
    for key in &cleanup_keys {
      self.invalidate_windows_protocol_cookie_cache(key);
      Self::clear_deferred_windows_cookies(&app_data_dir.join("profiles").join(&key.uuid));
      if self.delete_profile_for_key(app, &key.uuid).await.is_ok() {
        deleted.insert(key.clone());
      }
    }
    if mode == "timpa" {
      // Cache media lama tidak dirujuk payload (localPath distrip).
      let cache_dir = app_data_dir.join("media_cache");
      if let Ok(entries) = std::fs::read_dir(&cache_dir) {
        for entry in entries.flatten() {
          let _ = std::fs::remove_file(entry.path());
        }
      }
    }
    let snap = if deleted.is_empty() {
      snap
    } else {
      let mut locked = self.inner.lock().await;
      locked.store.pending_cleanup.retain(|k| !deleted.contains(k));
      locked.persist_or_notify(MessageWrites::Unchanged);
      Self::snapshot_from_locked(&locked)
    };
    self.emit_snapshot(app, &snap);
    Ok(snap)
  }

  pub async fn set_protocol_capture_enabled(
    self: &Arc<Self>,
    app: &AppHandle,
    enabled: bool,
  ) -> Result<ManagerSnapshot, String> {
    self.protocol_capture.store(enabled, Ordering::SeqCst);
    #[cfg(desktop)]
    let wv_labels: Vec<String> = {
      let mut locked = self.inner.lock().await;
      locked.protocol_capture_enabled = enabled;
      locked.notice = Some(if enabled {
        "已开启协议抓包诊断：请在账号页面触发一次授权点击或文件上传，再到设置中导出抓包".to_string()
      } else {
        "已关闭协议抓包诊断".to_string()
      });
      locked
        .warm_pool
        .values()
        .map(|e| e.webview_label.clone())
        .collect()
    };
    #[cfg(desktop)]
    {
      let flag = if enabled { "true" } else { "false" };
      let reset_part = if enabled {
        "if (typeof window.__musehubInstallProtoCaptureHooks === 'function') window.__musehubInstallProtoCaptureHooks(); if (typeof window.__musehubProtoCaptureReset === 'function') window.__musehubProtoCaptureReset();"
      } else {
        ""
      };
      let js = format!("(() => {{ try {{ window.__musehubProtoCapture = {flag}; {reset_part} }} catch (_) {{}} }})()");
      for label in wv_labels {
        if let Some(wv) = app.get_webview(&label) {
          let _ = wv.eval(&js);
        }
      }
    }
    #[cfg(not(desktop))]
    {
      let _ = app;
      let mut locked = self.inner.lock().await;
      locked.protocol_capture_enabled = enabled;
    }
    let snap = self.get_snapshot().await;
    self.emit_snapshot(app, &snap);
    Ok(snap)
  }

  pub async fn export_protocol_capture(
    &self,
    app: &AppHandle,
  ) -> Result<ExportProtocolCaptureResponse, String> {
    #[cfg(not(desktop))]
    {
      let _ = app;
      Err("协议抓包诊断导出仅支持桌面端".to_string())
    }
    #[cfg(desktop)]
    {
      let (app_data_dir, targets) = {
        let locked = self.inner.lock().await;
        let list = locked
          .warm_pool
          .values()
          .map(|e| {
            let alias = locked
              .store
              .accounts
              .iter()
              .find(|a| a.provider_id == e.account_key.provider_id && a.uuid == e.account_key.uuid)
              .map(|a| a.alias.clone())
              .unwrap_or_else(|| e.account_key.uuid.clone());
            (e.account_key.clone(), alias, e.webview_label.clone())
          })
          .collect::<Vec<_>>();
        (locked.app_data_dir.clone(), list)
      };

      for (_, _, label) in &targets {
        if let Some(wv) = app.get_webview(label) {
          let _ = wv.eval(
            "(() => { try { if (typeof window.__musehubScanCaptureScripts === 'function') window.__musehubScanCaptureScripts(); } catch (_) {} })()",
          );
        }
      }
      tokio::time::sleep(std::time::Duration::from_millis(1600)).await;

      let mut captured_views = Vec::new();
      let mut entry_count = 0usize;
      let mut script_hint_count = 0usize;
      for (key, alias, label) in targets {
        let Some(wv) = app.get_webview(&label) else {
          continue;
        };
        let (tx, rx) = tokio::sync::oneshot::channel::<String>();
        let tx_cell = Arc::new(std::sync::Mutex::new(Some(tx)));
        let tx_inner = Arc::clone(&tx_cell);
        let eval_script = r#"(() => {
          try {
            return JSON.stringify({
              url: location.href,
              logs: Array.isArray(window.__musehubProtoCaptureLogs) ? window.__musehubProtoCaptureLogs : [],
              scriptHints: Array.isArray(window.__musehubProtoScriptHints) ? window.__musehubProtoScriptHints : [],
              scripts: Array.isArray(window.__musehubProtoScripts) ? window.__musehubProtoScripts : [],
              scanDone: window.__musehubProtoScanDone === true
            });
          } catch (e) {
            return JSON.stringify({ url: location.href, error: String(e), logs: [], scriptHints: [], scripts: [], scanDone: false });
          }
        })()"#;
        if wv
          .eval_with_callback(eval_script, move |raw| {
            if let Some(sender) = tx_inner.lock().unwrap().take() {
              let _ = sender.send(raw);
            }
          })
          .is_err()
        {
          continue;
        }
        let Ok(Ok(raw)) = tokio::time::timeout(std::time::Duration::from_millis(1500), rx).await else {
          continue;
        };
        let mut parsed = serde_json::from_str::<String>(&raw)
          .ok()
          .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
          .or_else(|| serde_json::from_str::<serde_json::Value>(&raw).ok())
          .unwrap_or_else(|| serde_json::json!({ "raw": raw }));
        // Redaksi sisi Rust sebagai lapis kedua di atas redaksi JS:
        // capture tidak boleh membawa cookie/token/authorization.
        redact_capture_value(&mut parsed);
        entry_count += parsed
          .get("logs")
          .and_then(|v| v.as_array())
          .map(|a| a.len())
          .unwrap_or(0);
        script_hint_count += parsed
          .get("scriptHints")
          .and_then(|v| v.as_array())
          .map(|a| a.len())
          .unwrap_or(0);
        captured_views.push(serde_json::json!({
          "providerId": key.provider_id,
          "uuid": key.uuid,
          "alias": alias,
          "capture": parsed,
        }));
      }

      let report = serde_json::json!({
        "exportedAtMs": now_ms(),
        "viewCount": captured_views.len(),
        "entryCount": entry_count,
        "scriptHintCount": script_hint_count,
        "views": captured_views,
      });
      let pretty = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("序列化抓包日志失败: {e}"))?;

      let app_data_file = app_data_dir.join("protocol-capture.json");
      Self::write_private_file(&app_data_file, pretty.as_bytes())
        .map_err(|e| format!("写入抓包日志失败: {e}"))?;

      let filename = format!("musehub-protocol-capture-{}.json", now_ms() / 1000);
      let base_dir = self
        .configured_download_directory()
        .or_else(|| app.path().download_dir().ok().filter(|p| p.is_dir()))
        .unwrap_or_else(|| app_data_dir.clone());
      let dl_dest = base_dir.join(&filename);
      let (saved_path, download_id) = if Self::write_private_file(&dl_dest, pretty.as_bytes()).is_ok() {
        let id = self.download_counter.fetch_add(1, Ordering::SeqCst);
        self.record_recent_download(id, dl_dest.clone());
        (Some(dl_dest.to_string_lossy().to_string()), Some(id))
      } else {
        (None, None)
      };

      let app_data_path = app_data_file.to_string_lossy().to_string();
      let mut locked = self.inner.lock().await;
      locked.notice = Some(format!(
        "已导出抓包诊断（{entry_count} 条请求/帧，{script_hint_count} 条脚本线索）：{app_data_path}"
      ));
      let snap = Self::snapshot_from_locked(&locked);
      drop(locked);
      self.emit_snapshot(app, &snap);

      Ok(ExportProtocolCaptureResponse {
        filename,
        saved_path,
        app_data_path,
        download_id,
        entry_count,
        script_hint_count,
      })
    }
  }

  pub async fn reload_account(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let key = AccountKey {
      provider_id: provider_id.clone(),
      uuid: uuid.clone(),
    };

    #[cfg(desktop)]
    {
      let next_seq = self.current_seq.fetch_add(1, Ordering::SeqCst) + 1;
      let action = {
        let mut locked = self.inner.lock().await;
        let Some(acc) = locked
          .store
          .accounts
          .iter()
          .find(|a| a.provider_id == provider_id && a.uuid == uuid)
          .cloned()
        else {
          return Err("未找到对应的账号记录".to_string());
        };
        let spec = resolve_provider(&provider_id)
          .ok_or_else(|| "未找到对应的服务配置".to_string())?;
        if !spec.info.enabled {
          return Err("该服务尚未开放应用内嵌".to_string());
        }
        if Self::uses_native_direct_stage(&acc) {
          drop(locked);
          return self.refresh_lightweight_account_status(app, key, true).await;
        }
        return Ok(self.get_snapshot().await);
      };
      let _ = (next_seq, action);
      return Ok(self.get_snapshot().await);
    }

    #[cfg(not(desktop))]
    {
      let locked = self.inner.lock().await;
      let Some(acc) = locked
        .store
        .accounts
        .iter()
        .find(|a| a.provider_id == key.provider_id && a.uuid == key.uuid)
        .cloned()
      else {
        return Err("未找到对应的账号记录".to_string());
      };
      if Self::uses_native_direct_stage(&acc) {
        drop(locked);
        return self.refresh_lightweight_account_status(app, key, true).await;
      }
      Ok(Self::snapshot_from_locked(&locked))
    }
  }

  pub async fn clear_account_data(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
  ) -> Result<ManagerSnapshot, String> {
    self
      .clear_account_data_with_options(app, raw_provider, raw_uuid, true)
      .await
  }

  pub async fn clear_account_data_with_options(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    force: bool,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let key = AccountKey {
      provider_id: provider_id.clone(),
      uuid: uuid.clone(),
    };
    let _ = force;
    self.cancel_group_turns_for_account(app, &key).await;
    self.cancel_direct_turns_for_account(&key);
    self.cancel_group_muse_watchers_for_account(&key.uuid);
    self.invalidate_windows_protocol_cookie_cache(&key);

    let (was_active, closed_desktop_view, profile_dir) = {
      let mut locked = self.inner.lock().await;
      if !locked.conflicts.is_empty() {
        return Err("存在 UUID 归属冲突，请先完成归属裁决".to_string());
      }
      let idx = locked
        .store
        .accounts
        .iter()
        .position(|a| a.provider_id == key.provider_id && a.uuid == key.uuid)
        .ok_or_else(|| "未找到对应的账号记录".to_string())?;

      let active_matches = locked
        .active_slot
        .as_ref()
        .is_some_and(|s| s.account_key == key);
      if active_matches {
        let next_seq = self.current_seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.hide_foreground_slot(app, next_seq, &mut locked).await;
      }

      locked.store.accounts[idx].auth_state = AuthState::LoggedOut;
      locked.store.accounts[idx].account_email = None;
      locked.store.accounts[idx].quota_detail = None;
      locked.store.accounts[idx].quota_text = None;
      locked.store.accounts[idx].quota_percent = None;
      locked.store.accounts[idx].quota_synced_at_ms = None;
      locked.store.accounts[idx].avatar_url = None;
      locked.store.accounts[idx].cookie_expires_at_ms = None;
      locked.store.accounts[idx].cookie_session_only = false;
      locked.account_page_errors.remove(&key);
      locked.cookie_identity_hints.remove(&key);
      if !locked.store.pending_cleanup.contains(&key) {
        locked.store.pending_cleanup.push(key.clone());
      }
      locked.persist_metadata()?;

      #[cfg(desktop)]
      let closed = {
        locked.prewarm_failed.remove(&key);
        locked.cookie_checked_at.remove(&key);
        locked.group_context_synced.retain(|(_, k), _| k != &key);
        locked.group_member_context_ids.retain(|(_, k), _| k != &key);
        if let Some(entry) = locked.warm_pool.remove(&key) {
          Self::close_warm_entry(app, entry);
          Self::apply_desktop_layout_locked(app, &locked);
          true
        } else {
          false
        }
      };
      #[cfg(not(desktop))]
      let closed = false;

      let pdir = locked.app_data_dir.join("profiles").join(&uuid);
      (active_matches, closed, pdir)
    };

    Self::clear_deferred_windows_cookies(&profile_dir);

    if closed_desktop_view {
      tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }

    match self.delete_profile_for_key(app, &uuid).await {
      Ok(()) => {
        let snap = {
          let mut locked = self.inner.lock().await;
          locked.store.pending_cleanup.retain(|k| k != &key);
          locked.persist_metadata()?;
          Self::snapshot_from_locked(&locked)
        };
        if was_active {
          return self.switch_account_internal(app, key, false).await;
        }
        Ok(snap)
      }
      Err(err) => {
        let snap = self.get_snapshot().await;
        self.emit_snapshot(app, &snap);
        Err(err)
      }
    }
  }

  pub async fn set_user_avatar(
    &self,
    app: &AppHandle,
    avatar_url: Option<String>,
  ) -> Result<ManagerSnapshot, String> {
    let clean = crate::storage::sanitize_custom_avatar_url(avatar_url.as_deref())?;
    let snap = {
      let mut locked = self.inner.lock().await;
      let prev = locked.store.settings.user_avatar_url.clone();
      locked.store.settings.user_avatar_url = clean;
      if let Err(err) = locked.persist_metadata() {
        locked.store.settings.user_avatar_url = prev;
        return Err(err);
      }
      self.mark_store_dirty();
      Self::snapshot_from_locked(&locked)
    };
    self.emit_snapshot(app, &snap);
    Ok(snap)
  }

  pub async fn reveal_downloaded_file(&self, download_id: u64) -> Result<(), String> {
    #[cfg(desktop)]
    {
      let path = self
        .recent_downloads
        .lock()
        .unwrap()
        .get(&download_id)
        .cloned()
        .ok_or_else(|| "未找到对应的下载文件记录".to_string())?;
      platform::reveal_path_in_file_manager(&path)
    }
    #[cfg(not(desktop))]
    {
      let _ = download_id;
      Err("当前平台不支持打开本地文件夹".to_string())
    }
  }

  #[allow(clippy::too_many_arguments)]
  pub async fn update_app_settings(
    self: &Arc<Self>,
    app: &AppHandle,
    minimize_to_tray: bool,
    prevent_sleep: Option<bool>,
    raw_shortcut: &str,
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
    let shortcut = raw_shortcut.trim().to_string();
    if shortcut.chars().count() > 80 {
      return Err("全局快捷键长度过长".to_string());
    }

    #[cfg(desktop)]
    let download_directory = download_directory
      .map(|raw| {
        if raw.is_empty() {
          return Ok(None);
        }
        let path = PathBuf::from(raw);
        if !path.is_absolute() || !path.is_dir() {
          return Err("下载目录不可用，请重新选择".to_string());
        }
        Ok(Some(path))
      })
      .transpose()?;
    #[cfg(not(desktop))]
    let _ = download_directory;

    let validated_custom_data = if let Some(raw_data) = reply_sound_custom_data_url {
      let trimmed = raw_data.trim().to_string();
      if trimmed.is_empty() {
        None
      } else if !trimmed.starts_with("data:audio/") {
        return Err("自定义通知音格式不支持，请选择常见音频文件".to_string());
      } else if trimmed.len() > 2_900_000 {
        return Err("自定义通知音文件过大，请选择 2MB 以内的音频".to_string());
      } else {
        Some(trimmed)
      }
    } else {
      None
    };

    let validated_custom_name = reply_sound_custom_name
      .map(|s| s.trim().chars().take(120).collect::<String>())
      .filter(|s| !s.is_empty());

    #[cfg(desktop)]
    let (global_shortcut_active, global_shortcut_error) = {
      let (old_shortcut, old_active) = {
        let locked = self.inner.lock().await;
        (
          locked.store.settings.global_shortcut.clone(),
          locked.global_shortcut_active,
        )
      };
      match Self::apply_global_shortcut_on(app, &shortcut).await {
        Ok(active) => (active, None),
        Err(err) => {
          if old_active && !old_shortcut.trim().is_empty() {
            let _ = Self::apply_global_shortcut_on(app, &old_shortcut).await;
          }
          return Err(err);
        }
      }
    };

    #[cfg(not(desktop))]
    let (global_shortcut_active, global_shortcut_error) = {
      let _ = app;
      (false, None)
    };

    // Izin notifikasi jujur: mengaktifkan popup saat izin ditolak
    // adalah error, switch tidak disimpan seolah aktif.
    if reply_notification_enabled == Some(true) {
      let app_perm = app.clone();
      let granted = tokio::task::spawn_blocking(move || {
        use tauri_plugin_notification::{NotificationExt, PermissionState};
        let notif = app_perm.notification();
        let mut perm = notif.permission_state().unwrap_or(PermissionState::Denied);
        if matches!(perm, PermissionState::Prompt | PermissionState::PromptWithRationale) {
          perm = notif.request_permission().unwrap_or(PermissionState::Denied);
        }
        perm == PermissionState::Granted
      })
      .await
      .unwrap_or(false);
      if !granted {
        return Err("Izin notifikasi belum diberikan; aktifkan di pengaturan sistem".to_string());
      }
    }

    let next_auto_approve = auto_approve.unwrap_or_else(|| self.auto_approve.load(Ordering::SeqCst));

    let (snap, warm_labels, suspended_labels, should_trigger_prewarm) = {
      let mut locked = self.inner.lock().await;
      let previous = locked.store.settings.clone();
      let next_prevent_sleep = prevent_sleep.unwrap_or(previous.prevent_sleep);
      let next_shared_ip_warning = shared_ip_warning_enabled.unwrap_or(previous.shared_ip_warning_enabled);
      let next_max_warm = max_warm_desktop_views
        .map(normalize_max_warm_desktop_views)
        .unwrap_or_else(|| normalize_max_warm_desktop_views(previous.max_warm_desktop_views));
      let next_idle_reclaim = idle_reclaim_mins
        .map(normalize_idle_reclaim_mins)
        .unwrap_or_else(|| normalize_idle_reclaim_mins(previous.idle_reclaim_mins));
      let next_interval = silent_sync_interval_mins
        .map(|v| v.min(120))
        .unwrap_or(previous.silent_sync_interval_mins);
      let next_protocol = enable_protocol_transport.unwrap_or(previous.enable_protocol_transport);
      let next_ui_zoom = ui_zoom_percent
        .map(normalize_ui_zoom_percent)
        .unwrap_or_else(|| normalize_ui_zoom_percent(previous.ui_zoom_percent));
      let next_reply_notif =
        reply_notification_enabled.unwrap_or(previous.reply_notification_enabled);
      let next_reply_sound = reply_sound_enabled.unwrap_or(previous.reply_sound_enabled);
      let next_reply_preset = reply_sound_preset
        .as_deref()
        .map(normalize_reply_sound_preset)
        .unwrap_or_else(|| normalize_reply_sound_preset(&previous.reply_sound_preset));
      let next_reply_volume = reply_sound_volume
        .map(|v| v.min(100))
        .unwrap_or(previous.reply_sound_volume);
      let (next_custom_name, next_custom_data) = if clear_reply_sound_custom.unwrap_or(false) {
        (None, None)
      } else if let Some(data_url) = validated_custom_data {
        let cname = validated_custom_name
          .or_else(|| previous.reply_sound_custom_name.clone())
          .or_else(|| Some("自定义通知音".to_string()));
        (cname, Some(data_url))
      } else {
        (
          previous.reply_sound_custom_name.clone(),
          previous.reply_sound_custom_data_url.clone(),
        )
      };
      let next_notify_bg_only =
        notify_only_when_background.unwrap_or(previous.notify_only_when_background);
      if let Some(eng) = translation_engine
        .as_deref()
        .map(str::trim)
        .filter(|s| matches!(*s, "free" | "muse_side_chat"))
      {
        locked.store.settings.translation_engine = eng.to_string();
      }
      if let Some(lang) = translation_target_lang
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
      {
        locked.store.settings.translation_target_lang = lang.chars().take(24).collect();
      }
      if let Some(lang2) = translation_secondary_lang
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
      {
        locked.store.settings.translation_secondary_lang = lang2.chars().take(24).collect();
      }
      if let Some(uuids) = translation_muse_uuids {
        locked.store.settings.translation_muse_uuids = uuids
          .into_iter()
          .map(|s| s.trim().to_ascii_lowercase())
          .filter(|s| !s.is_empty())
          .collect();
      }
      if let Some(v) = muse_video_auto_switch_enabled {
        locked.store.settings.muse_video_auto_switch_enabled = v;
      }
      if let Some(v) = muse_direct_include_history {
        locked.store.settings.muse_direct_include_history = v;
      }
      if let Some(sc) = muse_video_switch_scope
        .as_deref()
        .map(str::trim)
        .filter(|s| matches!(*s, "same_group" | "specific_group" | "all"))
      {
        locked.store.settings.muse_video_switch_scope = sc.to_string();
      }
      if let Some(raw_group) = muse_video_switch_group {
        locked.store.settings.muse_video_switch_group =
          crate::storage::normalize_account_group_name(&raw_group);
      }
      if let Some(hours) = muse_video_cooldown_hours {
        locked.store.settings.muse_video_cooldown_hours = hours.clamp(1, 168);
      }
      if let Some(max_sw) = muse_video_max_switches {
        locked.store.settings.muse_video_max_switches = max_sw.clamp(1, 10);
      }
      locked.store.settings.minimize_to_tray = minimize_to_tray;
      locked.store.settings.prevent_sleep = next_prevent_sleep;
      locked.store.settings.global_shortcut = shortcut;
      locked.store.settings.auto_approve = next_auto_approve;
      locked.store.settings.shared_ip_warning_enabled = next_shared_ip_warning;
      locked.store.settings.max_warm_desktop_views = next_max_warm;
      locked.store.settings.idle_reclaim_mins = next_idle_reclaim;
      locked.store.settings.silent_sync_interval_mins = next_interval;
      locked.store.settings.enable_protocol_transport = next_protocol;
      locked.store.settings.ui_zoom_percent = next_ui_zoom;
      locked.store.settings.reply_notification_enabled = next_reply_notif;
      locked.store.settings.reply_sound_enabled = next_reply_sound;
      locked.store.settings.reply_sound_preset = next_reply_preset;
      locked.store.settings.reply_sound_volume = next_reply_volume;
      locked.store.settings.reply_sound_custom_name = next_custom_name;
      locked.store.settings.reply_sound_custom_data_url = next_custom_data;
      locked.store.settings.notify_only_when_background = next_notify_bg_only;
      #[cfg(desktop)]
      if let Some(directory) = download_directory {
        locked.store.settings.download_directory = directory;
      }
      if let Err(err) = locked.persist_metadata() {
        locked.store.settings = previous;
        return Err(err);
      }
      #[cfg(desktop)]
      {
        *self.download_directory.write().unwrap() = locked.store.settings.download_directory.clone();
      }
      self.mark_store_dirty();
      #[cfg(desktop)]
      if next_max_warm < previous.max_warm_desktop_views {
        Self::evict_warm_pool_if_needed(app, &mut locked, None, next_max_warm as usize);
      }
      self.minimize_to_tray.store(minimize_to_tray, Ordering::SeqCst);
      #[cfg(desktop)]
      crate::platform::set_prevent_sleep(next_prevent_sleep);
      self.auto_approve.store(next_auto_approve, Ordering::SeqCst);
      self.ui_zoom_percent.store(next_ui_zoom, Ordering::SeqCst);
      locked.global_shortcut_active = global_shortcut_active;
      locked.global_shortcut_error = global_shortcut_error;
      #[cfg(desktop)]
      let (labels, suspended_labels) = {
        let labels = locked
          .warm_pool
          .values()
          .map(|e| e.webview_label.clone())
          .collect::<Vec<_>>();
        let suspended = locked
          .warm_pool
          .values()
          .filter(|e| e.suspended.load(Ordering::SeqCst))
          .map(|e| e.webview_label.clone())
          .collect::<std::collections::HashSet<_>>();
        (labels, suspended)
      };
      #[cfg(not(desktop))]
      let (labels, suspended_labels): (Vec<String>, std::collections::HashSet<String>) =
        (Vec::new(), std::collections::HashSet::new());
      (
        Self::snapshot_from_locked(&locked),
        labels,
        suspended_labels,
        next_max_warm > previous.max_warm_desktop_views,
      )
    };

    #[cfg(desktop)]
    {
      let sync_js = format!(
        "(() => {{ try {{ window.__musehubAutoApprove = {}; if (typeof window.__musehubSyncAutoApproveWatcher === 'function') window.__musehubSyncAutoApproveWatcher(); if (window.__musehubAutoApprove && typeof window.__musehubScanAutoApprove === 'function') window.__musehubScanAutoApprove(); }} catch (_) {{}} }})()",
        if next_auto_approve { "true" } else { "false" }
      );
      for (label, wv) in app.webviews() {
        if label == "manager" || suspended_labels.contains(&label) {
          continue;
        }
        let _ = wv.eval(&sync_js);
      }
      Self::apply_ui_zoom_to_webviews(app, snap.settings.ui_zoom_percent, &warm_labels);
      if should_trigger_prewarm {
        let mgr_prewarm = Arc::clone(self);
        let app_prewarm = app.clone();
        tauri::async_runtime::spawn(async move {
          mgr_prewarm.prewarm_next_cold_account(&app_prewarm).await;
        });
      }
    }
    #[cfg(not(desktop))]
    {
      Self::apply_ui_zoom_to_webviews(app, snap.settings.ui_zoom_percent, &warm_labels);
      let _ = (warm_labels, suspended_labels, should_trigger_prewarm);
    }

    Ok(snap)
  }
}

const VIDEO_WINDOW_24H_MS: u64 = 86_400_000;
const VIDEO_WINDOW_7D_MS: u64 = 7 * 86_400_000;

pub(crate) fn prune_video_timestamps(raw: &[u64], now: u64) -> Vec<u64> {
  let cutoff = now.saturating_sub(VIDEO_WINDOW_7D_MS);
  let max_ts = now.saturating_add(60_000);
  let mut out: Vec<u64> = raw
    .iter()
    .copied()
    .filter(|&ts| ts > cutoff && ts <= max_ts)
    .collect();
  out.sort_unstable();
  if out.len() > 256 {
    let drop_n = out.len() - 256;
    out.drain(0..drop_n);
  }
  out
}

pub(crate) fn video_24h_stats(vts: &[u64], now: u64) -> (usize, Option<u64>) {
  let cutoff = now.saturating_sub(VIDEO_WINDOW_24H_MS);
  let mut count = 0usize;
  let mut oldest: Option<u64> = None;
  for &ts in vts {
    if ts > cutoff {
      count += 1;
      oldest = Some(match oldest {
        Some(prev) => prev.min(ts),
        None => ts,
      });
    }
  }
  (count, oldest)
}

fn sanitize_video_cooldown_reason(raw: &str) -> Option<String> {
  let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
  if collapsed.is_empty() {
    return None;
  }
  let mut truncated = String::new();
  for (idx, ch) in collapsed.chars().enumerate() {
    if idx >= 160 {
      truncated.push('…');
      break;
    }
    truncated.push(ch);
  }
  Some(truncated)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
  let y = year - i64::from(month <= 2);
  let era = if y >= 0 { y } else { y - 399 } / 400;
  let yoe = y - era * 400;
  let m = month + if month > 2 { -3 } else { 9 };
  let doy = (153 * m + 2) / 5 + day - 1;
  let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
  era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
  let z = days + 719_468;
  let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
  let doe = z - era * 146_097;
  let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
  let y = yoe + era * 400;
  let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
  let mp = (5 * doy + 2) / 153;
  let d = doy - (153 * mp + 2) / 5 + 1;
  let m = mp + if mp < 10 { 3 } else { -9 };
  (y + i64::from(m <= 2), m as u32, d as u32)
}

fn parse_en_month(tok: &str) -> Option<u32> {
  let low = tok.trim_end_matches([',', '.']).to_ascii_lowercase();
  match low.as_str() {
    "jan" | "january" => Some(1),
    "feb" | "february" => Some(2),
    "mar" | "march" => Some(3),
    "apr" | "april" => Some(4),
    "may" => Some(5),
    "jun" | "june" => Some(6),
    "jul" | "july" => Some(7),
    "aug" | "august" => Some(8),
    "sep" | "sept" | "september" => Some(9),
    "oct" | "october" => Some(10),
    "nov" | "november" => Some(11),
    "dec" | "december" => Some(12),
    _ => None,
  }
}

fn extract_first_u64(s: &str) -> Option<u64> {
  let digits: String = s
    .chars()
    .skip_while(|c| !c.is_ascii_digit())
    .take_while(|c| c.is_ascii_digit())
    .collect();
  digits.parse::<u64>().ok()
}

pub(crate) fn parse_muse_weekly_reset_ms(plan_subtext: Option<&str>, now: u64) -> Option<u64> {
  let text = plan_subtext?.trim();
  if text.is_empty() {
    return None;
  }
  let low = text.to_ascii_lowercase();
  // Relative reset strings produced by format_muse_reset_epoch ("约 N 天后重置", etc.)
  if text.contains("天后") || low.contains("day") {
    if let Some(n) = extract_first_u64(text) {
      if (1..=30).contains(&n) {
        return Some(now.saturating_add(n * 86_400_000));
      }
    }
  }
  if text.contains("小时后") || low.contains("hour") {
    if let Some(n) = extract_first_u64(text) {
      if (1..=168).contains(&n) {
        return Some(now.saturating_add(n * 3_600_000));
      }
    }
  }
  if text.contains("分钟后") || low.contains("minute") {
    if let Some(n) = extract_first_u64(text) {
      if (1..=1440).contains(&n) {
        return Some(now.saturating_add(n * 60_000));
      }
    }
  }
  // Calendar date strings: "2026-12-29", "12月29日", "Dec 29", "Dec 29, 2026"
  let now_days = (now / 86_400_000) as i64;
  let (cur_year, _, _) = civil_from_days(now_days);
  let mut parsed_ymd: Option<(i64, u32, u32)> = None;

  // ISO-like YYYY-MM-DD / YYYY/MM/DD
  for token in text.split(|c: char| c.is_whitespace() || c == '·' || c == '（' || c == '(') {
    let t = token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '/');
    let sep = if t.contains('-') {
      Some('-')
    } else if t.contains('/') {
      Some('/')
    } else {
      None
    };
    if let Some(ch) = sep {
      let parts: Vec<&str> = t.split(ch).collect();
      if parts.len() == 3 {
        if let (Ok(y), Ok(m), Ok(d)) = (
          parts[0].parse::<i64>(),
          parts[1].parse::<u32>(),
          parts[2].parse::<u32>(),
        ) {
          if (2020..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
            parsed_ymd = Some((y, m, d));
            break;
          }
        }
      }
    }
  }

  // Chinese "12月29日"
  if parsed_ymd.is_none() {
    if let Some(m_idx) = text.find('月') {
      let m_part: String = text[..m_idx]
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
      let after = &text[m_idx + '月'.len_utf8()..];
      let d_part: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
      if let (Ok(m), Ok(d)) = (m_part.parse::<u32>(), d_part.parse::<u32>()) {
        if (1..=12).contains(&m) && (1..=31).contains(&d) {
          parsed_ymd = Some((cur_year, m, d));
        }
      }
    }
  }

  // English "Dec 29" / "Dec 29, 2026"
  if parsed_ymd.is_none() {
    let toks: Vec<&str> = text
      .split(|c: char| c.is_whitespace() || c == ',' || c == '·')
      .filter(|t| !t.is_empty())
      .collect();
    for i in 0..toks.len() {
      if let Some(m) = parse_en_month(toks[i]) {
        if let Some(d_tok) = toks.get(i + 1) {
          if let Ok(d) = d_tok.trim_end_matches([',', '.']).parse::<u32>() {
            if (1..=31).contains(&d) {
              let y = toks
                .get(i + 2)
                .and_then(|s| s.trim_end_matches([',', '.']).parse::<i64>().ok())
                .filter(|y| (2020..=2100).contains(y))
                .unwrap_or(cur_year);
              parsed_ymd = Some((y, m, d));
              break;
            }
          }
        }
      }
    }
  }

  let (mut y, m, d) = parsed_ymd?;
  let mut target_days = days_from_civil(y, i64::from(m), i64::from(d));
  if target_days < now_days - 1 && !text.contains(&y.to_string()) {
    y += 1;
    target_days = days_from_civil(y, i64::from(m), i64::from(d));
  }
  let target_ms = (target_days.max(0) as u64).saturating_mul(86_400_000);
  if target_ms > now {
    Some(target_ms)
  } else {
    None
  }
}


fn redact_capture_string(raw: &str) -> String {
  let mut out = raw.to_string();
  for marker in [
    "bearer ",
    "cookie:",
    "cookie=",
    "set-cookie:",
    "authorization:",
    "token=",
    "access_token=",
    "refresh_token=",
    "api_key=",
    "apikey=",
    "password=",
    "secret=",
  ] {
    let lower = out.to_ascii_lowercase();
    if let Some(idx) = lower.find(marker) {
      let end = out[idx + marker.len()..]
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ';' | '&' | ','))
        .map(|rel| idx + marker.len() + rel)
        .unwrap_or(out.len());
      out.replace_range(idx + marker.len()..end, "***REDACTED***");
    }
  }
  // JWT tiga segmen base64url.
  if out.matches('.').count() == 2
    && out.len() > 40
    && out
      .chars()
      .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
  {
    return "***REDACTED***".to_string();
  }
  if out.chars().count() > 4_000 {
    out = out.chars().take(4_000).collect();
  }
  out
}

fn redact_capture_value(value: &mut serde_json::Value) {
  match value {
    serde_json::Value::Object(map) => {
      for (key, child) in map.iter_mut() {
        let k = key.to_ascii_lowercase();
        if k.contains("cookie")
          || k.contains("token")
          || k.contains("password")
          || k.contains("secret")
          || k.contains("authorization")
          || k.contains("credential")
          || k == "apikey"
          || k == "api_key"
        {
          *child = serde_json::Value::String("***REDACTED***".to_string());
        } else {
          redact_capture_value(child);
        }
      }
    }
    serde_json::Value::Array(items) => {
      items.truncate(200);
      for child in items {
        redact_capture_value(child);
      }
    }
    serde_json::Value::String(text) => {
      *text = redact_capture_string(text);
    }
    _ => {}
  }
}

/// Buang field sensitif rekursif dari payload backup (ekspor & pulih).
/// Selain cookie/token/password/secret: sesi, email, URL profil,
/// kuota, path lokal, approval/task tertunda, dan pengaturan khusus
/// perangkat tidak ikut backup.
fn backup_strip_sensitive(value: &mut serde_json::Value) {
  match value {
    serde_json::Value::Object(map) => {
      map.retain(|key, _| {
        let k = key.to_ascii_lowercase();
        !(k.contains("cookie")
          || k.contains("token")
          || k.contains("password")
          || k.contains("secret")
          || k.contains("credential")
          || k.contains("session")
          || matches!(
            k.as_str(),
            "authstate"
              | "authupdatedatms"
              | "threadurl"
              | "threadbindings"
              | "lastremoteeventid"
              | "accountemail"
              | "avatarurl"
              | "profileavatarurl"
              | "backgroundurl"
              | "quotatext"
              | "quotapercent"
              | "quotadetail"
              | "quotasyncedatms"
              | "videoquotacooldownuntilms"
              | "videoquotacooldownkind"
              | "videoquotacooldownreason"
              | "videoquotastreak"
              | "videocompletedtimestampsms"
              | "videoobserveddailycap"
              | "localpath"
              | "syncblobsha256"
              | "pendingapproval"
              | "task"
              | "remoteid"
              | "autoapprove"
              | "downloaddirectory"
              | "replysoundcustomdataurl"
              | "replysoundcustomname"
              | "useravatarurl"
              | "translationmuseuuids"
              | "authorization"
              | "apikey"
              | "api_key"
              | "privatekey"
              | "otp"
              | "pin"
          ))
      });
      for child in map.values_mut() {
        backup_strip_sensitive(child);
      }
    }
    serde_json::Value::Array(items) => {
      for child in items {
        backup_strip_sensitive(child);
      }
    }
    _ => {}
  }
}

struct BackupPayload {
  exported_at_ms: Option<u64>,
  accounts: Vec<AccountRecord>,
  group_chats: Vec<GroupChatRecord>,
  direct_chats: Vec<DirectChatRecord>,
  prompt_templates: Vec<PromptTemplate>,
  notes: Vec<NoteRecord>,
  settings: Option<AppSettings>,
}

fn cap_chars(text: &mut String, max: usize) {
  if text.chars().count() > max {
    *text = text.chars().take(max).collect();
  }
}

fn sanitize_backup_media(media: &mut [GroupMediaAttachment]) {
  for item in media.iter_mut() {
    cap_chars(&mut item.kind, 32);
    if !matches!(item.kind.as_str(), "image" | "video" | "audio" | "document" | "file") {
      item.kind = "file".to_string();
    }
    // URL media hanya HTTPS; data URL besar/path lokal dibuang.
    if !item.url.starts_with("https://") || item.url.len() > 2_048 {
      item.url.clear();
    }
    if let Some(name) = &mut item.name {
      cap_chars(name, 255);
    }
    if let Some(mime) = &mut item.mime_type {
      cap_chars(mime, 128);
    }
    // localPath sudah distrip; pastikan tidak ada yang lolos.
    item.local_path = None;
    item.sync_blob_sha256 = None;
    if let Some(preview) = &mut item.text_preview {
      if preview.trim_start().starts_with("本地大文件路径：") {
        item.text_preview = None;
      } else {
        cap_chars(preview, 16_384);
      }
    }
    if item.size_bytes.is_some_and(|n| n > 200 * 1024 * 1024) {
      item.size_bytes = None;
    }
  }
}

fn sanitize_backup_messages(messages: &mut Vec<GroupChatMessage>) {
  let mut seen = HashSet::new();
  messages.retain(|m| !m.id.trim().is_empty() && m.id.len() <= 128 && seen.insert(m.id.clone()));
  messages.truncate(2_000);
  for message in messages.iter_mut() {
    cap_chars(&mut message.content, 100_000);
    cap_chars(&mut message.sender_name, 80);
    if !matches!(message.role.as_str(), "user" | "assistant" | "system") {
      message.role = "assistant".to_string();
    }
    // Parsial/tertunda hasil restore bukan Done.
    if matches!(
      message.status,
      GroupReplyStatus::Queued
        | GroupReplyStatus::Sending
        | GroupReplyStatus::Streaming
        | GroupReplyStatus::WaitingApproval
    ) {
      message.status = GroupReplyStatus::Error;
      message
        .error
        .get_or_insert_with(|| "Dipulihkan dari backup sebelum selesai".to_string());
    }
    message.pending_approval = None;
    message.task = None;
    message.remote_id = None;
    message.stage_label = None;
    message.media.truncate(10);
    sanitize_backup_media(&mut message.media);
    message.targets.retain(|k| k.provider_id.is_muse() && normalize_uuid(&k.uuid).is_some());
    message.targets.truncate(30);
    if let Some(sender) = &message.sender {
      if !sender.provider_id.is_muse() || normalize_uuid(&sender.uuid).is_none() {
        message.sender = None;
      }
    }
    message.note_actions.truncate(20);
  }
}

/// Dekripsi + validasi format backup. Kata sandi salah/berkas rusak =
/// MH-BACKUP-01, isi tidak valid = MH-BACKUP-02. Akun non-Muse dibuang,
/// status login/kuota dibersihkan karena sesi tidak ikut backup.
fn parse_backup_payload(content: &str, password: &str) -> Result<BackupPayload, String> {
  if content.len() > 25 * 1024 * 1024 || password.is_empty() || password.chars().count() > 1_024 {
    return Err("MH-BACKUP-01".to_string());
  }
  let plain = crate::secure::decrypt_with_password(password, content)?;
  let mut value: serde_json::Value =
    serde_json::from_str(&plain).map_err(|_| "MH-BACKUP-02".to_string())?;
  if !value.is_object() {
    return Err("MH-BACKUP-02".to_string());
  }
  backup_strip_sensitive(&mut value);
  fn take<T: serde::de::DeserializeOwned>(
    value: &mut serde_json::Value,
    key: &str,
  ) -> Result<Vec<T>, String> {
    match value.get_mut(key) {
      None => Ok(Vec::new()),
      Some(v) => serde_json::from_value(std::mem::take(v))
        .map_err(|_| "MH-BACKUP-02".to_string()),
    }
  }
  let exported_at_ms = value.get("exportedAtMs").and_then(|v| v.as_u64());
  let mut settings: Option<AppSettings> = match value.get_mut("settings") {
    None => None,
    Some(v) => Some(
      serde_json::from_value(std::mem::take(v)).map_err(|_| "MH-BACKUP-02".to_string())?,
    ),
  };
  if let Some(settings) = &mut settings {
    // Pengaturan khusus perangkat tidak berpindah lewat backup dan
    // semua nilai di-clamp seperti jalur update settings.
    settings.auto_approve = false;
    settings.download_directory = None;
    settings.reply_sound_custom_data_url = None;
    settings.reply_sound_custom_name = None;
    settings.user_avatar_url = None;
    settings.translation_muse_uuids.clear();
    settings.ui_zoom_percent = normalize_ui_zoom_percent(settings.ui_zoom_percent);
    settings.max_warm_desktop_views =
      normalize_max_warm_desktop_views(settings.max_warm_desktop_views);
    settings.idle_reclaim_mins = normalize_idle_reclaim_mins(settings.idle_reclaim_mins);
    settings.silent_sync_interval_mins = settings.silent_sync_interval_mins.min(120);
    settings.reply_sound_preset = normalize_reply_sound_preset(&settings.reply_sound_preset);
    settings.reply_sound_volume = settings.reply_sound_volume.min(100);
    cap_chars(&mut settings.global_shortcut, 80);
    cap_chars(&mut settings.translation_engine, 32);
    if !matches!(settings.translation_engine.as_str(), "free" | "muse_side_chat") {
      settings.translation_engine = "free".to_string();
    }
    cap_chars(&mut settings.translation_target_lang, 24);
    cap_chars(&mut settings.translation_secondary_lang, 24);
    settings.provider_order.truncate(16);
    settings.muse_video_cooldown_hours = settings.muse_video_cooldown_hours.clamp(1, 168);
    settings.muse_video_max_switches = settings.muse_video_max_switches.clamp(1, 10);
    if let Some(group) = &settings.muse_video_switch_group {
      settings.muse_video_switch_group =
        crate::storage::normalize_account_group_name(group);
    }
  }
  let mut accounts: Vec<AccountRecord> = take(&mut value, "accounts")?;
  if accounts.len() > 100 {
    return Err("MH-BACKUP-02".to_string());
  }
  accounts.retain(|a| a.provider_id.is_muse() && normalize_uuid(&a.uuid).is_some());
  {
    let mut seen = HashSet::new();
    accounts.retain(|a| seen.insert(a.uuid.clone()));
  }
  for account in &mut accounts {
    account.uuid = normalize_uuid(&account.uuid).unwrap_or_else(|| account.uuid.clone());
    cap_chars(&mut account.alias, 80);
    if account.alias.trim().is_empty() {
      account.alias = "Akun pulihan".to_string();
    }
    account.account_email = None;
    account.group_name = account
      .group_name
      .as_deref()
      .and_then(crate::storage::normalize_account_group_name);
    account.timezone = account
      .timezone
      .take()
      .map(|mut tz| {
        cap_chars(&mut tz, 64);
        tz
      })
      .filter(|tz| !tz.trim().is_empty());
    account.avatar_url = None;
    account.profile_avatar_url = None;
    account.background_url = None;
    account.role = account.role.take().map(|mut r| {
      cap_chars(&mut r, 64);
      r
    });
    account.auth_state = AuthState::LoggedOut;
    account.auth_updated_at_ms = 0;
    account.quota_text = None;
    account.quota_percent = None;
    account.quota_detail = None;
    account.quota_synced_at_ms = None;
    account.cookie_expires_at_ms = None;
    account.cookie_session_only = false;
    account.video_quota_cooldown_until_ms = None;
    account.video_quota_cooldown_kind = None;
    account.video_quota_cooldown_reason = None;
    account.video_quota_streak = 0;
    account.video_completed_timestamps_ms.clear();
    account.video_observed_daily_cap = None;
  }
  let account_uuids: HashSet<String> = accounts.iter().map(|a| a.uuid.clone()).collect();
  let mut group_chats: Vec<GroupChatRecord> = take(&mut value, "groupChats")?;
  let mut direct_chats: Vec<DirectChatRecord> = take(&mut value, "directChats")?;
  if group_chats.len() > 200 || direct_chats.len() > 200 {
    return Err("MH-BACKUP-02".to_string());
  }
  {
    let mut seen = HashSet::new();
    group_chats.retain(|g| !g.id.trim().is_empty() && g.id.len() <= 128 && seen.insert(g.id.clone()));
    let mut seen_direct = HashSet::new();
    direct_chats.retain(|c| {
      normalize_uuid(&c.account_uuid).is_some() && seen_direct.insert(c.account_uuid.clone())
    });
  }
  let mut total_messages = 0usize;
  for group in &mut group_chats {
    cap_chars(&mut group.name, 120);
    cap_chars(&mut group.shared_context, 20_000);
    group.members.retain(|k| {
      k.provider_id.is_muse()
        && normalize_uuid(&k.uuid).is_some()
        && account_uuids.contains(&k.uuid)
    });
    {
      let mut seen = HashSet::new();
      group.members.retain(|k| seen.insert(k.uuid.clone()));
    }
    group.members.truncate(30);
    group.member_roles.retain(|r| group.members.contains(&r.member));
    group.thread_bindings.clear();
    if group
      .commander
      .as_ref()
      .is_some_and(|c| !group.members.contains(c))
    {
      group.commander = group.members.first().cloned();
    }
    group.max_relay_hops = group.max_relay_hops.min(MAX_GROUP_RELAY_HOPS);
    group.max_revisits_per_member = group.max_revisits_per_member.min(10);
    group.shared_skills.truncate(20);
    group.task_cards.truncate(100);
    group.relay_templates.truncate(50);
    sanitize_backup_messages(&mut group.messages);
    total_messages += group.messages.len();
  }
  for chat in &mut direct_chats {
    chat.thread_url = None;
    chat.last_remote_event_id = None;
    chat.archived_topics.truncate(30);
    sanitize_backup_messages(&mut chat.messages);
    total_messages += chat.messages.len();
    for topic in &mut chat.archived_topics {
      topic.thread_url = None;
      topic.last_remote_event_id = None;
      cap_chars(&mut topic.title, 120);
      sanitize_backup_messages(&mut topic.messages);
      total_messages += topic.messages.len();
    }
  }
  if total_messages > 20_000 {
    return Err("MH-BACKUP-02".to_string());
  }
  let mut prompt_templates: Vec<PromptTemplate> = take(&mut value, "promptTemplates")?;
  let mut notes: Vec<NoteRecord> = take(&mut value, "notes")?;
  if prompt_templates.len() > 200 || notes.len() > 1_000 {
    return Err("MH-BACKUP-02".to_string());
  }
  {
    let mut seen = HashSet::new();
    prompt_templates.retain(|t| !t.id.trim().is_empty() && seen.insert(t.id.clone()));
    let mut seen_notes = HashSet::new();
    notes.retain(|n| !n.id.trim().is_empty() && seen_notes.insert(n.id.clone()));
  }
  for template in &mut prompt_templates {
    cap_chars(&mut template.shortcut, 64);
    cap_chars(&mut template.title, 120);
    cap_chars(&mut template.content, 20_000);
  }
  for note in &mut notes {
    cap_chars(&mut note.title, 200);
    cap_chars(&mut note.content, 100_000);
    note.tags.truncate(20);
  }
  Ok(BackupPayload {
    exported_at_ms,
    accounts,
    group_chats,
    direct_chats,
    prompt_templates,
    notes,
    settings,
  })
}

/// Terapkan payload backup ke store. Timpa mengganti koleksi; gabung
/// menambah yang belum ada dan menggabung pesan per id. Mengembalikan
/// kunci akun yang profile/vault-nya wajib dibersihkan sebelum akun
/// dibuka (pending_cleanup tidak pernah dikosongkan di sini).
fn apply_backup_payload(
  store: &mut AccountsStoreFile,
  payload: BackupPayload,
  timpa: bool,
) -> Vec<AccountKey> {
  let mut cleanup: Vec<AccountKey> = Vec::new();
  let mut push_cleanup = |key: AccountKey, cleanup: &mut Vec<AccountKey>| {
    if !cleanup.contains(&key) {
      cleanup.push(key);
    }
  };
  if timpa {
    for account in &store.accounts {
      push_cleanup(
        AccountKey {
          provider_id: account.provider_id.clone(),
          uuid: account.uuid.clone(),
        },
        &mut cleanup,
      );
    }
    for account in &payload.accounts {
      push_cleanup(
        AccountKey {
          provider_id: account.provider_id.clone(),
          uuid: account.uuid.clone(),
        },
        &mut cleanup,
      );
    }
    store.accounts = payload.accounts;
    store.group_chats = payload.group_chats;
    store.direct_chats = payload.direct_chats;
    store.prompt_templates = payload.prompt_templates;
    store.notes = payload.notes;
    if let Some(settings) = payload.settings {
      store.settings = settings;
    }
    // Reset khusus perangkat berlaku semua mode, termasuk bila
    // payload tidak membawa settings.
    store.settings.auto_approve = false;
    store.settings.download_directory = None;
    store.last_committed = None;
    for key in &cleanup {
      if !store.pending_cleanup.contains(key) {
        store.pending_cleanup.push(key.clone());
      }
    }
    return cleanup;
  }
  // Gabung: settings lokal dipertahankan kecuali reset khusus
  // perangkat yang selalu berlaku.
  store.settings.auto_approve = false;
  store.settings.download_directory = None;
  for account in payload.accounts {
    if !store.accounts.iter().any(|a| a.uuid == account.uuid) {
      push_cleanup(
        AccountKey {
          provider_id: account.provider_id.clone(),
          uuid: account.uuid.clone(),
        },
        &mut cleanup,
      );
      store.accounts.push(account);
    }
  }
  // Gabung pesan per id lalu urut created_at (stabil untuk seri);
  // topik arsip direct ikut digabung, bukan dibuang.
  fn merge_messages(
    existing: &mut Vec<GroupChatMessage>,
    incoming: Vec<GroupChatMessage>,
  ) {
    for message in incoming {
      if !existing.iter().any(|m| m.id == message.id) {
        existing.push(message);
      }
    }
    existing.sort_by_key(|m| m.created_at_ms);
  }
  for group in payload.group_chats {
    match store.group_chats.iter_mut().find(|g| g.id == group.id) {
      None => store.group_chats.push(group),
      Some(existing) => merge_messages(&mut existing.messages, group.messages),
    }
  }
  for chat in payload.direct_chats {
    match store
      .direct_chats
      .iter_mut()
      .find(|c| c.account_uuid == chat.account_uuid)
    {
      None => store.direct_chats.push(chat),
      Some(existing) => {
        merge_messages(&mut existing.messages, chat.messages);
        for topic in chat.archived_topics {
          match existing.archived_topics.iter_mut().find(|t| t.id == topic.id) {
            None => existing.archived_topics.push(topic),
            Some(existing_topic) => {
              merge_messages(&mut existing_topic.messages, topic.messages);
              existing_topic.updated_at_ms =
                existing_topic.updated_at_ms.max(topic.updated_at_ms);
            }
          }
        }
        existing
          .archived_topics
          .sort_by_key(|t| t.updated_at_ms);
      }
    }
  }
  for template in payload.prompt_templates {
    if !store.prompt_templates.iter().any(|t| t.id == template.id) {
      store.prompt_templates.push(template);
    }
  }
  for note in payload.notes {
    if !store.notes.iter().any(|n| n.id == note.id) {
      store.notes.push(note);
    }
  }
  for key in &cleanup {
    if !store.pending_cleanup.contains(key) {
      store.pending_cleanup.push(key.clone());
    }
  }
  cleanup
}

#[cfg(test)]
mod backup_tests {
  use super::*;

  fn sample_backup() -> String {
    let payload = serde_json::json!({
      "exportedAtMs": 123,
      "accounts": [{
        "providerId": "muse",
        "uuid": "11111111-1111-4111-8111-111111111111",
        "alias": "Cadangan",
        "createdAtMs": 1,
        "authState": "authenticated",
        "cookie": "rahasia",
        "quotaPercent": 88
      }],
      "groupChats": [{
        "id": "g1", "name": "Grup Contoh", "members": [],
        "messages": [{"id": "m1", "role": "assistant", "content": "",
          "status": "streaming", "threadUrl": "https://contoh.invalid/x"}]
      }],
      "directChats": [],
      "promptTemplates": [],
      "notes": [],
      "settings": {"autoApprove": true, "downloadDirectory": "/tmp/unduhan-lama"}
    });
    crate::secure::encrypt_with_password("kata-sandi-benar", &payload.to_string()).unwrap()
  }

  #[test]
  fn cookie_header_empty_hosts_is_empty_not_all_cookies() {
    let specs = vec![platform::ImportedCookieSpec {
      name: "session".to_string(),
      value: "rahasia".to_string(),
      domain: ".muse.ai".to_string(),
      path: "/".to_string(),
      secure: true,
      http_only: true,
      same_site: None,
      max_age_secs: None,
    }];
    assert_eq!(
      SessionManager::build_cookie_header_for_hosts(&specs, &[]),
      ""
    );
    assert_eq!(
      SessionManager::build_cookie_header_for_hosts(&specs, &["muse.ai".to_string()]),
      "session=rahasia"
    );
    assert_eq!(
      SessionManager::build_cookie_header_for_hosts(&specs, &["example.com".to_string()]),
      ""
    );
  }

  #[test]
  fn backup_roundtrip_wrong_password_and_merge() {
    let stored = sample_backup();
    assert!(!stored.contains("Cadangan"));
    assert_eq!(
      parse_backup_payload(&stored, "kata-sandi-salah").err().as_deref(),
      Some("MH-BACKUP-01")
    );
    let payload = parse_backup_payload(&stored, "kata-sandi-benar").unwrap();
    assert_eq!(payload.accounts.len(), 1);
    // Settings khusus perangkat tidak ikut berpindah.
    let settings = payload.settings.as_ref().unwrap();
    assert!(!settings.auto_approve);
    assert!(settings.download_directory.is_none());
    assert_eq!(payload.accounts[0].auth_state, AuthState::LoggedOut);
    assert_eq!(payload.accounts[0].quota_percent, None);
    assert_eq!(payload.group_chats[0].messages[0].status, GroupReplyStatus::Error);

    let mut store = AccountsStoreFile::default();
    store.settings.auto_approve = true;
    let cleanup = apply_backup_payload(&mut store, payload, false);
    assert_eq!(store.accounts.len(), 1);
    assert_eq!(store.group_chats.len(), 1);
    // Reset khusus perangkat berlaku juga mode gabung, dan akun
    // pulihan masuk pending_cleanup sampai profile lama dibersihkan.
    assert!(!store.settings.auto_approve);
    assert_eq!(cleanup.len(), 1);
    assert_eq!(store.pending_cleanup.len(), 1);
    // Gabung kedua kali tidak menduplikat.
    let payload = parse_backup_payload(&stored, "kata-sandi-benar").unwrap();
    apply_backup_payload(&mut store, payload, false);
    assert_eq!(store.accounts.len(), 1);
    assert_eq!(store.group_chats[0].messages.len(), 1);
    // Timpa mengganti isi lokal tanpa mengosongkan pending_cleanup.
    store.accounts.clear();
    let payload = parse_backup_payload(&stored, "kata-sandi-benar").unwrap();
    apply_backup_payload(&mut store, payload, true);
    assert_eq!(store.accounts.len(), 1);
    assert!(!store.pending_cleanup.is_empty());
  }
}
