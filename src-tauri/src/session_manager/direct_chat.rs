use super::*;



impl SessionManager {
  /// Status terminal tidak ditimpa update terlambat (mis. hasil
  /// dispatch lama tiba setelah cancel/retry). Retry/approval
  /// mereset status ke Sending lebih dulu, jadi tetap bisa jalan.
  pub(super) fn direct_reply_transition_allowed(
    prev: GroupReplyStatus,
    _next: GroupReplyStatus,
  ) -> bool {
    !matches!(
      prev,
      GroupReplyStatus::Done | GroupReplyStatus::Error | GroupReplyStatus::NeedsAuth
    )
  }

  pub(super) async fn finalize_cancelled_direct_reply(
    self: &Arc<Self>,
    app: &AppHandle,
    key: &AccountKey,
    msg_id: &str,
  ) -> ManagerSnapshot {
    let snap = {
      let mut locked = self.inner.lock().await;
      let mut changed = false;
      if let Some(chat) = locked.store.direct_chats.iter_mut().find(|c| {
        c.provider_id.as_ref() == Some(&key.provider_id)
          && c.account_uuid == key.uuid
      }) {
        if let Some(msg) = chat.messages.iter_mut().find(|m| m.id == msg_id) {
          if matches!(
            msg.status,
            GroupReplyStatus::Queued
              | GroupReplyStatus::Sending
              | GroupReplyStatus::Streaming
              | GroupReplyStatus::WaitingApproval
          ) {
            msg.stage_label = None;
            msg.pending_approval = None;
            // Dibatalkan = Error walau ada isi parsial (isi tetap
            // dipertahankan), bukan Done.
            msg.status = GroupReplyStatus::Error;
            // Sentinel cancelled yang sama dengan grup, persisten.
            msg.error = Some(super::group_chat::GROUP_STOPPED_ERROR.to_string());
            changed = true;
          }
        }
      }
      if changed {
        locked.persist_or_notify(MessageWrites::Only(msg_id));
      }
      Self::snapshot_from_locked(&locked)
    };
    self.emit_snapshot(app, &snap);
    snap
  }





  /// Batalkan semua turn direct akun ini (hapus/logout/clear).
  /// Hasil terlambat tidak ditulis karena dispatch memilih cabang
  /// cancel dan update_direct_reply menolak status terminal.
  pub(super) fn cancel_direct_turns_for_account(&self, key: &AccountKey) -> usize {
    let mut count = 0;
    if let Ok(mut map) = self.direct_inflight_cancels.lock() {
      let keys: Vec<_> = map
        .keys()
        .filter(|(pid, uuid, _)| pid == &key.provider_id && uuid == &key.uuid)
        .cloned()
        .collect();
      for k in keys {
        if let Some(tx) = map.remove(&k) {
          let _ = tx.send(());
          count += 1;
        }
      }
    }
    count
  }

  pub(super) fn cancel_all_direct_turns(&self) -> usize {
    let mut count = 0;
    if let Ok(mut map) = self.direct_inflight_cancels.lock() {
      for (_, tx) in map.drain() {
        let _ = tx.send(());
        count += 1;
      }
    }
    count
  }

  pub(super) fn uses_native_direct_stage(acc: &AccountRecord) -> bool {
    acc.provider_id.is_muse()
      && acc.auth_state == AuthState::Authenticated
      && acc.lightweight_chat
  }


  #[allow(dead_code)]
  pub(crate) async fn read_protocol_cookie_header_cached_for_key(
    &self,
    app: &AppHandle,
    key: &AccountKey,
    max_age_ms: u64,
  ) -> Result<String, String> {
    let base_key = base_account_key(key);
    let now = now_ms();
    if let Ok(cache) = self.windows_protocol_cookie_cache.lock() {
      if let Some((cached, ts)) = cache.get(&base_key).or_else(|| cache.get(key)) {
        if now.saturating_sub(*ts) < max_age_ms && !cached.trim().is_empty() {
          return Ok(cached.clone());
        }
      }
    }
    self.read_protocol_cookie_header_for_key(app, key).await
  }

  pub(crate) async fn read_protocol_cookie_header_no_spawn(
    &self,
    app: &AppHandle,
    key: &AccountKey,
  ) -> Result<String, String> {
    #[cfg(any(windows, target_os = "linux"))]
    {
      let base_key = base_account_key(key);
      let now = now_ms();
      if let Ok(cache) = self.windows_protocol_cookie_cache.lock() {
        if let Some((cached, ts)) = cache.get(&base_key).or_else(|| cache.get(key)) {
          if !cached.trim().is_empty() && now.saturating_sub(*ts) <= 300_000 {
            return Ok(cached.clone());
          }
        }
      }
      if let Some(spec) = resolve_provider(&key.provider_id) {
        let (in_warm_pool, profile_dir) = {
          let locked = self.inner.lock().await;
          (
            locked.warm_pool.contains_key(&base_key),
            locked.app_data_dir.join("profiles").join(&base_key.uuid),
          )
        };
        if in_warm_pool {
          if let Ok(specs) = self
            .read_windows_cookie_specs_for_hosts_with_spawn(
              app,
              &base_key,
              spec.cookie_hosts(),
              false,
            )
            .await
          {
            let hdr = specs
              .into_iter()
              .filter(|c| !c.name.trim().is_empty())
              .map(|c| format!("{}={}", c.name.trim(), c.value))
              .collect::<Vec<_>>()
              .join("; ");
            if !hdr.trim().is_empty() {
              if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
                cache.insert(base_key, (hdr.clone(), now_ms()));
              }
              return Ok(hdr);
            }
          }
        }
        if !in_warm_pool {
          let deferred_opt = tokio::task::spawn_blocking(move || {
            Self::load_deferred_windows_cookies(&profile_dir)
          })
          .await
          .ok()
          .flatten();
          if let Some(deferred) = deferred_opt {
            let hdr = Self::build_cookie_header_for_hosts(&deferred.specs, &spec.cookie_hosts());
            if !hdr.trim().is_empty() {
                if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
                cache.insert(base_key, (hdr.clone(), now_ms()));
              }
              return Ok(hdr);
            }
          }
        }
      }
      return Ok(String::new());
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
      self.read_protocol_cookie_header_for_key(app, key).await
    }
  }

  pub(super) fn apply_quota_only_locked(
    locked: &mut InnerState,
    key: &AccountKey,
    quota_text_opt: Option<String>,
    quota_pct_opt: Option<u8>,
    quota_detail_opt: Option<QuotaDetail>,
    persist: bool,
  ) -> bool {
    let Some(target) = locked.store.accounts.iter_mut().find(|a| {
      a.provider_id == key.provider_id
        && a.uuid == key.uuid
        && a.auth_state != AuthState::LoggedOut
    }) else {
      return false;
    };
    // Data kuota valid membuktikan sesi vault hidup: Unknown naik
    // menjadi Authenticated. Placeholder/kosong bukan bukti login.
    let incoming_valid = crate::quota_sync::quota_incoming_valid(
      &crate::quota_sync::QuotaIncoming {
        text: quota_text_opt.clone(),
        percent: quota_pct_opt,
        detail: quota_detail_opt.clone(),
      },
    );
    let auth_changed = incoming_valid && target.auth_state == AuthState::Unknown;
    if auth_changed {
      target.auth_state = AuthState::Authenticated;
    }
    let mut fields = crate::quota_sync::QuotaFields {
      text: target.quota_text.take(),
      percent: target.quota_percent,
      detail: target.quota_detail.take(),
      synced_at_ms: target.quota_synced_at_ms,
    };
    let changed = crate::quota_sync::apply_quota(
      &mut fields,
      crate::quota_sync::QuotaIncoming {
        text: quota_text_opt,
        percent: quota_pct_opt,
        detail: quota_detail_opt,
      },
      now_ms(),
    );
    target.quota_text = fields.text;
    target.quota_percent = fields.percent;
    target.quota_detail = fields.detail;
    target.quota_synced_at_ms = fields.synced_at_ms;
    let changed = changed || auth_changed;
    if changed && persist {
      locked.persist_metadata().is_ok()
    } else {
      changed
    }
  }


  /// Ringkasan satu putaran sinkron kuota: (dicoba, berhasil, sibuk).
  /// Berhasil = data valid terambil, walau nilainya sama dengan lama.
  pub(crate) async fn refresh_web_accounts_quota_via_api(
    self: &Arc<Self>,
    app: &AppHandle,
    allow_cold_spawn: bool,
  ) -> (usize, usize, bool, Option<String>) {
    if self
      .quota_refresh_running
      .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
      .is_err()
    {
      return (0, 0, true, None);
    }
    struct QuotaRefreshGuard(Arc<SessionManager>);
    impl Drop for QuotaRefreshGuard {
      fn drop(&mut self) {
        self.0.quota_refresh_running.store(false, Ordering::SeqCst);
      }
    }
    let _guard = QuotaRefreshGuard(Arc::clone(self));
    // Unknown yang punya sesi/vault ikut dicoba; LoggedOut tidak.
    // attempted=0 hanya bila memang tidak ada akun Muse yang bisa
    // dicoba, jadi MH-KUOTA-02 tidak palsu saat akun ada.
    let keys: Vec<(AccountKey, String)> = {
      let locked = self.inner.lock().await;
      locked
        .store
        .accounts
        .iter()
        .filter(|a| a.auth_state != AuthState::LoggedOut && a.provider_id.is_muse())
        .map(|a| {
          (
            AccountKey {
              provider_id: a.provider_id.clone(),
              uuid: a.uuid.clone(),
            },
            a.alias.clone(),
          )
        })
        .collect()
    };
    let attempted = keys.len();
    let mut succeeded = 0usize;
    let mut any_changed = false;
    // Deadline total di bawah timeout frontend (60 dtk): akun yang
    // tidak terjangkau dihitung belum berhasil (Partial), bukan
    // membuat frontend menyerah sementara backend masih jalan.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(50);
    let mut failures: Vec<String> = Vec::new();
    for (idx, (key, alias)) in keys.into_iter().enumerate() {
      let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
      if remaining.is_zero() {
        eprintln!("[quota] {} reason=timeout", key.uuid);
        failures.push(format!("{alias}=timeout"));
        continue;
      }
      if idx > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(180)).await;
      }
      // Timeout per akun: satu akun macet tidak menggantung sinkron.
      match tokio::time::timeout(
        remaining.min(std::time::Duration::from_secs(20)),
        self.refresh_account_quota_only_inner(app, key.clone(), allow_cold_spawn, false),
      )
      .await
      {
        Ok((ok, changed, reason)) => {
          eprintln!("[quota] {} reason={reason}", key.uuid);
          if ok {
            succeeded += 1;
          } else {
            failures.push(format!("{alias}={reason}"));
          }
          any_changed |= changed;
        }
        Err(_) => {
          eprintln!("[quota] {} reason=timeout", key.uuid);
          failures.push(format!("{alias}=timeout"));
        }
      }
    }
    if allow_cold_spawn && !failures.is_empty() {
      // 0.9.40: alasan diterjemahkan + berkode, bukan fetch_failed mentah.
      let human = |f: &str| -> String {
        let (alias, reason) = f.rsplit_once('=').unwrap_or((f, ""));
        // 0.9.41: alasan boleh "MH-KUOTA-05 HTTP 404"; status
        // persis ikut tampil, bukan ditelan jadi kode generik.
        let why = if reason.starts_with("MH-KUOTA-04") {
          format!("sesi ditolak server, login lagi ({reason})")
        } else if reason.starts_with("MH-KUOTA-05") {
          format!("server menolak permintaan kuota ({reason})")
        } else {
          match reason {
            "no_cookie" => "cookie login belum terbaca (MH-KUOTA-08)".to_string(),
            "not_authenticated" => "akun belum login (MH-KUOTA-04)".to_string(),
            "invalid_data" => "respons kuota tidak terbaca (MH-KUOTA-06)".to_string(),
            "timeout" => "jaringan lambat/terputus (MH-KUOTA-07)".to_string(),
            "MH-KUOTA-06" => "respons kuota tidak terbaca (MH-KUOTA-06)".to_string(),
            "MH-KUOTA-07" => "jaringan lambat/terputus (MH-KUOTA-07)".to_string(),
            _ => "kuota belum bisa disinkronkan (MH-KUOTA-01)".to_string(),
          }
        };
        format!("{alias}: {why}")
      };
      let mut locked = self.inner.lock().await;
      locked.notice = Some(format!(
        "Kuota sebagian akun gagal disinkronkan: {}",
        failures.iter().map(|f| human(f)).collect::<Vec<_>>().join("; ")
      ));
      any_changed = true;
    }
    if any_changed {
      let snap_opt = {
        let mut locked = self.inner.lock().await;
        if locked.persist_metadata().is_ok() {
          Some(Self::snapshot_from_locked(&locked))
        } else {
          None
        }
      };
      if let Some(snap) = snap_opt {
        self.emit_snapshot(app, &snap);
      }
    }
    // Alasan kegagalan pertama diteruskan ke pemanggil manual
    // agar toast menampilkan kode+HTTP persis, bukan MH-KUOTA-01.
    let first_failure = failures.first().and_then(|f| {
      f.rsplit_once('=').map(|(_, reason)| reason.to_string())
    });
    (attempted, succeeded, false, first_failure)
  }

  pub(super) fn is_direct_thread_url(provider_id: &ProviderId, raw_url: &str) -> bool {
    let Ok(u) = Url::parse(raw_url.trim()) else {
      return false;
    };
    if u.scheme() != "https" {
      return false;
    }
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let path = u.path();
    if provider_id.is_muse() {
      return (host == "muse.ai" || host.ends_with(".muse.ai"))
        && ((path.starts_with("/c/") && path.len() > 3)
          || (path.starts_with("/chat/") && path.len() > 6)
          || (path.starts_with("/hatch/") && path.len() > 7));
    }
    
    false
  }

  pub(super) fn build_muse_direct_prompt(messages: &[GroupChatMessage], latest_user_content: &str) -> Option<String> {
    let history: Vec<String> = messages
      .iter()
      .rev()
      .filter(|m| m.status == GroupReplyStatus::Done && !m.content.trim().is_empty())
      .take(6)
      .collect::<Vec<_>>()
      .into_iter()
      .rev()
      .map(|m| {
        let speaker = if m.role == "user" { "用户" } else { "助手" };
        let snippet = m.content.trim().chars().take(600).collect::<String>();
        format!("{}: {}", speaker, snippet)
      })
      .collect();
    if history.is_empty() {
      None
    } else {
      Some(format!(
        "以下是同一会话中的近期上下文，请承接语境继续回复用户最新问题：\n{}\n\n用户最新问题：{}",
        history.join("\n"),
        latest_user_content
      ))
    }
  }

  pub async fn set_account_lightweight_chat(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    enabled: bool,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    
    
    
    
    let key = AccountKey {
      provider_id: provider_id.clone(),
      uuid: uuid.clone(),
    };
    let (is_active, is_authed, snap) = {
      let mut locked = self.inner.lock().await;
      let idx = locked
        .store
        .accounts
        .iter()
        .position(|a| a.provider_id == provider_id && a.uuid == uuid)
        .ok_or_else(|| "未找到对应的账号记录".to_string())?;
      let changed = locked.store.accounts[idx].lightweight_chat != enabled;
      let mut store_dirty = false;
      if changed {
        locked.store.accounts[idx].lightweight_chat = enabled;
        store_dirty = true;
      }
      let is_active = locked
        .active_slot
        .as_ref()
        .is_some_and(|s| s.account_key == key);
      let is_authed = locked.store.accounts[idx].auth_state == AuthState::Authenticated;
      let alias = locked.store.accounts[idx].alias.clone();
      if enabled {
        #[cfg(desktop)]
        {
          if let Some(entry) = locked.warm_pool.remove(&key) {
            if let Some(wv) = app.get_webview(&entry.webview_label) {
              if let Ok(cur_url) = wv.url() {
                if Self::is_direct_thread_url(&provider_id, cur_url.as_str()) {
                  let url_str = cur_url.to_string();
                  {
                    locked.store.direct_chats.push(DirectChatRecord {
                      provider_id: Some(provider_id.clone()),
                      account_uuid: uuid.clone(),
                      thread_url: Some(url_str),
                      last_remote_event_id: None,
                      active_topic_id: None,
                      active_topic_title: None,
                      archived_topics: Vec::new(),
                      messages: Vec::new(),
                    });
                    store_dirty = true;
                  }
                }
              }
            }
            Self::close_warm_entry(app, entry);
          }
          if is_active {
            Self::apply_desktop_layout_locked(app, &locked);
          }
        }
        locked.pending_open_urls.remove(&key);
        if changed {
          locked.notice = Some(format!("已为「{}」开启原生轻量单聊，已释放网页视图", alias));
        }
      } else {
        
        
        if changed {
          locked.notice = Some(format!("已将「{}」切换回网页端模式", alias));
        }
      }
      if store_dirty {
        locked.persist_metadata()?;
      }
      let snap = Self::snapshot_from_locked(&locked);
      (is_active, is_authed, snap)
    };
    
    self.emit_snapshot(app, &snap);
    if !enabled && is_active {
      return self.switch_account_internal(app, key, true).await;
    }
    
    Ok(snap)
  }

  pub async fn batch_set_lightweight_chat(
    self: &Arc<Self>,
    app: &AppHandle,
    enabled: bool,
  ) -> Result<ManagerSnapshot, String> {
    let (changed_count, need_switch_key, snap) = {
      let mut locked = self.inner.lock().await;
      let mut target_keys: Vec<(ProviderId, String)> = Vec::new();
      let mut changed_count = 0usize;
      for acc in &mut locked.store.accounts {
        
        target_keys.push((acc.provider_id.clone(), acc.uuid.clone()));
        if acc.lightweight_chat != enabled {
          acc.lightweight_chat = enabled;
          changed_count += 1;
        }
      }
      if enabled {
        for (provider_id, uuid) in &target_keys {
          let key = AccountKey {
            provider_id: provider_id.clone(),
            uuid: uuid.clone(),
          };
          locked.pending_open_urls.remove(&key);
          #[cfg(desktop)]
          if let Some(entry) = locked.warm_pool.remove(&key) {
            if let Some(wv) = app.get_webview(&entry.webview_label) {
              if let Ok(cur_url) = wv.url() {
                if Self::is_direct_thread_url(provider_id, cur_url.as_str()) {
                  let url_str = cur_url.to_string();
                  {
                    locked.store.direct_chats.push(DirectChatRecord {
                      provider_id: Some(provider_id.clone()),
                      account_uuid: uuid.clone(),
                      thread_url: Some(url_str),
                      last_remote_event_id: None,
                      active_topic_id: None,
                      active_topic_title: None,
                      archived_topics: Vec::new(),
                      messages: Vec::new(),
                    });
                  }
                }
              }
            }
            Self::close_warm_entry(app, entry);
          }
        }
        #[cfg(desktop)]
        Self::apply_desktop_layout_locked(app, &locked);
      } else {
        for (provider_id, uuid) in &target_keys {
          let key = AccountKey {
            provider_id: provider_id.clone(),
            uuid: uuid.clone(),
          };
          
        }
      }
      if changed_count > 0 {
        locked.notice = Some(if enabled {
          format!("已将 {changed_count} 个账号切换为原生轻量模式")
        } else {
          format!("已将 {changed_count} 个账号切回网页端模式")
        });
        locked.persist_metadata()?;
        self.mark_store_dirty();
      } else {
        locked.notice = Some("当前没有需要切换的账号".to_string());
      }
      let need_switch_key = if !enabled {
        locked
          .active_slot
          .as_ref()
          .map(|s| s.account_key.clone())
          .filter(|k| k.provider_id.is_muse())
      } else {
        None
      };
      (changed_count, need_switch_key, Self::snapshot_from_locked(&locked))
    };
    self.emit_snapshot(app, &snap);
    if let Some(active_key) = need_switch_key {
      if changed_count > 0 {
        return self.switch_account_internal(app, active_key, true).await;
      }
    }
    Ok(snap)
  }

  pub async fn sync_muse_direct_task_from_remote(
    self: &Arc<Self>,
    app: &AppHandle,
    provider_id: &ProviderId,
    raw_uuid: &str,
    assistant_msg_id: &str,
    prompt_hint: Option<&str>,
  ) -> Result<bool, String> {
    if !provider_id.is_muse() {
      return Ok(false);
    }
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let key = AccountKey {
      provider_id: provider_id.clone(),
      uuid: uuid.clone(),
    };
    let (bound_thread_url, existing_content, existing_media_len, existing_status, inferred_prompt) = {
      let locked = self.inner.lock().await;
      let acc = locked
        .store
        .accounts
        .iter()
        .find(|a| a.provider_id == key.provider_id && a.uuid == key.uuid)
        .ok_or_else(|| "未找到对应的 Muse 账号".to_string())?;
      let chat_opt = locked.store.direct_chats.iter().find(|c| {
        c.provider_id.as_ref() == Some(&key.provider_id) && c.account_uuid == key.uuid
      });
      let bound_thread_url = chat_opt.and_then(|c| c.thread_url.clone());
      let (cur_txt, cur_media_len, cur_status, prev_user_prompt) = chat_opt
        .and_then(|c| {
          let idx = c.messages.iter().position(|m| m.id == assistant_msg_id)?;
          let msg = &c.messages[idx];
          let prev_u = c.messages[..idx]
            .iter()
            .rev()
            .find(|m| m.role == "user")
            .map(|m| m.content.clone());
          Some((
            msg.content.clone(),
            msg.media.len(),
            msg.status,
            prev_u,
          ))
        })
        .unwrap_or_else(|| (String::new(), 0, GroupReplyStatus::Done, None));
      (
        bound_thread_url,
        cur_txt,
        cur_media_len,
        cur_status,
        prev_user_prompt,
      )
    };
    let cookie_header = self.read_protocol_cookie_header_for_key(app, &key).await?;
    if cookie_header.trim().is_empty() {
      return Err("缺少 Muse 登录 Cookie".to_string());
    }
    let session_id = bound_thread_url
      .as_deref()
      .and_then(crate::protocol_muse::parse_muse_session_id_from_thread_url);
    let hint = prompt_hint.or(inferred_prompt.as_deref());
    let outcome = crate::protocol_muse::fetch_latest_muse_history_reply(
      &cookie_header,
      session_id.as_deref(),
      hint,
    )
    .await;
    let crate::protocol_client::ProtocolOutcome::Ok(reply) = outcome else {
      return Ok(false);
    };
    let (clean_text, cached_media) = self
      .process_reply_text_and_media(
        reply.text,
        reply.media,
        &key.provider_id,
        &cookie_header,
      )
      .await;
    let has_new_media = !cached_media.is_empty() && cached_media.len() >= existing_media_len;
    let has_better_text = clean_text.trim().chars().count() > existing_content.trim().chars().count()
      && !clean_text.trim().is_empty();
    let recovered_video = cached_media.iter().any(|m| m.kind == "video") && existing_media_len == 0;
    if !has_new_media && !has_better_text {
      return Ok(false);
    }
    let next_text = if has_better_text {
      Some(clean_text)
    } else {
      None
    };
    let next_media = if !cached_media.is_empty() {
      Some(cached_media)
    } else {
      None
    };
    let next_status = if matches!(existing_status, GroupReplyStatus::Error | GroupReplyStatus::Done) {
      GroupReplyStatus::Done
    } else {
      existing_status
    };
    self
      .update_direct_reply(
        app,
        &key.provider_id,
        &key.uuid,
        assistant_msg_id,
        next_status,
        next_text,
        if next_status == GroupReplyStatus::Done {
          Some(None)
        } else {
          None
        },
        next_media,
        reply.thread_url,
        None,
        true,
      )
      .await;
    if recovered_video {
      self.record_muse_video_success(app, &key.uuid).await;
    }
    Ok(true)
  }

  pub async fn send_direct_message(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    raw_content: &str,
    attachments: Option<Vec<crate::protocol_client::DirectUploadAttachment>>,
  ) -> Result<ManagerSnapshot, String> {
    self
      .send_direct_message_with_options(
        app,
        raw_provider,
        raw_uuid,
        raw_content,
        attachments,
        None,
      )
      .await
  }


  pub async fn send_direct_message_with_options(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    raw_content: &str,
    attachments: Option<Vec<crate::protocol_client::DirectUploadAttachment>>,
    include_history: Option<bool>,
  ) -> Result<ManagerSnapshot, String> {
    self
      .send_direct_message_with_client_id(
        app,
        raw_provider,
        raw_uuid,
        raw_content,
        attachments,
        include_history,
        None,
      )
      .await
  }

  /// client_msg_id mengikat payload: kirim ulang ID sama + payload
  /// sama = snapshot tanpa turn baru; ID sama payload beda = error.
  #[allow(clippy::too_many_arguments)]
  pub async fn send_direct_message_with_client_id(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    raw_content: &str,
    attachments: Option<Vec<crate::protocol_client::DirectUploadAttachment>>,
    _include_history: Option<bool>,
    client_msg_id: Option<String>,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    if raw_content.trim().chars().count() > 60_000 {
      return Err("Pesan melebihi 60000 karakter; persingkat lalu kirim lagi".to_string());
    }
    let content = raw_content.trim().to_string();
    let atts = attachments.unwrap_or_default();
    if content.is_empty() && atts.is_empty() {
      return Err("请输入要发送的消息内容".to_string());
    }
    let client_msg_id = match client_msg_id {
      Some(raw) => {
        let id = raw.trim().to_string();
        if id.len() < 8
          || id.len() > 128
          || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
          return Err("clientMsgId tidak valid".to_string());
        }
        Some(id)
      }
      None => None,
    };
    let client_fingerprint = client_msg_id.as_ref().map(|_| {
      use sha2::{Digest, Sha256};
      let mut hasher = Sha256::new();
      hasher.update(content.as_bytes());
      for att in &atts {
        hasher.update([0u8]);
        hasher.update(att.name.as_bytes());
        hasher.update([0u8]);
        hasher.update(att.mime_type.as_bytes());
        hasher.update([0u8]);
        hasher.update(att.data_base64.trim().as_bytes());
        hasher.update([0u8]);
        hasher.update(att.local_path.as_deref().unwrap_or_default().as_bytes());
      }
      format!("{:x}", hasher.finalize())
    });
    {
      let app_data_dir = {
        let locked = self.inner.lock().await;
        locked.app_data_dir.clone()
      };
      Self::validate_user_attachments(&app_data_dir, &atts)?;
    }

    let key = AccountKey {
      provider_id: provider_id.clone(),
      uuid: uuid.clone(),
    };
    
    let (timezone, bound_thread_url, last_remote_event_id, context_prompt, user_msg_id, assistant_msg_id, snap) = {
      let mut locked = self.inner.lock().await;
      let (alias, timezone) = {
        let spec = resolve_provider(&provider_id)
          .ok_or_else(|| "未找到对应的服务配置".to_string())?;
        let acc = locked
          .store
          .accounts
          .iter()
          .find(|a| a.provider_id == key.provider_id && a.uuid == key.uuid)
          .ok_or_else(|| format!("未找到对应的 {} 账号", spec.info.short_name))?
          .clone();
        if acc.auth_state != AuthState::Authenticated {
          return Err(format!("请先完成该 {} 账号的登录授权", spec.info.short_name));
        }
        let timezone = acc.timezone.clone();
        (acc.alias, timezone)
      };

      if let (Some(cid), Some(fp)) = (&client_msg_id, &client_fingerprint) {
        let prefix = format!("client:{cid}:");
        if let Some(chat) = locked.store.direct_chats.iter().find(|c| {
          c.provider_id.as_ref() == Some(&key.provider_id) && c.account_uuid == uuid
        }) {
          let existing = chat
            .messages
            .iter()
            .chain(chat.archived_topics.iter().flat_map(|t| t.messages.iter()))
            .filter(|m| m.role == "user")
            .find_map(|m| m.remote_id.as_deref().filter(|r| r.starts_with(&prefix)));
          if let Some(found) = existing {
            if found == format!("{prefix}{fp}") {
              return Ok(Self::snapshot_from_locked(&locked));
            }
            return Err("clientMsgId sudah dipakai dengan payload berbeda".to_string());
          }
        }
      }
      let user_media = if atts.is_empty() {
        Vec::new()
      } else {
        Self::cache_user_upload_attachments(&locked.app_data_dir, &atts)?
      };
      let now = now_ms();
      let user_msg_id = Uuid::new_v4().hyphenated().to_string();
      let user_msg = GroupChatMessage {
        id: user_msg_id.clone(),
        role: "user".to_string(),
        sender: None,
        sender_name: "我".to_string(),
        content: content.clone(),
        created_at_ms: now,
        status: GroupReplyStatus::Done,
        targets: vec![key.clone()],
        error: None,
        stage_label: None,
        hop_depth: 0,
        auto_routed_channel: None,
        media: user_media,
        pending_approval: None,
        remote_id: match (&client_msg_id, &client_fingerprint) {
          (Some(cid), Some(fp)) => Some(format!("client:{cid}:{fp}")),
          _ => None,
        },
        note_actions: Vec::new(),
        reply_to_id: None,
        task: None,
      };
      let assistant_id = Uuid::new_v4().hyphenated().to_string();
      let assistant_msg = GroupChatMessage {
        id: assistant_id.clone(),
        role: "assistant".to_string(),
        sender: Some(key.clone()),
        sender_name: alias,
        content: String::new(),
        created_at_ms: now.saturating_add(1),
        status: GroupReplyStatus::Sending,
        targets: Vec::new(),
        error: None,
        stage_label: Some("Berpikir…".to_string()),
        hop_depth: 0,
        auto_routed_channel: None,
        media: Vec::new(),
        pending_approval: None,
        remote_id: None,
        note_actions: Vec::new(),
        reply_to_id: None,
        task: None,
      };

      let pos = locked
        .store
        .direct_chats
        .iter()
        .position(|c| {
          c.provider_id.as_ref() == Some(&key.provider_id)
            && c.account_uuid == uuid
        })
        .unwrap_or_else(|| {
          locked.store.direct_chats.push(DirectChatRecord {
            provider_id: {
              Some(key.provider_id.clone())
            },
            account_uuid: uuid.clone(),
            thread_url: None,
            last_remote_event_id: None,
            active_topic_id: None,
            active_topic_title: None,
            archived_topics: Vec::new(),
            messages: Vec::new(),
          });
          locked.store.direct_chats.len() - 1
        });
      
      let bound_thread = locked.store.direct_chats[pos].thread_url.clone();
      let last_remote_event_id = locked.store.direct_chats[pos].last_remote_event_id.clone();
      let mut ctx_prompt = {
        None
      };
      let recent_user_texts: Vec<&str> = locked.store.direct_chats[pos]
        .messages
        .iter()
        .rev()
        .filter(|m| m.role == "user")
        .take(2)
        .map(|m| m.content.as_str())
        .collect();
      let _ = &recent_user_texts;
      
      
      // Balasan Streaming lama dibiarkan: dispatch-nya sendiri yang
      // menentukan Done/Error. Memaksanya Done di sini = status palsu.
      let msgs = &mut locked.store.direct_chats[pos].messages;
      msgs.push(user_msg);
      msgs.push(assistant_msg);
      if let Err(error) = locked.persist_metadata() {
        let messages = &mut locked.store.direct_chats[pos].messages;
        messages.truncate(messages.len() - 2);
        return Err(error);
      }
      let snap = Self::snapshot_from_locked(&locked);
      (timezone, bound_thread, last_remote_event_id, ctx_prompt, user_msg_id, assistant_id, snap)
    };
    
    self.emit_snapshot(app, &snap);
    self.dispatch_direct_turn(
        app,
        key,
        timezone,
        content,
        atts,
        bound_thread_url,
        last_remote_event_id,
        context_prompt,
        Some(user_msg_id),
        assistant_msg_id,
        true,
      );

    Ok(snap)
  }
  #[allow(clippy::too_many_arguments)]
  #[allow(clippy::too_many_arguments)]
  pub(super) fn dispatch_direct_turn(
    self: &Arc<Self>,
    app: &AppHandle,
    key: AccountKey,
    timezone: Option<String>,
    content: String,
    attachments: Vec<crate::protocol_client::DirectUploadAttachment>,
    bound_thread_url: Option<String>,
    last_remote_event_id: Option<String>,
    context_prompt: Option<String>,
    user_msg_id: Option<String>,
    assistant_msg_id: String,
    allow_read_followup: bool,
  ) {
    let _ = (timezone, bound_thread_url, last_remote_event_id, user_msg_id, allow_read_followup);
    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
    if let Ok(mut map) = self.direct_inflight_cancels.lock() {
      map.insert(
        (key.provider_id.clone(), key.uuid.clone(), assistant_msg_id.clone()),
        cancel_tx,
      );
    }
    let mgr = Arc::clone(self);
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
      let cancel_key = (key.provider_id.clone(), key.uuid.clone(), assistant_msg_id.clone());
      let prompt = context_prompt.as_deref().unwrap_or(&content).to_string();
      let cookie_result = tokio::select! {
        _ = &mut cancel_rx => None,
        res = mgr.read_protocol_cookie_header_for_key(&app_handle, &key) => Some(res),
      };
      let Some(cookie_result) = cookie_result else {
        if let Ok(mut map) = mgr.direct_inflight_cancels.lock() { map.remove(&cancel_key); }
        mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &assistant_msg_id,
          GroupReplyStatus::Error, None, Some(Some(super::group_chat::GROUP_STOPPED_ERROR.to_string())),
          None, None, Some(None), true).await;
        return;
      };
      let cookie_header = match cookie_result {
        Ok(c) if !c.trim().is_empty() => c,
        Ok(_) => {
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &assistant_msg_id,
            GroupReplyStatus::NeedsAuth, None,
            Some(Some("未检测到该账号的有效登录状态，请先完成登录".to_string())),
            None, None, Some(None), true).await;
          if let Ok(mut map) = mgr.direct_inflight_cancels.lock() { map.remove(&cancel_key); }
          return;
        }
        Err(hint) => {
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &assistant_msg_id,
            GroupReplyStatus::NeedsAuth, None, Some(Some(hint)),
            None, None, Some(None), true).await;
          if let Ok(mut map) = mgr.direct_inflight_cancels.lock() { map.remove(&cancel_key); }
          return;
        }
      };
      let app_data_dir = mgr.app_data_dir().await;
      let doc_block =
        crate::doc_extract::format_extracted_documents_block(Some(&app_data_dir), &attachments);
      let prompt_for_proto = match doc_block {
        Some(block) if prompt.trim().is_empty() => block,
        Some(block) => format!("{prompt}\n\n{block}"),
        None => prompt,
      };
      let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
      let mgr_prog = Arc::clone(&mgr);
      let app_prog = app_handle.clone();
      let key_prog = key.clone();
      let mid_prog = assistant_msg_id.clone();
      let fwd = tauri::async_runtime::spawn(async move {
        while let Some(partial) = prog_rx.recv().await {
          if partial.trim().is_empty() { continue; }
          mgr_prog.update_direct_reply(&app_prog, &key_prog.provider_id, &key_prog.uuid,
            &mid_prog, GroupReplyStatus::Streaming, Some(partial), None, None, None, None, false).await;
        }
      });
      let _channel_guard = mgr.acquire_account_protocol_channel(&key).await;
      let outcome = tokio::select! {
        _ = &mut cancel_rx => None,
        res = mgr.send_muse_protocol_with_tracking(&key, &cookie_header, &prompt_for_proto, &attachments, Some(prog_tx), None) => Some(res),
      };
      let _ = fwd.await;
      if let Ok(mut map) = mgr.direct_inflight_cancels.lock() { map.remove(&cancel_key); }
      let Some(outcome) = outcome else {
        mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &assistant_msg_id,
          GroupReplyStatus::Error, None, Some(Some(super::group_chat::GROUP_STOPPED_ERROR.to_string())),
          None, None, Some(None), true).await;
        return;
      };
      match outcome {
        crate::protocol_client::ProtocolOutcome::Ok(reply) => {
          let reply_complete = reply.complete;
          let (clean_text, media) = mgr.process_reply_text_and_media(
            reply.text, reply.media, &key.provider_id, &cookie_header).await;
          // Balasan kosong bukan Done; parsial tanpa penanda selesai
          // dari protokol ditangani kontrak ProtocolOutcome::Partial.
          let (status, error) = if clean_text.trim().is_empty() && media.is_empty() {
            (GroupReplyStatus::Error, Some(Some("Balasan kosong atau terpotong".to_string())))
          } else if !reply_complete {
            (GroupReplyStatus::Error, Some(Some("MH-PARSIAL-01 Balasan baru sebagian dan belum terkonfirmasi final; sinkronkan untuk mengambil sisanya".to_string())))
          } else {
            (GroupReplyStatus::Done, Some(None))
          };
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &assistant_msg_id,
            status, Some(clean_text), error, Some(media),
            reply.thread_url, Some(None), true).await;
        }
        crate::protocol_client::ProtocolOutcome::NeedsAuth(msg) => {
          mgr.invalidate_windows_protocol_cookie_cache(&base_account_key(&key));
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &assistant_msg_id,
            GroupReplyStatus::NeedsAuth, None, Some(Some(msg)),
            None, None, Some(None), true).await;
        }
        crate::protocol_client::ProtocolOutcome::NeedsApproval { partial_text, thread_url, approval } => {
          let partial = if partial_text.trim().is_empty() { None } else { Some(partial_text) };
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &assistant_msg_id,
            GroupReplyStatus::WaitingApproval, partial, Some(None),
            None, thread_url, Some(Some(approval)), true).await;
        }
        crate::protocol_client::ProtocolOutcome::FallbackWebView(msg) => {
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &assistant_msg_id,
            GroupReplyStatus::Error, None, Some(Some(msg)),
            None, None, Some(None), true).await;
        }
      }
    });
  }

  #[allow(clippy::too_many_arguments)]
  pub(super) async fn update_direct_reply(
    self: &Arc<Self>,
    app: &AppHandle,
    provider_id: &ProviderId,
    account_uuid: &str,
    msg_id: &str,
    status: GroupReplyStatus,
    content: Option<String>,
    error: Option<Option<String>>,
    media: Option<Vec<GroupMediaAttachment>>,
    thread_url: Option<String>,
    pending_approval: Option<Option<DirectApprovalRequest>>,
    persist: bool,
  ) {
    let (snap, notify_info) = {
      let mut locked = self.inner.lock().await;
      let display_alias = locked.store.accounts.iter()
        .find(|a| &a.provider_id == provider_id && a.uuid == account_uuid)
        .map(|a| a.alias.clone())
        .unwrap_or_else(|| account_uuid.chars().take(6).collect());
      let provider_label = resolve_provider(provider_id)
        .map(|s| s.info.short_name)
        .unwrap_or_else(|| provider_id.as_str().to_string());
      let Some(chat) = locked.store.direct_chats.iter_mut().find(|c| {
        c.provider_id.as_ref() == Some(provider_id) && c.account_uuid == account_uuid
      }) else { return; };
      let new_thread_url = thread_url.filter(|s| !s.trim().is_empty());
      let crate::storage::DirectChatRecord {
        messages: active_messages,
        archived_topics,
        thread_url: active_thread_url,
        ..
      } = chat;
      let (msg, owner_thread_url): (&mut GroupChatMessage, &mut Option<String>) =
        if active_messages.iter().any(|m| m.id == msg_id) {
          let Some(m) = active_messages.iter_mut().find(|m| m.id == msg_id) else { return; };
          (m, active_thread_url)
        } else {
          let Some(topic) = archived_topics.iter_mut()
            .find(|t| t.messages.iter().any(|m| m.id == msg_id)) else { return; };
          let crate::storage::DirectChatTopic {
            messages: topic_messages,
            thread_url: topic_thread_url,
            ..
          } = topic;
          let Some(m) = topic_messages.iter_mut().find(|m| m.id == msg_id) else { return; };
          (m, topic_thread_url)
        };
      let prev_status = msg.status;
      if !Self::direct_reply_transition_allowed(prev_status, status) {
        return;
      }
      if let Some(tu) = new_thread_url { *owner_thread_url = Some(tu); }
      msg.status = status;
      msg.stage_label = match status {
        GroupReplyStatus::Sending => Some("Berpikir…".to_string()),
        GroupReplyStatus::Streaming => Some("Mengetik…".to_string()),
        GroupReplyStatus::WaitingApproval => Some("Menunggu persetujuan…".to_string()),
        _ => None,
      };
      if let Some(txt) = content { msg.content = txt; }
      if let Some(err_opt) = error { msg.error = err_opt; }
      if let Some(items) = media { msg.media = items; }
      if let Some(ap_opt) = pending_approval { msg.pending_approval = ap_opt; }
      let has_content = !msg.content.trim().is_empty() || !msg.media.is_empty();
      let notify_info = if prev_status != GroupReplyStatus::Done
        && status == GroupReplyStatus::Done && msg.role == "assistant" && has_content {
        let preview = Self::format_notification_preview(
          &msg.content, !msg.media.is_empty(), self.ui_english.load(Ordering::Relaxed));
        Some((format!("{provider_label} · {display_alias}"), preview))
      } else if prev_status != GroupReplyStatus::WaitingApproval
        && status == GroupReplyStatus::WaitingApproval
        && msg.role == "assistant"
      {
        // Notifikasi approval direct generik: summary approval tidak
        // bocor ke notifikasi sistem.
        let body = self.notification_text(
          "Perlu persetujuanmu untuk melanjutkan.",
          "Your approval is required to continue.",
        );
        Some((format!("{provider_label} · {display_alias}"), body.to_string()))
      } else { None };
      if persist {
        // Jalur final wajib persist pesan ini (bukan metadata saja)
        // dan kegagalan tampil sebagai notice, bukan ditelan.
        locked.persist_or_notify(MessageWrites::Only(msg_id));
      }
      (Self::snapshot_from_locked(&locked), notify_info)
    };
    self.emit_snapshot(app, &snap);
    if let Some((title, body)) = notify_info {
      self.notify_ai_reply(app, "direct", title, body,
        Some(provider_id.as_str().to_string()), Some(account_uuid.to_string()), None).await;
    }
  }

  pub async fn cancel_direct_message(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    msg_id: &str,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let key = AccountKey {
      provider_id: provider_id.clone(),
      uuid: uuid.clone(),
    };
    if let Ok(mut map) = self.direct_inflight_cancels.lock() {
      if let Some(tx) = map.remove(&(provider_id.clone(), uuid.clone(), msg_id.to_string())) {
        let _ = tx.send(());
      }
    }
    
    Ok(self.finalize_cancelled_direct_reply(app, &key, msg_id).await)
  }

  pub async fn retry_direct_message(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    msg_id: &str,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    if !provider_id.is_muse() {
      return Err("该服务暂不支持原地重试".to_string());
    }
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let key = AccountKey { provider_id: provider_id.clone(), uuid: uuid.clone() };
    let (timezone, content, retry_atts, bound_thread_url, last_remote_event_id, retry_user_id, snap) = {
      let mut locked = self.inner.lock().await;
      let spec = resolve_provider(&provider_id)
        .ok_or_else(|| "未找到对应的服务配置".to_string())?;
      let acc = locked.store.accounts.iter()
        .find(|a| a.provider_id == key.provider_id && a.uuid == key.uuid)
        .ok_or_else(|| format!("未找到对应的 {} 账号", spec.info.short_name))?
        .clone();
      if acc.auth_state != AuthState::Authenticated {
        return Err(format!("请先完成该 {} 账号的登录授权", spec.info.short_name));
      }
      let timezone = acc.timezone.clone();
      let pos = locked.store.direct_chats.iter().position(|c| {
        c.provider_id.as_ref() == Some(&key.provider_id) && c.account_uuid == uuid
      }).ok_or_else(|| "未找到对应的单聊会话记录".to_string())?;
      let bound_thread_url = locked.store.direct_chats[pos].thread_url.clone();
      let last_remote_event_id = locked.store.direct_chats[pos].last_remote_event_id.clone();
      let msg_idx = locked.store.direct_chats[pos].messages.iter()
        .position(|m| m.id == msg_id && m.role == "assistant")
        .ok_or_else(|| "未找到可重试的回复消息".to_string())?;
      if !matches!(locked.store.direct_chats[pos].messages[msg_idx].status,
        GroupReplyStatus::Error | GroupReplyStatus::NeedsAuth) {
        return Err("仅支持对失败或待授权的消息点击重试".to_string());
      }
      let user_msg = locked.store.direct_chats[pos].messages[..msg_idx].iter().rev()
        .find(|m| m.role == "user")
        .ok_or_else(|| "找不到该回复对应的用户消息".to_string())?
        .clone();
      let retry_user_id = user_msg.id.clone();
      let retry_atts: Vec<crate::protocol_client::DirectUploadAttachment> =
        Self::load_cached_attachments_from_media(&locked.app_data_dir, &user_msg.media, true)
          .into_iter().map(|(att, _)| att).collect();
      // Lampiran berkurang saat retry = error jujur, jangan kirim
      // diam-diam tanpa lampiran yang hilang.
      let expected_atts = user_msg
        .media
        .iter()
        .filter(|m| m.local_path.as_deref().is_some_and(|s| !s.trim().is_empty()))
        .count();
      if retry_atts.len() < expected_atts {
        return Err(format!(
          "Sebagian lampiran tidak lagi tersedia di cache ({}/{expected_atts}); pilih ulang lampiran lalu kirim lagi",
          retry_atts.len()
        ));
      }
      if user_msg.content.trim().chars().count() > 60_000 {
        return Err("Pesan melebihi 60000 karakter; persingkat lalu kirim lagi".to_string());
      }
      let prompt = user_msg.content.trim().to_string();
      if prompt.is_empty() && retry_atts.is_empty() {
        return Err("纯附件消息缓存已失效，请重新选择附件发送".to_string());
      }
      let prev_msg = locked.store.direct_chats[pos].messages[msg_idx].clone();
      let target_msg = &mut locked.store.direct_chats[pos].messages[msg_idx];
      target_msg.status = GroupReplyStatus::Sending;
      target_msg.content.clear();
      target_msg.error = None;
      target_msg.stage_label = Some("Berpikir…".to_string());
      target_msg.media.clear();
      target_msg.pending_approval = None;
      if let Err(err) = locked.persist_message(msg_id) {
        // Rollback status direct bila persist gagal.
        locked.store.direct_chats[pos].messages[msg_idx] = prev_msg;
        return Err(err);
      }
      let snap = Self::snapshot_from_locked(&locked);
      (timezone, prompt, retry_atts, bound_thread_url, last_remote_event_id, retry_user_id, snap)
    };
    self.emit_snapshot(app, &snap);
    self.dispatch_direct_turn(app, key, timezone, content, retry_atts,
      bound_thread_url, last_remote_event_id, None, Some(retry_user_id),
      msg_id.to_string(), true);
    Ok(snap)
  }

  pub async fn resolve_direct_approval(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    msg_id: &str,
    decision: &str,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let clean_decision = decision.trim().to_string();
    if clean_decision.is_empty() {
      return Err("审批决策参数不能为空".to_string());
    }
    let key = AccountKey { provider_id: provider_id.clone(), uuid: uuid.clone() };
    let (bound_thread_url, approval, base_text, snap) = {
      let mut locked = self.inner.lock().await;
      let pos = locked.store.direct_chats.iter().position(|c| {
        c.provider_id.as_ref() == Some(&key.provider_id) && c.account_uuid == uuid
      }).ok_or_else(|| "未找到对应的单聊会话记录".to_string())?;
      let bound_thread = locked.store.direct_chats[pos].thread_url.clone();
      let msg_idx = locked.store.direct_chats[pos].messages.iter()
        .position(|m| m.id == msg_id && m.role == "assistant")
        .ok_or_else(|| "未找到待授权的回复消息".to_string())?;
      // Whitelist dari options + take() atomik di bawah lock yang
      // sama: panggilan bersamaan kedua tidak menemukan approval.
      let approval_ref = locked.store.direct_chats[pos].messages[msg_idx]
        .pending_approval
        .as_ref()
        .ok_or_else(|| "该消息没有待处理的授权请求".to_string())?;
      if !approval_decision_allowed(approval_ref, &clean_decision) {
        return Err("Keputusan persetujuan tidak ada di opsi yang tersedia".to_string());
      }
      let prev_msg = locked.store.direct_chats[pos].messages[msg_idx].clone();
      let approval = locked.store.direct_chats[pos].messages[msg_idx]
        .pending_approval
        .take()
        .ok_or_else(|| "该消息没有待处理的授权请求".to_string())?;
      let base_text = locked.store.direct_chats[pos].messages[msg_idx].content.clone();
      let msg_mut = &mut locked.store.direct_chats[pos].messages[msg_idx];
      msg_mut.status = GroupReplyStatus::Sending;
      msg_mut.stage_label = Some("Berpikir…".to_string());
      msg_mut.error = None;
      if let Err(err) = locked.persist_message(msg_id) {
        locked.store.direct_chats[pos].messages[msg_idx] = prev_msg;
        return Err(err);
      }
      let snap = Self::snapshot_from_locked(&locked);
      (bound_thread, approval, base_text, snap)
    };
    self.emit_snapshot(app, &snap);
    let mgr = Arc::clone(self);
    let app_handle = app.clone();
    let mid = msg_id.to_string();
    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
    if let Ok(mut map) = self.direct_inflight_cancels.lock() {
      map.insert((key.provider_id.clone(), key.uuid.clone(), mid.clone()), cancel_tx);
    }
    tauri::async_runtime::spawn(async move {
      let cancel_key = (key.provider_id.clone(), key.uuid.clone(), mid.clone());
      let cookie_header = match mgr.read_protocol_cookie_header_for_key(&app_handle, &key).await {
        Ok(c) => c,
        Err(hint) => {
          if let Ok(mut map) = mgr.direct_inflight_cancels.lock() {
            map.remove(&cancel_key);
          }
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &mid,
            GroupReplyStatus::NeedsAuth, None, Some(Some(hint)),
            None, None, Some(Some(approval)), true).await;
          return;
        }
      };
      let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
      let mgr_prog = Arc::clone(&mgr);
      let app_prog = app_handle.clone();
      let key_prog = key.clone();
      let mid_prog = mid.clone();
      let fwd = tauri::async_runtime::spawn(async move {
        while let Some(partial) = prog_rx.recv().await {
          if partial.trim().is_empty() { continue; }
          mgr_prog.update_direct_reply(&app_prog, &key_prog.provider_id, &key_prog.uuid,
            &mid_prog, GroupReplyStatus::Streaming, Some(partial), None, None, None, None, false).await;
        }
      });
      let muse_sid = bound_thread_url.as_deref()
        .and_then(crate::protocol_muse::parse_muse_session_id_from_thread_url)
        .or_else(|| approval.conversation_id.as_deref().map(str::trim)
          .filter(|s| !s.is_empty()).map(ToString::to_string));
      // Channel lock akun yang sama dengan dispatch direct/grup:
      // decide approval tidak jalan bersamaan dengan turn lain.
      let _channel_guard = mgr.acquire_account_protocol_channel(&key).await;
      let outcome = tokio::select! {
        _ = &mut cancel_rx => None,
        res = mgr.resolve_muse_approval_with_tracking(
          &key, &cookie_header, muse_sid.as_deref(), &approval.approval_id,
          &clean_decision, approval.message_revision,
          approval.allow_always_scope.as_deref(), Some(prog_tx),
          !is_negative_approval_decision(&clean_decision)) => Some(res),
      };
      let _ = fwd.await;
      if let Ok(mut map) = mgr.direct_inflight_cancels.lock() { map.remove(&cancel_key); }
      let Some(outcome) = outcome else {
        mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &mid,
          GroupReplyStatus::Error, None,
          Some(Some(super::group_chat::GROUP_STOPPED_ERROR.to_string())),
          None, None, Some(None), true).await;
        return;
      };
      match outcome {
        crate::protocol_client::ProtocolOutcome::Ok(reply) => {
          let reply_complete = reply.complete;
          let final_text = merge_protocol_reply_text(&base_text, &reply.text);
          let (clean_text, media) = mgr.process_reply_text_and_media(
            final_text, reply.media, &key.provider_id, &cookie_header).await;
          let (status, error) = if clean_text.trim().is_empty() && media.is_empty() {
            (GroupReplyStatus::Error, Some(Some("Balasan kosong atau terpotong".to_string())))
          } else if !reply_complete {
            (GroupReplyStatus::Error, Some(Some("MH-PARSIAL-01 Balasan baru sebagian dan belum terkonfirmasi final; sinkronkan untuk mengambil sisanya".to_string())))
          } else {
            (GroupReplyStatus::Done, Some(None))
          };
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &mid,
            status, Some(clean_text), error, Some(media),
            reply.thread_url, Some(None), true).await;
        }
        crate::protocol_client::ProtocolOutcome::NeedsAuth(msg) => {
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &mid,
            GroupReplyStatus::NeedsAuth, None, Some(Some(msg)),
            None, None, Some(Some(approval)), true).await;
        }
        crate::protocol_client::ProtocolOutcome::NeedsApproval { partial_text, thread_url, approval: next } => {
          let partial = if partial_text.trim().is_empty() { None } else { Some(partial_text) };
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &mid,
            GroupReplyStatus::WaitingApproval, partial, Some(None),
            None, thread_url, Some(Some(next)), true).await;
        }
        crate::protocol_client::ProtocolOutcome::FallbackWebView(msg) => {
          mgr.update_direct_reply(&app_handle, &key.provider_id, &key.uuid, &mid,
            GroupReplyStatus::Error, None, Some(Some(msg)),
            None, None, Some(Some(approval)), true).await;
        }
      }
    });
    Ok(snap)
  }

  pub async fn resolve_group_approval(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: String,
    msg_id: String,
    decision: String,
    input_text: Option<String>,
  ) -> Result<ManagerSnapshot, String> {
    let clean_decision = decision.trim().to_string();
    if clean_decision.is_empty() {
      return Err("审批决策参数不能为空".to_string());
    }

    let (
      approval,
      member_key,
      base_text,
      bound_thread_url,
      muse_session_mode,
      app_data_dir,
      msg_hop_depth,
      last_user_msg_id,
      last_user_content,
      snap,
    ) = {
      let mut locked = self.inner.lock().await;
      let g_idx = locked
        .store
        .group_chats
        .iter()
        .position(|g| g.id == group_id)
        .ok_or_else(|| "未找到对应的群聊".to_string())?;
      let msg_idx = locked.store.group_chats[g_idx]
        .messages
        .iter()
        .position(|m| m.id == msg_id && m.role == "assistant")
        .ok_or_else(|| "未找到对应的群聊消息".to_string())?;
      let msg_hop_depth = locked.store.group_chats[g_idx].messages[msg_idx].hop_depth;
      let group = &locked.store.group_chats[g_idx];
      let (last_user_msg_id, last_user_content) = group.messages[msg_idx].task.as_ref()
        .map(|task| (task.user_msg_id.clone(), task.prompt.clone()))
        .or_else(|| group.messages[..msg_idx].iter().rev().find(|m| m.role == "user")
          .map(|m| (m.id.clone(), m.content.clone())))
        .unwrap_or_default();
      // Cek cancelled sesudah lock, sebelum take approval.
      if Self::group_turn_cancelled(&group_id, &msg_id) {
        return Err(super::group_chat::GROUP_STOPPED_ERROR.to_string());
      }
      let pending_ref = locked.store.group_chats[g_idx].messages[msg_idx]
        .pending_approval
        .as_ref()
        .ok_or_else(|| "当前消息没有待处理的交互或授权请求".to_string())?;
      if !approval_decision_allowed(pending_ref, &clean_decision) {
        return Err("Keputusan persetujuan tidak ada di opsi yang tersedia".to_string());
      }
      let member_key = locked.store.group_chats[g_idx].messages[msg_idx]
        .sender
        .clone()
        .ok_or_else(|| "找不到该消息对应的成员".to_string())?;
      let is_webview_bridge =
        pending_ref.provider == "webview_input" || pending_ref.provider == "webview_click";
      if !is_webview_bridge {
        let acc = Self::find_group_member_account_locked(&locked, &member_key)
          .ok_or_else(|| "未找到该成员对应的账号记录".to_string())?
          .clone();
        if acc.auth_state != AuthState::Authenticated {
          return Err("请先完成该账号的登录授权".to_string());
        }
      }

      let prev_ap = locked.store.group_chats[g_idx].messages[msg_idx].pending_approval.take();
      let approval = prev_ap
        .clone()
        .ok_or_else(|| "当前消息没有待处理的交互或授权请求".to_string())?;
      let base_text = locked.store.group_chats[g_idx].messages[msg_idx]
        .content
        .clone();
      let muse_session_mode = if member_key.provider_id.is_muse() {
        locked.store.group_chats[g_idx].effective_muse_session_mode(&member_key)
      } else {
        "side_chat"
      };
      let bound_thread = if member_key.provider_id.is_muse() && muse_session_mode == "main" {
        None
      } else {
        locked.store.group_chats[g_idx]
          .thread_bindings
          .iter()
          .find(|tb| tb.member == member_key)
          .map(|tb| tb.thread_url.clone())
      };

      let (prev_status, prev_error) = {
        let msg_mut = &mut locked.store.group_chats[g_idx].messages[msg_idx];
        let prev_status = msg_mut.status;
        let prev_error = msg_mut.error.clone();
        msg_mut.status = GroupReplyStatus::Streaming;
        msg_mut.error = None;
        (prev_status, prev_error)
      };
      if let Err(err) = locked.persist() {
        let msg_mut = &mut locked.store.group_chats[g_idx].messages[msg_idx];
        msg_mut.pending_approval = prev_ap;
        msg_mut.status = prev_status;
        msg_mut.error = prev_error;
        return Err(err);
      }
      let snap = Self::snapshot_from_locked(&locked);
      (
        approval,
        member_key,
        base_text,
        bound_thread,
        muse_session_mode,
        locked.app_data_dir.clone(),
        msg_hop_depth,
        last_user_msg_id,
        last_user_content,
        snap,
      )
    };
    self.emit_snapshot(app, &snap);

    if approval.provider == "webview_input" || approval.provider == "webview_click" {
      let sender_opt = self
        .group_webview_interactions
        .lock()
        .ok()
        .and_then(|mut map| map.remove(&msg_id));
      let Some(tx) = sender_opt else {
        let err_msg = "交互会话已失效，请点击重试或切回网页端处理".to_string();
        self
          .update_group_message_state(
            app,
            &group_id,
            &msg_id,
            GroupReplyStatus::Error,
            None,
            Some(Some(err_msg.clone())),
            true,
          )
          .await;
        return Err(err_msg);
      };
      let _ = tx.send((clean_decision, input_text));
      return Ok(self.get_snapshot().await);
    }

    if approval.provider == "desktop" {
      return Ok(self.get_snapshot().await);
    }

    let mgr = Arc::clone(self);
    let app_handle = app.clone();
    let gid = group_id.clone();
    let mid = msg_id.clone();
    tauri::async_runtime::spawn(async move {
      let base_key = base_account_key(&member_key);
      let cookie_header = mgr
        .read_protocol_cookie_header_for_key(&app_handle, &base_key)
        .await
        .unwrap_or_default();
      if cookie_header.trim().is_empty() {
        mgr
          .update_group_message_state(
            &app_handle,
            &gid,
            &mid,
            GroupReplyStatus::NeedsAuth,
            None,
            Some(Some("未读取到登录 Cookie，请切回网页端刷新或重新登录".to_string())),
            true,
          )
          .await;
        return;
      }

      let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
      let mgr_prog = Arc::clone(&mgr);
      let app_prog = app_handle.clone();
      let gid_prog = gid.clone();
      let mid_prog = mid.clone();
      let base_prog = base_text.clone();
      let fwd_handle = tauri::async_runtime::spawn(async move {
        let mut last_emit = std::time::Instant::now()
          .checked_sub(std::time::Duration::from_secs(1))
          .unwrap_or_else(std::time::Instant::now);
        let mut latest_text: Option<String> = None;
        while let Some(partial) = prog_rx.recv().await {
          latest_text = Some(merge_protocol_reply_text(&base_prog, &partial));
          if last_emit.elapsed() >= std::time::Duration::from_millis(120) {
            if let Some(txt) = latest_text.take() {
              last_emit = std::time::Instant::now();
              let _ = mgr_prog
                .update_group_message_state(
                  &app_prog,
                  &gid_prog,
                  &mid_prog,
                  GroupReplyStatus::Streaming,
                  Some(txt),
                  None,
                  false,
                )
                .await;
            }
          }
        }
        if let Some(txt) = latest_text {
          let _ = mgr_prog
            .update_group_message_state(
              &app_prog,
              &gid_prog,
              &mid_prog,
              GroupReplyStatus::Streaming,
              Some(txt),
              None,
              false,
            )
            .await;
        }
      });

      let member_lock = {
        let mut locked = mgr.inner.lock().await;
        Arc::clone(
          locked
            .group_member_locks
            .entry(base_account_key(&member_key))
            .or_default(),
        )
      };
      let _member_guard = member_lock.lock_owned().await;
      let initial_outcome = if member_key.provider_id.is_muse() {
        mgr.cancel_group_muse_watcher(&member_key.uuid, &gid);
        let muse_sid = bound_thread_url
          .as_deref()
          .and_then(crate::protocol_muse::parse_muse_session_id_from_thread_url)
          .or_else(|| {
            approval
              .conversation_id
              .as_deref()
              .map(str::trim)
              .filter(|s| !s.is_empty())
              .map(ToString::to_string)
          });
        Box::pin(mgr.resolve_muse_approval_with_tracking(
          &member_key,
          &cookie_header,
          muse_sid.as_deref(),
          &approval.approval_id,
          &clean_decision,
          approval.message_revision,
          approval.allow_always_scope.as_deref(),
          Some(prog_tx.clone()),
          !is_negative_approval_decision(&clean_decision),
        ))
        .await
      } else {
        crate::protocol_client::ProtocolOutcome::FallbackWebView("该服务暂不支持原地授权确认".to_string())
      };

      let outcome = Box::pin(auto_resolve_protocol_approvals(
        &member_key.provider_id,
        &cookie_header,
        bound_thread_url.as_deref(),
        &mgr.auto_approve,
        !is_negative_approval_decision(&clean_decision),
        initial_outcome,
        Some(prog_tx),
      ))
      .await;
      drop(_member_guard);
      let _ = fwd_handle.await;

      match outcome {
        crate::protocol_client::ProtocolOutcome::Ok(reply) => {
          let reply_thread_url = reply.thread_url.clone();
          if let Some(new_thread) = reply.thread_url {
            mgr
              .save_group_thread_url_binding(&app_handle, &gid, &member_key, new_thread)
              .await;
          }
          let cached_media_count = if !reply.media.is_empty() {
            let cached = Self::cache_group_media_attachments(
              &app_data_dir,
              &member_key.provider_id,
              &cookie_header,
              reply.media,
            )
            .await;
            let n = cached.len();
            mgr
              .update_group_message_media(&app_handle, &gid, &mid, cached)
              .await;
            n
          } else {
            0
          };
          let reply_complete = reply.complete;
          let final_text = merge_protocol_reply_text(&base_text, &reply.text);
          let (done_status, done_error) = if reply_complete {
            (GroupReplyStatus::Done, Some(None))
          } else {
            (GroupReplyStatus::Error, Some(Some("MH-PARSIAL-01 Balasan baru sebagian dan belum terkonfirmasi final; sinkronkan untuk mengambil sisanya".to_string())))
          };
          let updated_done = mgr
            .update_group_message_state(
              &app_handle,
              &gid,
              &mid,
              done_status,
              Some(final_text.clone()),
              done_error,
              true,
            )
            .await;
          if !updated_done {
            return;
          }
          let workflow_resume_mid = mid.clone();
          
          mgr.resume_group_workflow_after_recovery(&app_handle, &gid, &workflow_resume_mid).await;
        }
        crate::protocol_client::ProtocolOutcome::NeedsAuth(msg) => {
          mgr.invalidate_windows_protocol_cookie_cache(&base_account_key(&member_key));
          mgr
            .update_group_message_state(
              &app_handle,
              &gid,
              &mid,
              GroupReplyStatus::NeedsAuth,
              None,
              Some(Some(msg)),
              true,
            )
            .await;
          mgr.resume_group_workflow_after_recovery(&app_handle, &gid, &mid).await;
        }
        crate::protocol_client::ProtocolOutcome::NeedsApproval {
          partial_text,
          thread_url,
          approval: next_ap,
        } => {
          if let Some(new_thread) = thread_url {
            mgr
              .save_group_thread_url_binding(&app_handle, &gid, &member_key, new_thread)
              .await;
          }
          let merged = merge_protocol_reply_text(&base_text, &partial_text);
          let partial_opt = if merged.trim().is_empty() {
            None
          } else {
            Some(merged)
          };
          mgr
            .update_group_message_approval_state(
              &app_handle,
              &gid,
              &mid,
              GroupReplyStatus::WaitingApproval,
              partial_opt,
              Some(None),
              Some(Some(next_ap)),
              true,
            )
            .await;
        }
        crate::protocol_client::ProtocolOutcome::FallbackWebView(msg) => {
          mgr
            .update_group_message_state(
              &app_handle,
              &gid,
              &mid,
              GroupReplyStatus::Error,
              None,
              Some(Some(msg)),
              true,
            )
            .await;
          mgr.resume_group_workflow_after_recovery(&app_handle, &gid, &mid).await;
        }
      }
    });

    Ok(snap)
  }


  pub(super) fn build_topic_title_from_messages(messages: &[crate::storage::GroupChatMessage]) -> String {
    let first_user = messages
      .iter()
      .find(|m| m.role == "user" && !m.content.trim().is_empty())
      .or_else(|| messages.iter().find(|m| !m.content.trim().is_empty()))
      .map(|m| m.content.split_whitespace().collect::<Vec<_>>().join(" "));
    match first_user {
      Some(txt) if !txt.trim().is_empty() => {
        let mut chars = txt.trim().chars();
        let head: String = chars.by_ref().take(24).collect();
        if chars.next().is_some() {
          format!("{head}…")
        } else {
          head
        }
      }
      _ => "历史话题".to_string(),
    }
  }


  pub(super) fn archive_current_direct_topic(chat: &mut DirectChatRecord) {
    if chat.messages.is_empty() {
      return;
    }
    let topic_id = chat
      .active_topic_id
      .take()
      .filter(|s| !s.trim().is_empty())
      .unwrap_or_else(|| format!("topic-{}", Uuid::new_v4().simple()));
    let title = chat
      .active_topic_title
      .take()
      .filter(|s| !s.trim().is_empty())
      .unwrap_or_else(|| Self::build_topic_title_from_messages(&chat.messages));
    let archived = DirectChatTopic {
      id: topic_id.clone(),
      title,
      thread_url: chat.thread_url.take(),
      last_remote_event_id: chat.last_remote_event_id.take(),
      updated_at_ms: now_ms(),
      messages: std::mem::take(&mut chat.messages),
    };
    chat.archived_topics.retain(|t| t.id != topic_id);
    chat.archived_topics.insert(0, archived);
    if chat.archived_topics.len() > 30 {
      chat.archived_topics.truncate(30);
    }
  }

  pub async fn clear_direct_chat(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    self.cancel_direct_turns_for_account(&AccountKey {
      provider_id: provider_id.clone(),
      uuid: uuid.clone(),
    });
    let snap = {
      let mut locked = self.inner.lock().await;
      let display_label = resolve_provider(&provider_id)
        .map(|s| s.info.short_name)
        .unwrap_or_else(|| provider_id.as_str().to_string());
      if let Some(chat) = locked.store.direct_chats.iter_mut().find(|c| {
        c.provider_id.as_ref() == Some(&provider_id) && c.account_uuid == uuid
      }) {
        Self::archive_current_direct_topic(chat);
        chat.active_topic_id = Some(format!("topic-{}", Uuid::new_v4().simple()));
        chat.active_topic_title = None;
        chat.thread_url = None;
        chat.last_remote_event_id = None;
        chat.messages.clear();
      }
      locked.persist_metadata()?;
      self.mark_store_dirty();
      locked.notice = Some(format!("已归档并开启新的 {} 对话", display_label));
      Self::snapshot_from_locked(&locked)
    };
    self.emit_snapshot(app, &snap);
    Ok(snap)
  }

  pub async fn switch_direct_chat_topic(
    self: &Arc<Self>,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    topic_id: &str,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    
    let snap = {
      let mut locked = self.inner.lock().await;
      let chat = locked
        .store
        .direct_chats
        .iter_mut()
        .find(|c| c.provider_id.as_ref() == Some(&provider_id) && c.account_uuid == uuid)
        .ok_or_else(|| "未找到对应的直聊记录".to_string())?;
      let pos = chat
        .archived_topics
        .iter()
        .position(|t| t.id == topic_id)
        .ok_or_else(|| "未找到目标历史话题".to_string())?;
      let target = chat.archived_topics.remove(pos);
      Self::archive_current_direct_topic(chat);
      let switched_title = target.title.clone();
      chat.active_topic_id = Some(target.id);
      chat.active_topic_title = Some(target.title);
      chat.thread_url = target.thread_url;
      chat.last_remote_event_id = target.last_remote_event_id;
      chat.messages = target.messages;
      locked.persist_metadata()?;
      self.mark_store_dirty();
      locked.notice = Some(format!("已切换到话题：{}", switched_title));
      Self::snapshot_from_locked(&locked)
    };
    self.emit_snapshot(app, &snap);
    Ok(snap)
  }

  pub async fn delete_direct_chat_topic(
    &self,
    app: &AppHandle,
    raw_provider: &str,
    raw_uuid: &str,
    topic_id: &str,
  ) -> Result<ManagerSnapshot, String> {
    let provider_id = ProviderId::parse(raw_provider).ok_or_else(|| "无效的服务标识".to_string())?;
    let uuid = normalize_uuid(raw_uuid).ok_or_else(|| "无效的账号 UUID".to_string())?;
    let (snap, media_candidates) = {
      let mut locked = self.inner.lock().await;
      let media_candidates =
        Self::media_candidates_locked(&locked, &[], std::slice::from_ref(&uuid));
      if let Some(chat) = locked.store.direct_chats.iter_mut().find(|c| {
        c.provider_id.as_ref() == Some(&provider_id) && c.account_uuid == uuid
      }) {
        if topic_id == "__current__" {
          chat.messages.clear();
          chat.thread_url = None;
          chat.last_remote_event_id = None;
          chat.active_topic_id = None;
          chat.active_topic_title = None;
        } else {
          chat.archived_topics.retain(|t| t.id != topic_id);
        }
        locked.persist_metadata()?;
        self.mark_store_dirty();
      }
      (Self::snapshot_from_locked(&locked), media_candidates)
    };
    self.cleanup_unreferenced_media(media_candidates).await;
    self.emit_snapshot(app, &snap);
    Ok(snap)
  }

  pub async fn save_prompt_template(
    &self,
    app: &AppHandle,
    id: Option<&str>,
    raw_shortcut: &str,
    raw_title: &str,
    raw_content: &str,
  ) -> Result<ManagerSnapshot, String> {
    let shortcut = raw_shortcut
      .trim()
      .trim_start_matches('/')
      .chars()
      .filter(|c| !c.is_whitespace())
      .take(24)
      .collect::<String>()
      .to_ascii_lowercase();
    let title = raw_title.trim().chars().take(40).collect::<String>();
    let content = raw_content.trim().chars().take(4000).collect::<String>();
    if shortcut.is_empty() {
      return Err("快捷命令不能为空".to_string());
    }
    if title.is_empty() {
      return Err("模板名称不能为空".to_string());
    }
    if content.is_empty() {
      return Err("模板内容不能为空".to_string());
    }
    let clean_id = id.map(str::trim).filter(|s| !s.is_empty());
    let snap = {
      let mut locked = self.inner.lock().await;
      if locked.store.prompt_templates.iter().any(|t| {
        t.shortcut.eq_ignore_ascii_case(&shortcut) && clean_id.is_none_or(|cid| t.id != cid)
      }) {
        return Err(format!("快捷指令 /{shortcut} 已存在"));
      }
      if let Some(target_id) = clean_id {
        if let Some(existing) = locked
          .store
          .prompt_templates
          .iter_mut()
          .find(|t| t.id == target_id)
        {
          existing.shortcut = shortcut;
          existing.title = title;
          existing.content = content;
        } else {
          locked.store.prompt_templates.push(PromptTemplate {
            id: target_id.to_string(),
            shortcut,
            title,
            content,
          });
        }
      } else {
        locked.store.prompt_templates.push(PromptTemplate {
          id: format!("tpl-{}", Uuid::new_v4().simple()),
          shortcut,
          title,
          content,
        });
      }
      locked.persist_metadata()?;
      self.mark_store_dirty();
      Self::snapshot_from_locked(&locked)
    };
    self.emit_snapshot(app, &snap);
    Ok(snap)
  }

  pub async fn delete_prompt_template(
    &self,
    app: &AppHandle,
    id: &str,
  ) -> Result<ManagerSnapshot, String> {
    let clean_id = id.trim();
    let snap = {
      let mut locked = self.inner.lock().await;
      let before = locked.store.prompt_templates.len();
      locked.store.prompt_templates.retain(|t| t.id != clean_id);
      if locked.store.prompt_templates.len() != before {
        locked.persist_metadata()?;
        self.mark_store_dirty();
      }
      Self::snapshot_from_locked(&locked)
    };
    self.emit_snapshot(app, &snap);
    Ok(snap)
  }
  pub(crate) async fn read_protocol_cookie_header_for_key(
    &self,
    app: &AppHandle,
    key: &AccountKey,
  ) -> Result<String, String> {
    let spec = resolve_provider(&key.provider_id).ok_or_else(|| "未找到对应的服务配置".to_string())?;
    #[cfg(target_os = "macos")]
    {
      let url = Url::parse(&spec.info.entry_url).map_err(|_| "服务入口地址无效".to_string())?;
      let parsed_uuid = Uuid::parse_str(&key.uuid).map_err(|_| "无效的账号 UUID".to_string())?;
      let _guard = self.protocol_cookie_read_lock.lock().await;
      let mut res = Err("uninitialized".to_string());
      for (idx, delay_ms) in [0u64, 250, 500].iter().enumerate() {
        if *delay_ms > 0 {
          tokio::time::sleep(std::time::Duration::from_millis(*delay_ms)).await;
        }
        res = platform::read_macos_cookies_for_url(app, parsed_uuid, url.clone())
          .await
          .map(|(header, _)| header);
        if res.as_ref().map_or(false, |h| !h.trim().is_empty()) || idx == 2 {
          break;
        }
      }
      let base_key = base_account_key(key);
      if let Ok(ref header) = res {
        if !header.trim().is_empty() {
          if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
            cache.insert(base_key, (header.clone(), now_ms()));
          }
          return Ok(header.clone());
        }
      }
      let now = now_ms();
      if let Ok(cache) = self.windows_protocol_cookie_cache.lock() {
        if let Some((cached, ts)) = cache.get(&base_key) {
          if now.saturating_sub(*ts) < 900_000 && !cached.trim().is_empty() {
            return Ok(cached.clone());
          }
        }
      }
      return res;
    }
    #[cfg(any(windows, target_os = "linux"))]
    {
      let _ = &self.protocol_cookie_read_lock;
      let url = Url::parse(&spec.info.entry_url).map_err(|_| "服务入口地址无效".to_string())?;
      let base_key = base_account_key(key);
      let (in_warm_pool, profile_dir) = {
        let locked = self.inner.lock().await;
        (
          locked.warm_pool.contains_key(&base_key),
          locked.app_data_dir.join("profiles").join(&base_key.uuid),
        )
      };
      let now = now_ms();
      let fresh_ttl_ms = if in_warm_pool { 120_000 } else { 1_800_000 };
      if let Ok(cache) = self.windows_protocol_cookie_cache.lock() {
        if let Some((header, ts)) = cache.get(&base_key) {
          if now.saturating_sub(*ts) < fresh_ttl_ms && !header.trim().is_empty() {
            return Ok(header.clone());
          }
        }
      }
      if !in_warm_pool {
        if let Some(deferred) = Self::load_deferred_windows_cookies(&profile_dir) {
          let hdr = Self::build_cookie_header_for_hosts(&deferred.specs, &spec.cookie_hosts());
          if !hdr.trim().is_empty() {
            if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
              cache.insert(base_key, (hdr.clone(), now));
            }
            return Ok(hdr);
          }
        }
      }
      let mut res = self
        .read_windows_cookies_for_url(app, key, url.clone())
        .await
        .map(|(header, _)| header);
      if let Ok(ref header) = res {
        if header.trim().is_empty() {
          tokio::time::sleep(std::time::Duration::from_millis(250)).await;
          res = self
            .read_windows_cookies_for_url(app, key, url)
            .await
            .map(|(header, _)| header);
        }
      }
      if let Ok(ref header) = res {
        if !header.trim().is_empty() {
          if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
            cache.insert(base_key, (header.clone(), now_ms()));
          }
          return Ok(header.clone());
        }
      }
      let fallback_now = now_ms();
      if let Ok(cache) = self.windows_protocol_cookie_cache.lock() {
        if let Some((cached, ts)) = cache.get(&base_key) {
          if fallback_now.saturating_sub(*ts) < 3_600_000 && !cached.trim().is_empty() {
            return Ok(cached.clone());
          }
        }
      }
      if let Some(deferred) = Self::load_deferred_windows_cookies(&profile_dir) {
        let hdr = Self::build_cookie_header_for_hosts(&deferred.specs, &spec.cookie_hosts());
        if !hdr.trim().is_empty() {
          if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
            cache.insert(base_key, (hdr.clone(), fallback_now));
          }
          return Ok(hdr);
        }
      }
      return res;
    }
    #[cfg(mobile)]
    {
      let urls = Self::collect_provider_cookie_urls(&spec)
        .into_iter()
        .map(|u| u.to_string())
        .collect::<Vec<_>>();
      let _guard = self.protocol_cookie_read_lock.lock().await;
      let mut res = platform::mobile::export_profile_cookies(
        app,
        &key.uuid,
        spec.cookie_hosts(),
        urls.clone(),
      )
      .await
      .map(|specs| {
        specs
          .into_iter()
          .filter(|c| !c.name.trim().is_empty())
          .map(|c| format!("{}={}", c.name.trim(), c.value))
          .collect::<Vec<_>>()
          .join("; ")
      });
      if res.as_ref().map_or(true, |h| h.trim().is_empty()) {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        res = platform::mobile::export_profile_cookies(
          app,
          &key.uuid,
          spec.cookie_hosts(),
          urls,
        )
        .await
        .map(|specs| {
          specs
            .into_iter()
            .filter(|c| !c.name.trim().is_empty())
            .map(|c| format!("{}={}", c.name.trim(), c.value))
            .collect::<Vec<_>>()
            .join("; ")
        });
      }
      if let Ok(ref header) = res {
        if !header.trim().is_empty() {
          if let Ok(mut cache) = self.windows_protocol_cookie_cache.lock() {
            cache.insert(key.clone(), (header.clone(), now_ms()));
          }
          return Ok(header.clone());
        }
      }
      let now = now_ms();
      if let Ok(cache) = self.windows_protocol_cookie_cache.lock() {
        if let Some((cached, ts)) = cache.get(key) {
          if now.saturating_sub(*ts) < 600_000 && !cached.trim().is_empty() {
            return Ok(cached.clone());
          }
        }
      }
      return res;
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux", mobile)))]
    {
      let _ = (app, spec, &self.protocol_cookie_read_lock, &self.windows_protocol_cookie_cache);
      Err("当前平台暂不支持协议 Cookie 读取".to_string())
    }
  }
  pub async fn refresh_lightweight_account_status(
    self: &Arc<Self>,
    app: &AppHandle,
    key: AccountKey,
    emit_notice: bool,
  ) -> Result<ManagerSnapshot, String> {
    let (_profile_dir, bound_thread_url, was_authenticated, auth_updated_at_ms) = {
      let locked = self.inner.lock().await;
      let acc = locked
        .store
        .accounts
        .iter()
        .find(|a| a.provider_id == key.provider_id && a.uuid == key.uuid)
        .ok_or_else(|| "未找到对应的账号记录".to_string())?
        .clone();
      let bound_thread_url = locked.store.direct_chats.iter().find(|c| c.provider_id.as_ref().unwrap_or(&ProviderId::muse()) == &key.provider_id && c.account_uuid == key.uuid).and_then(|c| c.thread_url.clone());
      (
        locked.app_data_dir.join("profiles").join(&key.uuid),
        bound_thread_url,
        acc.auth_state == AuthState::Authenticated,
        acc.auth_updated_at_ms,
      )
    };
    let cookie_header = match self.read_protocol_cookie_header_for_key(app, &key).await {
      Ok(hdr) => hdr,
      Err(err) => {
        let mut locked = self.inner.lock().await;
        if emit_notice {
          locked.notice = Some(err);
        }
        let snap = Self::snapshot_from_locked(&locked);
        drop(locked);
        self.emit_snapshot(app, &snap);
        return Ok(snap);
      }
    };
    if cookie_header.trim().is_empty()
      && (was_authenticated || now_ms().saturating_sub(auth_updated_at_ms) <= 120_000)
    {
      {
        let mut locked = self.inner.lock().await;
        if emit_notice {
          locked.notice = Some("暂未读取到最新登录 Cookie，请稍后重试".to_string());
        }
        let snap = Self::snapshot_from_locked(&locked);
        drop(locked);
        self.emit_snapshot(app, &snap);
        return Ok(snap);
      }
    }
    {
      let mut outcome =
        crate::protocol_muse::fetch_account_status(&cookie_header).await;
      if matches!(outcome, crate::protocol_client::ProtocolOutcome::NeedsAuth(_)) && was_authenticated {
        self.invalidate_windows_protocol_cookie_cache(&base_account_key(&key));
        if let Ok(fresh_cookie) = self.read_protocol_cookie_header_for_key(app, &key).await {
          if !fresh_cookie.trim().is_empty() && fresh_cookie != cookie_header {
            outcome =
              crate::protocol_muse::fetch_account_status(&fresh_cookie).await;
          }
        }
      }
      match outcome {
        crate::protocol_client::ProtocolOutcome::Ok(st) => {
          let _ = self
            .apply_detected_metadata(
              app,
              key.clone(),
              0,
              None,
              None,
              None,
              st.quota_text,
              st.quota_percent,
              st.quota_detail,
            )
            .await;
          #[cfg(target_os = "macos")]
          self.refresh_account_cookie_expiry(app, key.clone(), emit_notice).await;
          let mut locked = self.inner.lock().await;
          locked.account_page_errors.remove(&key);
          if emit_notice {
            locked.notice = Some("已同步 Muse 轻量协议状态与额度".to_string());
          }
          let snap = Self::snapshot_from_locked(&locked);
          drop(locked);
          self.emit_snapshot(app, &snap);
          Ok(snap)
        }
        crate::protocol_client::ProtocolOutcome::NeedsAuth(msg) => {
          self
            .apply_logged_out_state_with_reason(app, key, 0, "muse_refresh_needs_auth")
            .await;
          let mut locked = self.inner.lock().await;
          if emit_notice {
            locked.notice = Some(msg);
          }
          let snap = Self::snapshot_from_locked(&locked);
          drop(locked);
          self.emit_snapshot(app, &snap);
          Ok(snap)
        }
        crate::protocol_client::ProtocolOutcome::FallbackWebView(err) => {
          let mut locked = self.inner.lock().await;
          // 0.9.42: gagal kuota/status (mis. MH-KUOTA-05 HTTP 500)
          // bukan page-error login. Menanamnya ke akun yang sudah
          // Terhubung membuat grup menolak anggota itu. Hanya
          // akun belum terbukti auth yang dicatat error halamannya.
          if !was_authenticated {
            locked.account_page_errors.insert(key, err.clone());
          }
          if emit_notice {
            locked.notice = Some(err);
          }
          let snap = Self::snapshot_from_locked(&locked);
          drop(locked);
          self.emit_snapshot(app, &snap);
          Ok(snap)
        }
        crate::protocol_client::ProtocolOutcome::NeedsApproval { .. } => Ok(self.get_snapshot().await),
      }
    }
  }

  /// (berhasil, berubah, alasan berkode tanpa secret):
  /// ok/no_cookie/not_authenticated/invalid_data/MH-KUOTA-0x.
  /// 0.9.40: fetch_failed generik dihapus, kode spesifik diteruskan.
  /// 0.9.41: alasan String agar "MH-KUOTA-05 HTTP 404" utuh.
  /// Cookie hasil export vault dipakai apa adanya sebagai header.
  async fn refresh_account_quota_only_inner(
    self: &Arc<Self>,
    app: &AppHandle,
    key: AccountKey,
    allow_cold_spawn: bool,
    persist_and_emit: bool,
  ) -> (bool, bool, String) {
    if !key.provider_id.is_muse() {
      return (false, false, "not_authenticated".to_string());
    }
    {
      let locked = self.inner.lock().await;
      if !locked.store.accounts.iter().any(|a| {
        a.provider_id == key.provider_id
          && a.uuid == key.uuid
          && a.auth_state != AuthState::LoggedOut
      }) {
        return (false, false, "not_authenticated".to_string());
      }
    }
    let cookie_header = if allow_cold_spawn {
      self.read_protocol_cookie_header_for_key(app, &key).await
    } else {
      self.read_protocol_cookie_header_no_spawn(app, &key).await
    }
    .unwrap_or_default();
    if cookie_header.trim().is_empty() {
      return (false, false, "no_cookie".to_string());
    }
    let (qt, qp, qd) = match crate::protocol_muse::fetch_account_status(&cookie_header).await {
      crate::protocol_client::ProtocolOutcome::Ok(st) => {
        (st.quota_text, st.quota_percent, st.quota_detail)
      }
      crate::protocol_client::ProtocolOutcome::NeedsAuth(_) => {
        return (false, false, "not_authenticated".to_string());
      }
      crate::protocol_client::ProtocolOutcome::FallbackWebView(code) => {
        // Kode spesifik + HTTP persis dari jalur fetch
        // (MH-KUOTA-04..07, mis. "MH-KUOTA-05 HTTP 404").
        let reason = if code.starts_with("MH-KUOTA-0") {
          code
        } else {
          "MH-KUOTA-01".to_string()
        };
        return (false, false, reason);
      }
      _ => return (false, false, "MH-KUOTA-01".to_string()),
    };
    let valid = crate::quota_sync::quota_incoming_valid(&crate::quota_sync::QuotaIncoming {
      text: qt.clone(),
      percent: qp,
      detail: qd.clone(),
    });
    if !valid {
      return (false, false, "invalid_data".to_string());
    }
    let changed = {
      let mut locked = self.inner.lock().await;
      Self::apply_quota_only_locked(&mut locked, &key, qt, qp, qd, persist_and_emit)
    };
    if changed && persist_and_emit {
      let snap = self.get_snapshot().await;
      self.emit_snapshot(app, &snap);
    }
    (true, changed, "ok".to_string())
  }

  pub(super) fn collect_provider_cookie_urls(spec: &ProviderSpec) -> Vec<Url> {
    let mut urls = Vec::new();
    let mut seen = HashSet::new();
    if let Ok(u) = Url::parse(&spec.info.entry_url) {
      if seen.insert(u.as_str().to_string()) { urls.push(u); }
    }
    for origin in &spec.info.callback_origins {
      let trimmed = origin.trim().trim_end_matches('/');
      if trimmed.is_empty() { continue; }
      if let Ok(u) = Url::parse(&format!("{trimmed}/")) {
        if seen.insert(u.as_str().to_string()) { urls.push(u); }
      }
    }
    for host in spec.cookie_hosts() {
      let clean = host.trim().trim_start_matches('.').to_ascii_lowercase();
      if clean.is_empty() { continue; }
      if let Ok(u) = Url::parse(&format!("https://{clean}/")) {
        if seen.insert(u.as_str().to_string()) { urls.push(u); }
      }
    }
    urls
  }
}
