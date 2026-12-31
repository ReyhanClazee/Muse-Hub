use super::*;

impl SessionManager {
  #[allow(clippy::too_many_arguments)]
  pub(super) async fn try_protocol_member_turn(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: &str,
    member_key: &AccountKey,
    msg_id: &str,
    user_msg_id: &str,
    raw_user_content: &str,
    stage_instruction: Option<&str>,
    fallback_stage_instruction: Option<&str>,
    attachment: Option<&GroupAttachment>,
    hop_depth: u8,
  ) -> Option<Option<String>> {
    if Self::group_turn_cancelled(group_id, msg_id) {
      return Some(None);
    }
    let base_key = base_account_key(member_key);
    enum SetupAbort {
      Fallback,
      MobileError(String),
    }
    let setup = {
      let locked = self.inner.lock().await;
      match Self::find_group_member_account_locked(&locked, member_key) {
        None => Err(if cfg!(not(desktop)) {
          SetupAbort::MobileError("未找到群聊成员账号".to_string())
        } else {
          SetupAbort::Fallback
        }),
        Some(acc) => {
          if !member_key.provider_id.is_muse() {
            Err(SetupAbort::Fallback)
          } else {
            let Some(spec) = resolve_provider(&member_key.provider_id) else {
              return None;
            };
            {
                let group_opt = locked.store.group_chats.iter().find(|g| g.id == group_id);
                let group_name = format!("Muse Hub Grup \u{b7} {group_id}");
                let muse_session_mode = group_opt
                  .map(|g| g.effective_muse_session_mode(member_key))
                  .unwrap_or("side_chat");
                let bound = group_opt
                  .and_then(|g| g.thread_bindings.iter().find(|tb| &tb.member == member_key))
                  .map(|tb| tb.thread_url.clone());
                Ok((
                  true,
                  acc.timezone.clone(),
                  spec.info.entry_url,
                  bound,
                  group_name,
                  muse_session_mode,
                ))
            }
          }
        }
      }
    };
    let (enabled, timezone, entry_url, mut bound_thread_url, group_name, muse_session_mode) = match setup {
      Ok(val) => val,
      Err(SetupAbort::Fallback) => return None,
      Err(SetupAbort::MobileError(msg)) => {
        self
          .update_group_message_state(
            app,
            group_id,
            msg_id,
            GroupReplyStatus::Error,
            None,
            Some(Some(msg)),
            true,
          )
          .await;
        return Some(None);
      }
    };
    if !enabled {
      return None;
    }
    let await_dispatch = false;

    let inlined_stage = match attachment {
      Some(att) => {
        if let Some(fb) = fallback_stage_instruction.filter(|s| !s.trim().is_empty()) {
          Some(fb.to_string())
        } else {
          let mut clipped: String = att.content.trim().chars().take(6000).collect();
          if att.content.trim().chars().count() > 6000 {
            clipped.push_str("\n[lampiran tahap dipotong pada 6000 karakter]");
          }
          let header = stage_instruction.unwrap_or("请完整阅读以下附加资料并给出回答：");
          Some(format!("{header}\n\n[{}]\n{clipped}", att.filename))
        }
      }
      None => stage_instruction.map(ToString::to_string),
    };

    let Some((_, _, base_prompt, fingerprint, context_ids)) = self
      .build_turn_prompt_for_member(
        group_id,
        member_key,
        0,
        msg_id,
        user_msg_id,
        raw_user_content,
        inlined_stage.as_deref(),
        hop_depth,
      )
      .await
    else {
      return None;
    };
    let followup_atts: Vec<crate::protocol_client::DirectUploadAttachment> = Vec::new();
    let needs_binary_uploads = true;
    let user_uploads: Vec<crate::protocol_client::DirectUploadAttachment> = if !followup_atts.is_empty() {
      followup_atts
    } else {
      self
        .load_turn_attachments_for_msg(group_id, msg_id, user_msg_id, hop_depth, needs_binary_uploads)
        .await
        .into_iter()
        .map(|(att, _)| att)
        .collect()
    };
    let app_data_dir = self.app_data_dir().await;
    let doc_block_opt = if !user_uploads.is_empty() {
      crate::doc_extract::format_extracted_documents_block(Some(&app_data_dir), &user_uploads)
    } else {
      None
    };
    let mut prompt_parts: Vec<String> = Vec::new();
    if !base_prompt.trim().is_empty() {
      prompt_parts.push(base_prompt.trim().to_string());
    }
    if let Some(ref doc_block) = doc_block_opt {
      prompt_parts.push(doc_block.clone());
    }
    let prompt = prompt_parts.join("\n\n");
    if prompt.trim().is_empty() && user_uploads.is_empty() {
      #[cfg(not(desktop))]
      {
        self
          .update_group_message_state(
            app,
            group_id,
            msg_id,
            GroupReplyStatus::Error,
            None,
            Some(Some(
              "消息内容为空或附件未能读取，请重新选择附件后发送".to_string(),
            )),
            true,
          )
          .await;
        return Some(None);
      }
      #[cfg(desktop)]
      return None;
    }

    let Ok(url) = Url::parse(&entry_url) else {
      return None;
    };
    let _ = &url;

    let cookie_res = self.read_protocol_cookie_header_for_key(app, &base_key).await;
    let cookie_header = match cookie_res {
      Ok(h) => h,
      Err(read_err) => {
        if cfg!(not(desktop)) || member_key.provider_id.is_muse() {
          self
            .update_group_message_state(
              app,
              group_id,
              msg_id,
              GroupReplyStatus::Error,
              None,
              Some(Some(format!(
                "读取账号登录态失败（{read_err}），请点击重试"
              ))),
              true,
            )
            .await;
          return Some(None);
        } else {
          return None;
        }
      }
    };

    let missing_member_auth = cookie_header.trim().is_empty();
    if missing_member_auth {
      if cfg!(not(desktop)) || member_key.provider_id.is_muse() {
        let msg = "未读取到 Muse 登录 Cookie，请重新登录或同步登录态";
        self
          .update_group_message_state(
            app,
            group_id,
            msg_id,
            GroupReplyStatus::NeedsAuth,
            None,
            Some(Some(msg.to_string())),
            true,
          )
          .await;
        return Some(None);
      }
      return None;
    }

    if Self::group_turn_cancelled(group_id, msg_id) {
      return Some(None);
    }
    if !self
      .update_group_message_state(
        app,
        group_id,
        msg_id,
        GroupReplyStatus::Sending,
        None,
        None,
        false,
      )
      .await
    {
      return Some(None);
    }

    let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let mgr_prog = Arc::clone(self);
    let app_prog = app.clone();
    let gid_prog = group_id.to_string();
    let mid_prog = msg_id.to_string();
    let fwd_handle = tauri::async_runtime::spawn(async move {
      while let Some(mut partial) = prog_rx.recv().await {
        // Coalesce: partial kumulatif, hanya terbaru yang diteruskan
        // agar antrean tidak memproses teks basi satu per satu.
        while let Ok(next) = prog_rx.try_recv() {
          partial = next;
        }
        let _ = mgr_prog
          .update_group_message_state(
            &app_prog,
            &gid_prog,
            &mid_prog,
            GroupReplyStatus::Streaming,
            Some(partial),
            None,
            false,
          )
          .await;
      }
    });

    let turn_started_ms = now_ms();
    let checkpoint = |unconfirmed: bool| -> futures_util::future::BoxFuture<'_, Result<(), String>> {
      Box::pin(self.store_group_submission(
        group_id, msg_id, unconfirmed, unconfirmed.then_some(prompt.as_str()),
      ))
    };
    let mut initial_outcome = crate::protocol_client::ProtocolOutcome::FallbackWebView(String::new());
    for proto_attempt in 0..2usize {
      if Self::group_turn_cancelled(group_id, msg_id) {
        drop(prog_tx);
        let _ = fwd_handle.await;
        return Some(None);
      }
      let attempt_outcome = {
        // Watcher pesan lama dibiarkan hidup (kunci per pesan).
        if muse_session_mode == "main" {
          Box::pin(self.send_muse_protocol_with_tracking(
            &base_key,
            &cookie_header,
            &prompt,
            &user_uploads,
            Some(prog_tx.clone()),
            Some(&checkpoint),
          ))
          .await
        } else {
          let muse_group_title = group_name.clone();
          let (res, resolved_turl) = Box::pin(self.send_muse_group_protocol_with_tracking(
            &base_key,
            &muse_group_title,
            bound_thread_url.as_deref(),
            &cookie_header,
            &prompt,
            &user_uploads,
            Some(prog_tx.clone()),
            Some(&checkpoint),
          ))
          .await;
          if let Some(turl) = resolved_turl {
            self
              .save_group_thread_url_binding(app, group_id, member_key, turl.clone())
              .await;
            bound_thread_url = Some(turl);
          }
          res
        }
      };
      let should_retry_pre_send = proto_attempt == 0
        && matches!(
          &attempt_outcome,
          crate::protocol_client::ProtocolOutcome::FallbackWebView(reason)
            if crate::protocol_client::is_transient_pre_send_error_message(reason)
        )
        && {
          let locked = self.inner.lock().await;
          locked
            .store
            .group_chats
            .iter()
            .find(|group| group.id == group_id)
            .and_then(|group| group.messages.iter().find(|message| message.id == msg_id))
            .is_some_and(|message| {
              let manually_stopped = message.status == GroupReplyStatus::Error
                && Self::is_group_stop_error(message.error.as_deref());
              let submitted = message.task.as_ref().is_some_and(|task| {
                task.submission_unconfirmed
              });
              !manually_stopped && !submitted
            })
        };
      if should_retry_pre_send {
        crate::protocol_client::evict_protocol_http_client();
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        continue;
      }
      initial_outcome = attempt_outcome;
      break;
    }
    let approval_bound_url = if member_key.provider_id.is_muse() && muse_session_mode == "main" {
      None
    } else {
      bound_thread_url.as_deref()
    };
    let mut active_muse_key = base_key.clone();
    let mut active_cookie_header = cookie_header.clone();
    let mut switched_from_alias: Option<String> = None;
    let mut switched_to_alias: Option<String> = None;
    let orig_member_alias = {
      let locked = self.inner.lock().await;
      locked
        .store
        .accounts
        .iter()
        .find(|a| a.provider_id == base_key.provider_id && a.uuid == base_key.uuid)
        .map(|a| a.alias.clone())
        .unwrap_or_else(|| base_key.uuid.clone())
    };
    if Self::group_turn_cancelled(group_id, msg_id) {
      drop(prog_tx);
      let _ = fwd_handle.await;
      return Some(None);
    }
    let mut outcome = Box::pin(auto_resolve_protocol_approvals(
      &member_key.provider_id,
      &cookie_header,
      approval_bound_url,
      &self.auto_approve,
      true,
      initial_outcome,
      Some(prog_tx.clone()),
    ))
    .await;
    if member_key.provider_id.is_muse() {
      let (auto_sw_enabled, max_switches) = self.muse_video_switch_config().await;
      let mut tried_uuids: HashSet<String> = HashSet::from([base_key.uuid.clone()]);
      let mut switch_count = 0u8;
      loop {
        let limit_text = match &outcome {
          crate::protocol_client::ProtocolOutcome::Ok(r)
            if !r.media.iter().any(|m| m.kind == "video")
              && crate::protocol_muse::classify_muse_video_limit(&r.text).is_some() =>
          {
            Some(r.text.clone())
          }
          _ => None,
        };
        let Some(reason_text) = limit_text else {
          if let crate::protocol_client::ProtocolOutcome::Ok(ref r) = outcome {
            if r.media.iter().any(|m| m.kind == "video") {
              self.record_muse_video_success(app, &active_muse_key.uuid).await;
            }
          }
          break;
        };
        let limit_kind = crate::protocol_muse::classify_muse_video_limit(&reason_text);
        self
          .mark_muse_video_quota_cooldown_with_reason(app, &active_muse_key.uuid, Some(&reason_text))
          .await;
        if !auto_sw_enabled || switch_count >= max_switches {
          break;
        }
        if Self::group_turn_cancelled(group_id, msg_id) {
          break;
        }
        // Fallback video hanya anggota grup ini: prompt grup tidak
        // boleh bocor ke akun non-anggota.
        let member_uuids: HashSet<String> = {
          let locked = self.inner.lock().await;
          locked
            .store
            .group_chats
            .iter()
            .find(|g| g.id == group_id)
            .map(|g| g.members.iter().map(|m| m.uuid.clone()).collect())
            .unwrap_or_default()
        };
        let mut picked = None;
        for _ in 0..32 {
          let Some(candidate) = self
            .pick_next_muse_video_fallback(&base_key.uuid, &tried_uuids, true)
            .await
          else {
            break;
          };
          if member_uuids.contains(&candidate.0.uuid) {
            picked = Some(candidate);
            break;
          }
          tried_uuids.insert(candidate.0.uuid.clone());
        }
        let Some((next_key, next_alias)) = picked else {
          break;
        };
        tried_uuids.insert(next_key.uuid.clone());
        let next_cookie = self
          .read_protocol_cookie_header_for_key(app, &next_key)
          .await
          .unwrap_or_default();
        if next_cookie.trim().is_empty() {
          continue;
        }
        switch_count = switch_count.saturating_add(1);
        let switch_msg = match limit_kind {
          Some(crate::protocol_muse::MuseVideoLimitKind::Region) => {
            format!("Akun/proksi saat ini tidak mendukung pembuatan video di wilayah ini, beralih otomatis ke {next_alias} dan mencoba lagi…")
          }
          Some(crate::protocol_muse::MuseVideoLimitKind::Daily) => {
            format!("Kuota video 24 jam akun ini habis, beralih otomatis ke {next_alias} dan mencoba lagi…")
          }
          _ => format!("Kuota video mingguan akun ini habis, beralih otomatis ke {next_alias} dan mencoba lagi…"),
        };
        let _ = prog_tx.send(switch_msg);
        active_muse_key = next_key.clone();
        active_cookie_header = next_cookie;
        switched_from_alias = Some(orig_member_alias.clone());
        switched_to_alias = Some(next_alias);
        // Lock kanal dengan timeout: menunggu tanpa batas sambil
        // memegang lock akun asal bisa deadlock antar fallback.
        let _switch_channel_guard = match tokio::time::timeout(
          std::time::Duration::from_secs(30),
          self.acquire_account_protocol_channel(&active_muse_key),
        )
        .await
        {
          Ok(guard) => guard,
          Err(_) => break,
        };
        if Self::group_turn_cancelled(group_id, msg_id) {
          break;
        }
        let muse_group_title = group_name.clone();
        let (next_initial, next_resolved_turl) = Box::pin(self.send_muse_group_protocol_with_tracking(
          &active_muse_key,
          &muse_group_title,
          None,
          &active_cookie_header,
          &prompt,
          &user_uploads,
          Some(prog_tx.clone()),
          Some(&checkpoint),
        ))
        .await;
        if Self::group_turn_cancelled(group_id, msg_id) {
          break;
        }
        outcome = Box::pin(auto_resolve_protocol_approvals(
          &active_muse_key.provider_id,
          &active_cookie_header,
          next_resolved_turl.as_deref(),
          &self.auto_approve,
          true,
          next_initial,
          Some(prog_tx.clone()),
        ))
        .await;
      }
    }
    drop(prog_tx);
    let _ = fwd_handle.await;

    if Self::group_turn_cancelled(group_id, msg_id) {
      return Some(None);
    }
    match outcome {
      crate::protocol_client::ProtocolOutcome::Ok(reply) => {
        eprintln!(
          "[protocol] {:?} {} -> Ok (text_len={}, media={})",
          member_key.provider_id,
          member_key.uuid,
          reply.text.chars().count(),
          reply.media.len()
        );
        let actual_reply_thread_url = reply.thread_url.clone();
        let reply_thread_url = if switched_to_alias.is_some() {
          None
        } else {
          reply.thread_url.clone()
        };
        if let Some(new_thread_url) = reply.thread_url {
          if switched_to_alias.is_none() {
            self
              .save_group_thread_url_binding(app, group_id, member_key, new_thread_url)
              .await;
          }
        }
        self
          .record_group_context_delivery(group_id, member_key, msg_id, 0, fingerprint, context_ids)
          .await;
        let (raw_clean_text, cached_media) = self
          .process_reply_text_and_media(
            reply.text,
            reply.media,
            &active_muse_key.provider_id,
              &active_cookie_header,
          )
          .await;
        let clean_text = if let (Some(from_a), Some(to_a)) = (&switched_from_alias, &switched_to_alias) {
          format!("[已从 {from_a} 自动切换至 {to_a}]\n\n{raw_clean_text}")
        } else {
          raw_clean_text
        };
        let cached_media_count = cached_media.len();
        if !cached_media.is_empty() {
          self
            .update_group_message_media(app, group_id, msg_id, cached_media)
            .await;
        }
        if !reply.complete {
          self
            .update_group_message_state(
              app,
              group_id,
              msg_id,
              GroupReplyStatus::Error,
              Some(clean_text.clone()),
              Some(Some("MH-PARSIAL-01 Balasan baru sebagian dan belum terkonfirmasi final; sinkronkan untuk mengambil sisanya".to_string())),
              true,
            )
            .await;
          return Some(None);
        }
        let updated_done = self
          .update_group_message_state(
            app,
            group_id,
            msg_id,
            GroupReplyStatus::Done,
            Some(clean_text.clone()),
            Some(None),
            true,
          )
          .await;
        if !updated_done {
          return Some(None);
        }
        if member_key.provider_id.is_muse() {
          {
            let muse_sid = if switched_to_alias.is_some() {
              actual_reply_thread_url
                .as_deref()
                .and_then(crate::protocol_muse::parse_muse_session_id_from_thread_url)
            } else if muse_session_mode == "main" {
              None
            } else {
              reply_thread_url
                .as_deref()
                .or(bound_thread_url.as_deref())
                .and_then(crate::protocol_muse::parse_muse_session_id_from_thread_url)
            };
            let is_choice_card = clean_text.contains("[[muse_options]]")
              || crate::protocol_muse::muse_text_asks_user_choice(&clean_text);
            if ((switched_to_alias.is_none() && muse_session_mode == "main") || muse_sid.is_some())
              && !is_choice_card
            {
              let wants_async = crate::protocol_muse::muse_text_promises_async_media(&clean_text)
                || (cached_media_count == 0
                  && (crate::protocol_muse::muse_text_mentions_media_kind(raw_user_content)
                    .is_some()
                    || crate::protocol_muse::muse_text_mentions_media_kind(&clean_text)
                      .is_some()));
              let max_watch_secs = if wants_async { 720 } else { 180 };
              self.spawn_group_muse_followup_watcher(
                app,
                group_id.to_string(),
                active_muse_key.uuid.clone(),
                msg_id.to_string(),
                muse_sid,
                prompt.clone(),
                clean_text.clone(),
                cached_media_count,
                None,
                max_watch_secs,
                active_cookie_header.clone(),
                false,
              );
            }
          }
        }
        Some(Some(clean_text))
      }
      crate::protocol_client::ProtocolOutcome::NeedsAuth(reason) => {
        self.invalidate_windows_protocol_cookie_cache(&base_account_key(&active_muse_key));
        eprintln!(
          "[protocol] {:?} {} -> NeedsAuth: {}",
          member_key.provider_id, member_key.uuid, reason
        );
        self
          .update_group_message_state(
            app,
            group_id,
            msg_id,
            GroupReplyStatus::NeedsAuth,
            None,
            Some(Some(reason)),
            true,
          )
          .await;
        Some(None)
      }
      crate::protocol_client::ProtocolOutcome::NeedsApproval {
        partial_text,
        thread_url,
        approval,
      } => {
        if switched_to_alias.is_some() {
          let partial_opt = if partial_text.trim().is_empty() {
            None
          } else {
            Some(partial_text)
          };
          self
            .update_group_message_state(
              app,
              group_id,
              msg_id,
              GroupReplyStatus::Error,
              partial_opt,
              Some(Some("切换后的备用账号需要网页端授权确认，请先打开该账号完成确认后重试".to_string())),
              true,
            )
            .await;
          return Some(None);
        }
        if let Some(new_thread_url) = thread_url {
          self
            .save_group_thread_url_binding(app, group_id, member_key, new_thread_url)
            .await;
        }
        let partial_opt = if partial_text.trim().is_empty() {
          None
        } else {
          Some(partial_text)
        };
        self
          .update_group_message_approval_state(
            app,
            group_id,
            msg_id,
            GroupReplyStatus::WaitingApproval,
            partial_opt,
            Some(None),
            Some(Some(approval)),
            true,
          )
          .await;
        Some(None)
      }
      crate::protocol_client::ProtocolOutcome::FallbackWebView(reason) => {
        eprintln!(
          "[protocol] group fallback reason_len={} msg={}",
          reason.chars().count(),
          msg_id.chars().take(8).collect::<String>()
        );
        let (mut submission_unconfirmed, has_existing_output) = {
          let locked = self.inner.lock().await;
          locked.store.group_chats.iter().find(|group| group.id == group_id)
            .and_then(|group| group.messages.iter().find(|message| message.id == msg_id))
            .map(|message| {
              let task = message.task.as_ref();
              (
                task.is_some_and(|t| t.submission_unconfirmed),
                !message.content.trim().is_empty() || !message.media.is_empty(),
              )
            })
            .unwrap_or((false, false))
        };
        if has_existing_output && submission_unconfirmed {
          let mut locked = self.inner.lock().await;
          if let Some(task) = locked
            .store
            .group_chats
            .iter_mut()
            .find(|group| group.id == group_id)
            .and_then(|group| group.messages.iter_mut().find(|message| message.id == msg_id))
            .and_then(|message| message.task.as_mut())
          {
            task.submission_unconfirmed = false;
          }
          submission_unconfirmed = false;
        }
        if has_existing_output {
          // Output parsial sudah diterima tapi final belum
          // terkonfirmasi: bukan Done. Konten dipertahankan, status
          // Error parsial jujur, watcher menyinkronkan final bila ada.
          let existing_text = {
            let locked = self.inner.lock().await;
            locked.store.group_chats.iter().find(|group| group.id == group_id)
              .and_then(|group| group.messages.iter().find(|message| message.id == msg_id))
              .map(|message| message.content.clone())
              .unwrap_or_default()
          };
          self
            .update_group_message_state(
              app,
              group_id,
              msg_id,
              GroupReplyStatus::Error,
              None,
              Some(Some(
                "MH-PARSIAL-01 Balasan baru sebagian dan belum terkonfirmasi final; sinkronkan untuk mengambil sisanya"
                  .to_string(),
              )),
              true,
            )
            .await;
          if member_key.provider_id.is_muse() && !Self::group_turn_cancelled(group_id, msg_id) {
            let muse_sid = bound_thread_url
              .as_deref()
              .and_then(crate::protocol_muse::parse_muse_session_id_from_thread_url);
            if muse_session_mode == "main" || muse_sid.is_some() {
              self.spawn_group_muse_followup_watcher(
                app, group_id.to_string(), active_muse_key.uuid.clone(),
                msg_id.to_string(), muse_sid, prompt.clone(), existing_text.clone(), 0, None, 180,
                active_cookie_header.clone(), true,
              );
            }
          }
          return Some(None);
        }
        if submission_unconfirmed && member_key.provider_id.is_muse() {
          // Server mungkin sudah menerima pesan (balasan bisa sudah ada
          // di Muse): jangan vonis gagal, sinkronkan final dari riwayat.
          self
            .update_group_message_state(
              app, group_id, msg_id, GroupReplyStatus::Streaming, None, Some(None), true,
            )
            .await;
          let muse_sid = bound_thread_url
            .as_deref()
            .and_then(crate::protocol_muse::parse_muse_session_id_from_thread_url);
          self.spawn_group_muse_followup_watcher(
            app, group_id.to_string(), active_muse_key.uuid.clone(),
            msg_id.to_string(), muse_sid, prompt.clone(), String::new(), 0, None, 180,
            active_cookie_header.clone(), true,
          );
          return Some(None);
        }
        if submission_unconfirmed || cfg!(not(desktop)) || !reason.contains("CVM")
        {
          self
            .update_group_message_state(
              app,
              group_id,
              msg_id,
              GroupReplyStatus::Error,
              None,
              Some(Some(reason)),
              true,
            )
            .await;
          return Some(None);
        }
        self
          .update_group_message_state(
            app,
            group_id,
            msg_id,
            GroupReplyStatus::Queued,
            None,
            Some(None),
            false,
          )
          .await;
        None
      }
    }
  }


  #[allow(clippy::too_many_arguments)]
  pub(super) async fn run_group_member_turn(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: &str,
    member_key: &AccountKey,
    msg_id: &str,
    user_msg_id: &str,
    raw_user_content: &str,
    stage_instruction: Option<&str>,
    fallback_stage_instruction: Option<&str>,
    attachment: Option<&GroupAttachment>,
    hop_depth: u8,
  ) -> Option<String> {
    self
      .run_group_member_turn_inner(
        app,
        group_id,
        member_key,
        msg_id,
        user_msg_id,
        raw_user_content,
        stage_instruction,
        fallback_stage_instruction,
        attachment,
        hop_depth,
        true,
      )
      .await
  }


  #[allow(clippy::too_many_arguments)]


  #[cfg(desktop)]
  pub(super) async fn wake_and_settle_group_webview(wv: &tauri::Webview) {
    let wake_js = r#"(() => {
      try {
        window.dispatchEvent(new Event('focus'));
        document.dispatchEvent(new Event('visibilitychange'));
        window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
        const txt = (document.body && document.body.innerText) || '';
        const connecting = /(?:正在连接|连接中|正在预热|预热中|正在启动|初始化中|Connecting|Reconnecting|Warming up|Starting|离线|重连中)/i.test(txt.slice(0, 900));
        return JSON.stringify({ connecting });
      } catch (_) {
        return JSON.stringify({ connecting: false });
      }
    })()"#;
    let first = Self::eval_json_callback(wv, wake_js).await;
    tokio::time::sleep(std::time::Duration::from_millis(380)).await;
    if first
      .and_then(|v| v.get("connecting").and_then(|b| b.as_bool()))
      .unwrap_or(false)
    {
      for _ in 0..18 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let still = Self::eval_json_callback(wv, wake_js)
          .await
          .and_then(|v| v.get("connecting").and_then(|b| b.as_bool()))
          .unwrap_or(false);
        if !still {
          break;
        }
      }
    }
  }

  #[cfg(desktop)]
  pub(super) async fn discard_hung_group_webview(&self, app: &AppHandle, group_id: &str, key: &AccountKey) {
    let mut locked = self.inner.lock().await;
    locked
      .group_context_synced
      .remove(&(group_id.to_string(), key.clone()));
    if locked.active_slot.as_ref().map(|s| &s.account_key) != Some(key) {
      if let Some(entry) = locked.warm_pool.remove(key) {
        Self::close_warm_entry(app, entry);
      }
    }
  }

  #[cfg(desktop)]
  pub(super) async fn try_attach_binary_files_in_webview(
    wv: &tauri::Webview,
    uploads: &[crate::protocol_client::DirectUploadAttachment],
  ) -> bool {
    if uploads.is_empty() {
      return true;
    }
    use base64::Engine as _;
    let mut ready_uploads: Vec<crate::protocol_client::DirectUploadAttachment> = Vec::new();
    let pending_to_load: Vec<crate::protocol_client::DirectUploadAttachment> = uploads.to_vec();
    let loaded = tokio::task::spawn_blocking(move || {
      const MAX_WEBVIEW_TOTAL_BYTES: usize = 64 * 1024 * 1024;
      let mut out = Vec::new();
      let mut total_bytes: usize = 0;
      for att in pending_to_load {
        if !att.data_base64.trim().is_empty() {
          let approx = (att.data_base64.len() / 4) * 3;
          if att.data_base64.len() <= 70_000_000
            && total_bytes.saturating_add(approx) <= MAX_WEBVIEW_TOTAL_BYTES
          {
            total_bytes = total_bytes.saturating_add(approx);
            out.push(att);
          }
          continue;
        }
        if let Some(lp) = att.local_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
          if let Ok(meta) = std::fs::metadata(lp) {
            let len = meta.len() as usize;
            if meta.is_file()
              && meta.len() <= 50 * 1024 * 1024
              && total_bytes.saturating_add(len) <= MAX_WEBVIEW_TOTAL_BYTES
            {
              if let Ok(bytes) = std::fs::read(lp) {
                let mut cloned = att.clone();
                cloned.data_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                cloned.size = bytes.len();
                total_bytes = total_bytes.saturating_add(bytes.len());
                out.push(cloned);
              }
            }
          }
        }
      }
      out
    })
    .await
    .unwrap_or_default();
    ready_uploads.extend(loaded);
    if ready_uploads.is_empty() {
      return false;
    }

    let total_b64: usize = ready_uploads.iter().map(|u| u.data_base64.len()).sum();
    if ready_uploads.len() > 1 && total_b64 <= 36_000_000 {
      let batch_js = build_group_attach_binary_files_js(&ready_uploads);
      let dispatched = Self::eval_json_callback(wv, &batch_js)
        .await
        .and_then(|v| v.get("dispatched").and_then(|b| b.as_bool()))
        .unwrap_or(false);
      if dispatched {
        let last_name = ready_uploads
          .last()
          .map(|u| u.name.as_str())
          .unwrap_or("");
        let check_js = build_group_check_attached_js(&super::webview_scripts::SiteAdapterConfig::default(), last_name);
        let mut ready = false;
        for _ in 0..12 {
          tokio::time::sleep(std::time::Duration::from_millis(450)).await;
          if Self::eval_json_callback(wv, &check_js)
            .await
            .and_then(|v| v.get("ready").and_then(|b| b.as_bool()))
            .unwrap_or(false)
          {
            ready = true;
            break;
          }
        }
        return ready;
      }
    }

    let mut any_ok = false;
    for att in &ready_uploads {
      let attach_js = build_group_attach_binary_file_js(att);
      let dispatched = Self::eval_json_callback(wv, &attach_js)
        .await
        .and_then(|v| v.get("dispatched").and_then(|b| b.as_bool()))
        .unwrap_or(false);
      if dispatched {
        any_ok = true;
        let check_js = build_group_check_attached_js(&super::webview_scripts::SiteAdapterConfig::default(), &att.name);
        for _ in 0..8 {
          tokio::time::sleep(std::time::Duration::from_millis(450)).await;
          if Self::eval_json_callback(wv, &check_js)
            .await
            .and_then(|v| v.get("ready").and_then(|b| b.as_bool()))
            .unwrap_or(false)
          {
            break;
          }
        }
      }
    }
    any_ok
  }

  #[cfg(desktop)]
  pub(super) async fn try_attach_file_in_webview(
    wv: &tauri::Webview,
    attachment: &GroupAttachment,
  ) -> bool {
    let attach_js = build_group_attach_file_js(&super::webview_scripts::SiteAdapterConfig::default(), attachment);
    let dispatched = Self::eval_json_callback(wv, &attach_js)
      .await
      .and_then(|v| v.get("dispatched").and_then(|b| b.as_bool()))
      .unwrap_or(false);
    if !dispatched {
      return false;
    }
    let check_js = build_group_check_attached_js(&super::webview_scripts::SiteAdapterConfig::default(), &attachment.filename);
    for _ in 0..6 {
      tokio::time::sleep(std::time::Duration::from_millis(400)).await;
      if Self::eval_json_callback(wv, &check_js)
        .await
        .and_then(|v| v.get("ready").and_then(|b| b.as_bool()))
        .unwrap_or(false)
      {
        return true;
      }
    }
    false
  }


  #[cfg(desktop)]
  #[allow(clippy::too_many_arguments)]
  pub(super) async fn execute_webview_member_turn(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: &str,
    member_key: &AccountKey,
    msg_id: &str,
    user_msg_id: &str,
    raw_user_content: &str,
    stage_instruction: Option<&str>,
    fallback_stage_instruction: Option<&str>,
    attachment: Option<&GroupAttachment>,
    hop_depth: u8,
  ) -> Option<String> {
    if !self
      .update_group_message_state(
        app,
        group_id,
        msg_id,
        GroupReplyStatus::Sending,
        None,
        Some(None),
        false,
      )
      .await
    {
      return None;
    }

    let (wv, view_instance_id) =
      match self.ensure_group_member_webview_ready(app, member_key).await {
        Ok(pair) => pair,
        Err(err) => {
          self
            .update_group_message_state(
              app,
              group_id,
              msg_id,
              GroupReplyStatus::Error,
              Some(String::new()),
              Some(Some(err)),
              true,
            )
            .await;
          return None;
        }
      };

    self
      .prepare_group_member_thread(group_id, member_key, &wv)
      .await;

    {
      Self::wake_and_settle_group_webview(&wv).await;

      let Some((_, _, prompt_text, mut fingerprint, mut context_ids)) = self
        .build_turn_prompt_for_member(
          group_id,
          member_key,
          view_instance_id,
          msg_id,
          user_msg_id,
          raw_user_content,
          stage_instruction,
          hop_depth,
        )
        .await
      else {
        return None;
      };

      let (pre_send_norm,) = {
        let locked = self.inner.lock().await;
        let app_data_dir = locked.app_data_dir.clone();
        let url_opt = wv.url().ok();
        let host = url_opt
          .as_ref()
          .and_then(|u| u.host_str())
          .unwrap_or("")
          .to_string();
        let pre = url_opt.as_ref().map(Self::normalize_url_for_thread);
        (
          pre,
        )
      };

      let mut effective_prompt_text = prompt_text;
      let turn_uploads: Vec<crate::protocol_client::DirectUploadAttachment> = self
        .load_turn_attachments_for_msg(group_id, msg_id, user_msg_id, hop_depth, true)
        .await
        .into_iter()
        .map(|(att, _)| att)
        .collect();
      if let Some(att) = attachment {
        let had_combined = !turn_uploads.is_empty();
        let attached_ok = if had_combined {
          use base64::Engine as _;
          let mut combined = Vec::with_capacity(turn_uploads.len() + 1);
          combined.push(crate::protocol_client::DirectUploadAttachment {
            name: att.filename.clone(),
            mime_type: "text/markdown".to_string(),
            size: att.content.len(),
            data_base64: base64::engine::general_purpose::STANDARD.encode(att.content.as_bytes()),
            local_path: None,
            extracted_text: None,
          });
          combined.extend(turn_uploads.iter().cloned());
          Self::try_attach_binary_files_in_webview(&wv, &combined).await
        } else {
          Self::try_attach_file_in_webview(&wv, att).await
        };
        if !attached_ok {
          if let Some(fb_stage) = fallback_stage_instruction {
            if let Some((_, _, fb_prompt, fb_fingerprint, fb_context_ids)) = self
              .build_turn_prompt_for_member(
                group_id,
                member_key,
                view_instance_id,
                msg_id,
                user_msg_id,
                raw_user_content,
                Some(fb_stage),
                hop_depth,
              )
              .await
            {
              effective_prompt_text = fb_prompt;
              fingerprint = fb_fingerprint;
              context_ids = fb_context_ids;
            }
          }
          if !had_combined && !turn_uploads.is_empty() {
            let _ = Self::try_attach_binary_files_in_webview(&wv, &turn_uploads).await;
          }
        }
      } else if !turn_uploads.is_empty() {
        let _ = Self::try_attach_binary_files_in_webview(&wv, &turn_uploads).await;
      }

      if let Err(error) = self.store_group_submission(
        group_id, msg_id, true, Some(&effective_prompt_text),
      ).await {
        self.update_group_message_state(
          app, group_id, msg_id, GroupReplyStatus::Error, None, Some(Some(error)), true,
        ).await;
        return None;
      }
      if Self::group_turn_cancelled(group_id, msg_id) {
        return None;
      }
      let send_js = build_group_send_js(&super::webview_scripts::SiteAdapterConfig::default(), msg_id, &effective_prompt_text);
      let mut send_res_opt = None;
      for attempt in 0..24 {
        let Some(send_res) = Self::eval_json_callback(&wv, &send_js).await else {
          break;
        };
        let ok = send_res.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        let status_str = send_res.get("status").and_then(|v| v.as_str()).unwrap_or("error");
        if ok || status_str != "no_composer" || attempt == 23 {
          send_res_opt = Some(send_res);
          break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
      }
      {
        let should_refocus_manager = {
          let locked = self.inner.lock().await;
          locked.active_slot.is_none() && self.main_window_focused.load(Ordering::Relaxed)
        };
        if should_refocus_manager {
          if let Some(mgr_wv) = app.get_webview("manager") {
            #[cfg(windows)]
            platform::focus_desktop_webview(&mgr_wv);
            #[cfg(not(windows))]
            let _ = mgr_wv.set_focus();
          }
        }
      }
      if let Some(send_res) = send_res_opt.filter(|result| result.get("ok").and_then(|v| v.as_bool()) != Some(true)) {
        let status_str = send_res.get("status").and_then(|v| v.as_str()).unwrap_or("error");
        if matches!(status_str, "no_composer" | "logged_out" | "needs_auth" | "page_error") {
          let _ = self.store_group_submission(group_id, msg_id, false, None).await;
        }
        let err_msg = send_res
          .get("error")
          .and_then(|v| v.as_str())
          .filter(|error| !error.trim().is_empty())
          .unwrap_or("向该账号发送消息失败")
          .to_string();
        let final_status = if status_str == "logged_out" || status_str == "needs_auth" {
          self
            .apply_logged_out_state(app, member_key.clone(), view_instance_id)
            .await;
          GroupReplyStatus::NeedsAuth
        } else if status_str == "page_error" {
          self
            .apply_page_error_state(app, member_key.clone(), view_instance_id, err_msg.clone())
            .await;
          GroupReplyStatus::Error
        } else {
          GroupReplyStatus::Error
        };
        self
          .update_group_message_state(
            app,
            group_id,
            msg_id,
            final_status,
            Some(String::new()),
            Some(Some(err_msg)),
            true,
          )
          .await;
        return None;
      }

      if !self
        .update_group_message_state(
          app,
          group_id,
          msg_id,
          GroupReplyStatus::Streaming,
          Some(String::new()),
          Some(None),
          false,
        )
        .await
      {
        return None;
      }

      let poll_js = build_group_poll_js(&super::webview_scripts::SiteAdapterConfig::default(), msg_id);
      let mut last_pushed_text = String::new();
      let mut last_pushed_is_transient = false;
      let mut poll_eval_misses = 0usize;
      let mut delivered_context = Some(context_ids);
      for _ in 0..420 {
        if Self::group_turn_cancelled(group_id, msg_id) {
          return None;
        }
        tokio::time::sleep(std::time::Duration::from_millis(450)).await;
        let res = match Self::eval_json_callback(&wv, &poll_js).await {
          Some(v) => {
            poll_eval_misses = 0;
            v
          }
          None => {
            poll_eval_misses += 1;
            if app.get_webview(wv.label()).is_some() && poll_eval_misses < 6 {
              continue;
            }
            self.discard_hung_group_webview(app, group_id, member_key).await;
            self
              .update_group_message_state(
                app,
                group_id,
                msg_id,
                GroupReplyStatus::Error,
                Some(if last_pushed_is_transient {
                  String::new()
                } else {
                  last_pushed_text
                }),
                Some(Some("页面视图已关闭或刷新，连接中断".to_string())),
                true,
              )
              .await;
            return None;
          }
        };

        let state = res.get("state").and_then(|v| v.as_str()).unwrap_or("streaming");
        let is_transient = res.get("transient").and_then(|v| v.as_bool()).unwrap_or(false);
        let raw_text = res
          .get("text")
          .and_then(|v| v.as_str())
          .unwrap_or("")
          .trim()
          .to_string();
        let text = if is_transient {
          raw_text
        } else {
          Self::clean_extracted_reply_text(&raw_text)
        };
        let err_opt = res
          .get("error")
          .and_then(|v| v.as_str())
          .map(|s| s.trim().to_string())
          .filter(|s| !s.is_empty());
        if state == "done" || (!is_transient && !text.is_empty() && state == "streaming") {
          if let Some(context_ids) = delivered_context.take() {
            self
              .record_group_context_delivery(group_id, member_key, msg_id, view_instance_id, fingerprint, context_ids)
              .await;
          }
        }

        match state {
          "stalled_retry" => {
            self
              .update_group_message_state(
                app,
                group_id,
                msg_id,
                GroupReplyStatus::Error,
                Some(String::new()),
                Some(Some("发送后页面仍在发送中未发出，请切换至该账号页面检查网络后重试".to_string())),
                true,
              )
              .await;
            return None;
          }
          "done" => {
            let mut final_text = if !text.is_empty() {
              text
            } else if !last_pushed_is_transient {
              last_pushed_text
            } else {
              String::new()
            };
            let collected_media: Vec<GroupMediaAttachment> = res
              .get("media")
              .and_then(|v| v.as_array())
              .map(|arr| {
                arr
                  .iter()
                  .filter_map(|item| {
                    let url = item.get("url")?.as_str()?.trim();
                    if url.is_empty() {
                      return None;
                    }
                    let mime_type = item
                      .get("mimeType")
                      .and_then(|v| v.as_str())
                      .map(ToString::to_string);
                    let name = item
                      .get("name")
                      .and_then(|v| v.as_str())
                      .map(ToString::to_string);
                    let raw_kind = item
                      .get("kind")
                      .and_then(|v| v.as_str())
                      .unwrap_or("file");
                    let kind = crate::protocol_client::classify_media_kind(
                      url,
                      mime_type.as_deref(),
                      name.as_deref(),
                    );
                    let final_kind = if raw_kind != "file" { raw_kind } else { kind };
                    Some(GroupMediaAttachment {
                      kind: final_kind.to_string(),
                      url: url.to_string(),
                      mime_type,
                      name,
                      local_path: None,
                      text_preview: None,
                      size_bytes: None,
                      sync_blob_sha256: None,
                    })
                  })
                  .collect()
              })
              .unwrap_or_default();
            let base_key = base_account_key(member_key);
            let cookie_header = self
              .read_protocol_cookie_header_for_key(app, &base_key)
              .await
              .unwrap_or_default();
            let (clean_text, cached_media) = self
              .process_reply_text_and_media(
                final_text,
                collected_media,
                &base_key.provider_id,
                &cookie_header,
              )
              .await;
            if !cached_media.is_empty() {
              self
                .update_group_message_media(app, group_id, msg_id, cached_media)
                .await;
            }
            if Self::group_turn_cancelled(group_id, msg_id) {
              return None;
            }
            let updated_done = self
              .update_group_message_state(
                app,
                group_id,
                msg_id,
                GroupReplyStatus::Done,
                Some(clean_text.clone()),
                Some(None),
                true,
              )
              .await;
            if !updated_done {
              return None;
            }
            let final_text = clean_text;
            self
              .persist_group_thread_binding(
                app,
                group_id,
                member_key,
                pre_send_norm.as_deref(),
                &wv,
              )
              .await;
            return Some(final_text);
          }
          "waiting_approval" => {
            let ap_val = res.get("approval").cloned().unwrap_or(serde_json::Value::Null);
            let kind = ap_val
              .get("kind")
              .and_then(|v| v.as_str())
              .unwrap_or("webview_click")
              .to_string();
            let input_mode = ap_val
              .get("inputMode")
              .and_then(|v| v.as_str())
              .map(ToString::to_string);
            let input_placeholder = ap_val
              .get("inputPlaceholder")
              .and_then(|v| v.as_str())
              .map(ToString::to_string);
            let summary = ap_val
              .get("summary")
              .and_then(|v| v.as_str())
              .map(|s| s.trim().to_string())
              .filter(|s| !s.is_empty())
              .unwrap_or_else(|| "页面需要授权或输入确认信息以继续".to_string());
            let mut options: Vec<DirectApprovalOption> = ap_val
              .get("options")
              .and_then(|v| v.as_array())
              .map(|arr| {
                arr
                  .iter()
                  .filter_map(|o| {
                    Some(DirectApprovalOption {
                      label: o.get("label")?.as_str()?.to_string(),
                      decision: o.get("decision")?.as_str()?.to_string(),
                      destructive: o.get("destructive").and_then(|v| v.as_bool()).unwrap_or(false),
                    })
                  })
                  .collect()
              })
              .unwrap_or_default();
            if options.is_empty() {
              options.push(DirectApprovalOption {
                label: "继续".to_string(),
                decision: "click:allow".to_string(),
                destructive: false,
              });
            }
            let partial_opt = if !text.is_empty() {
              Some(text.clone())
            } else if !last_pushed_is_transient && !last_pushed_text.is_empty() {
              Some(last_pushed_text.clone())
            } else {
              None
            };
            let req = DirectApprovalRequest {
              provider: kind.clone(),
              approval_id: msg_id.to_string(),
              conversation_id: None,
              dispatch_id: None,
              display_hint: None,
              message_revision: None,
              allow_always_scope: None,
              input_mode,
              input_placeholder,
              summary,
              options,
            };
            let (tx, rx) = tokio::sync::oneshot::channel::<(String, Option<String>)>();
            if let Ok(mut map) = self.group_webview_interactions.lock() {
              map.insert(msg_id.to_string(), tx);
            }
            let updated_wait = self
              .update_group_message_approval_state(
                app,
                group_id,
                msg_id,
                GroupReplyStatus::WaitingApproval,
                partial_opt,
                Some(None),
                Some(Some(req)),
                true,
              )
              .await;
            if !updated_wait {
              if let Ok(mut map) = self.group_webview_interactions.lock() {
                map.remove(msg_id);
              }
              return None;
            }
            let wait_res = tokio::time::timeout(std::time::Duration::from_secs(600), rx).await;
            if let Ok(mut map) = self.group_webview_interactions.lock() {
              map.remove(msg_id);
            }
            match wait_res {
              Ok(Ok((decision, input_text))) => {
                if kind == "webview_input" && decision == "deny" {
                  self
                    .update_group_message_state(
                      app,
                      group_id,
                      msg_id,
                      GroupReplyStatus::Error,
                      None,
                      Some(Some("Input interaksi dibatalkan".to_string())),
                      true,
                    )
                    .await;
                  return None;
                }
                if Self::group_turn_cancelled(group_id, msg_id) {
                  return None;
                }
                let act_js = build_webview_interaction_js(&kind, &decision, input_text.as_deref());
                let _ = Self::eval_json_callback(&wv, &act_js).await;
                self
                  .update_group_message_state(
                    app,
                    group_id,
                    msg_id,
                    GroupReplyStatus::Streaming,
                    None,
                    Some(None),
                    false,
                  )
                  .await;
                tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                continue;
              }
              _ => {
                self
                  .update_group_message_state(
                    app,
                    group_id,
                    msg_id,
                    GroupReplyStatus::Error,
                    None,
                    Some(Some("等待交互确认超时，请重试或前往网页端处理".to_string())),
                    true,
                  )
                  .await;
                return None;
              }
            }
          }
          "needs_auth" => {
            let final_text = if !text.is_empty() {
              text
            } else if !last_pushed_is_transient {
              last_pushed_text
            } else {
              String::new()
            };
            self
              .update_group_message_state(
                app,
                group_id,
                msg_id,
                GroupReplyStatus::NeedsAuth,
                Some(final_text),
                Some(Some(
                  err_opt.unwrap_or_else(|| "检测到授权确认弹窗，请前往该账号页面点击允许".to_string()),
                )),
                true,
              )
              .await;
            return None;
          }
          "error" => {
            let final_text = if !text.is_empty() {
              text
            } else if !last_pushed_is_transient {
              last_pushed_text
            } else {
              String::new()
            };
            self
              .update_group_message_state(
                app,
                group_id,
                msg_id,
                GroupReplyStatus::Error,
                Some(final_text),
                Some(Some(err_opt.unwrap_or_else(|| "生成回复失败".to_string()))),
                true,
              )
              .await;
            return None;
          }
          _ => {
            if !is_transient && !text.is_empty() && text != last_pushed_text {
              last_pushed_text = text.clone();
              last_pushed_is_transient = false;
              if !self
                .update_group_message_state(
                  app,
                  group_id,
                  msg_id,
                  GroupReplyStatus::Streaming,
                  Some(text),
                  None,
                  false,
                )
                .await
              {
                return None;
              }
            }
          }
        }
      }

      if !last_pushed_text.is_empty() && !last_pushed_is_transient {
        self
          .update_group_message_state(
            app,
            group_id,
            msg_id,
            GroupReplyStatus::Error,
            Some(last_pushed_text),
                Some(Some(
                  "MH-PARSIAL-01 Balasan baru sebagian dan belum terkonfirmasi final; sinkronkan untuk mengambil sisanya"
                    .to_string(),
                )),
            true,
          )
          .await;
        return None;
      }
    }

    self
      .update_group_message_state(
        app,
        group_id,
        msg_id,
        GroupReplyStatus::Error,
        Some(String::new()),
        Some(Some("等待回复超时，请切换至该账号页面查看详情".to_string())),
        true,
      )
      .await;
    None
  }

  #[cfg_attr(not(desktop), allow(dead_code))]
  pub(super) fn select_a2a_relay_targets(
    reply_text: &str,
    speaker: &AccountKey,
    eligible_members: &[(AccountKey, String)],
    visited: &[AccountKey],
    max_per_hop: usize,
    allow_return: bool,
    max_revisits: u8,
  ) -> Vec<AccountKey> {
    let (mention_all, mentioned) = Self::parse_at_mentions(reply_text, eligible_members);
    let candidates: Vec<AccountKey> = if mention_all {
      eligible_members.iter().map(|(k, _)| k.clone()).collect()
    } else {
      mentioned
    };
    let revisit_cap = max_revisits.clamp(1, 10) as usize;
    candidates
      .into_iter()
      .filter(|k| {
        if k == speaker {
          return false;
        }
        if allow_return {
          visited.iter().filter(|v| *v == k).count() < revisit_cap
        } else {
          !visited.contains(k)
        }
      })
      .take(max_per_hop)
      .collect()
  }

  pub(super) fn resolve_template_step_on_explicit_handoff(
    steps: &[GroupRelayTemplateStep],
    cur_step_idx: u8,
    target: &AccountKey,
  ) -> Option<usize> {
    if steps.is_empty() {
      return None;
    }
    let cur_idx = cur_step_idx as usize;
    if steps.get(cur_idx + 1).is_some_and(|step| &step.member == target) {
      return Some(cur_idx + 1);
    }
    let rewind_end = cur_idx.min(steps.len() - 1);
    if let Some(prev_idx) = (0..=rewind_end).rev().find(|&idx| &steps[idx].member == target) {
      return Some(prev_idx);
    }
    ((cur_idx + 2)..steps.len()).find(|&idx| &steps[idx].member == target)
  }

  fn build_template_step_context(
    tpl: &GroupRelayTemplate,
    step_idx: usize,
    is_return: bool,
  ) -> (u8, String, String) {
    let step = &tpl.steps[step_idx];
    let total = tpl.steps.len();
    let step_no = step_idx + 1;
    let mut parts = Vec::new();
    let stage_label = if is_return {
      parts.push(format!(
        "【退回重做】按接力模板「{}」第 {}/{} 步处理",
        tpl.name, step_no, total
      ));
      format!("Ulang·{} {}/{}", tpl.name, step_no, total)
    } else {
      parts.push(format!(
        "按接力模板「{}」第 {}/{} 步执行",
        tpl.name, step_no, total
      ));
      format!("Templat·{} {}/{}", tpl.name, step_no, total)
    };
    if !step.stage_prompt.trim().is_empty() {
      parts.push(format!("要求：{}", step.stage_prompt.trim()));
    }
    if !step.expected_deliverable.trim().is_empty() {
      parts.push(format!("期望交付物：{}", step.expected_deliverable.trim()));
    }
    if is_return {
      parts.push("完成后请 @ 下一步成员，或直接回复以按模板继续接力。".to_string());
    }
    (step_idx as u8, stage_label, parts.join("\n"))
  }

  pub(super) fn build_a2a_relay_prompt(
    speaker_alias: &str,
    reply_text: &str,
    deliverables: &[TaskDeliverable],
  ) -> String {
    let mut snippet: String = reply_text.trim().chars().take(6000).collect();
    if reply_text.trim().chars().count() > 6000 {
      snippet.push_str("\n[hasil hop sebelumnya dipotong pada 6000 karakter]");
    }
    let body = if snippet.is_empty() && !deliverables.is_empty() {
      "（上一跳仅产出交付物，无正文说明）".to_string()
    } else {
      snippet
    };
    let mut prompt = format!(
      "请接力回应上一跳「{speaker_alias}」的协作结果：\n{body}"
    );
    if !deliverables.is_empty() {
      let lines: Vec<String> = deliverables
        .iter()
        .take(8)
        .map(|d| {
          if d.label.trim().is_empty() || d.label.trim() == d.path_or_url.trim() {
            format!("- [{}] {}", d.kind, d.path_or_url)
          } else {
            format!("- [{}] {}: {}", d.kind, d.label, d.path_or_url)
          }
        })
        .collect();
      prompt.push_str("\n\n[上一跳交付物]\n");
      prompt.push_str(&lines.join("\n"));
    }
    prompt
  }

  pub async fn stop_group_relay(
    &self,
    app: &AppHandle,
    group_id: String,
  ) -> Result<ManagerSnapshot, String> {
    {
      let locked = self.inner.lock().await;
      if !locked.store.group_chats.iter().any(|g| g.id == group_id) {
        return Err("Grup tidak ditemukan".to_string());
      }
    }
    self.cancel_group_turns_for_group(&group_id).await;
    let snap = self.get_snapshot().await;
    self.emit_snapshot(app, &snap);
    Ok(snap)
  }

  pub(super) fn is_low_entropy_ack_reply(
    reply_text: &str,
    deliverables: &[TaskDeliverable],
    members: &[(AccountKey, String)],
  ) -> bool {
    if !deliverables.is_empty() {
      return false;
    }
    let trimmed = reply_text.trim();
    if trimmed.contains("http://") || trimmed.contains("https://") || trimmed.contains("```") {
      return false;
    }
    if trimmed.lines().filter(|l| !l.trim().is_empty()).count() > 2 {
      return false;
    }
    let stripped = Self::strip_routing_mentions(trimmed, members);
    let body = stripped
      .replace("请回复@我", "")
      .replace("请回复 @我", "")
      .replace("请@我", "")
      .trim_matches(|c: char| c.is_whitespace() || matches!(c, '。' | '.' | '，' | ',' | '！' | '!' | '：' | ':'))
      .trim()
      .to_string();
    if body.chars().count() > 60 {
      return false;
    }
    if body.is_empty() {
      return true;
    }
    let low = body.to_ascii_lowercase();
    let has_ack = [
      "收到", "已收到", "好的", "明白", "了解", "记下了", "知道了", "没问题",
      "待复检", "待帧检", "等结果", "等复检", "不重复生成",
      "ok", "noted", "roger", "ack", "got it", "received", "confirmed",
    ]
    .iter()
    .any(|kw| low.contains(kw));
    if !has_ack {
      return false;
    }
    let has_work_action = [
      "已完成", "已生成", "已修复", "已修改", "重做", "修改", "退回",
      "不对", "有误", "错误", "重新", "改成", "调整", "新增", "补充",
      "问题", "缺陷", "建议", "通过", "不合格",
    ]
    .iter()
    .any(|kw| low.contains(kw));
    !has_work_action
  }

  pub(super) fn should_circuit_break_a2a_pingpong(
    chain_done_msgs: &[(&AccountKey, &str, usize)],
    current_speaker: &AccountKey,
    current_reply: &str,
    current_deliverables: &[TaskDeliverable],
    next_target: &AccountKey,
    members: &[(AccountKey, String)],
  ) -> Option<String> {
    if Self::is_low_entropy_ack_reply(current_reply, current_deliverables, members)
      && chain_done_msgs.last().is_some_and(|(sender, _, _)| *sender == next_target)
    {
      return Some("已拦截空转：双方仅确认收到，自动结束接力".to_string());
    }
    if current_deliverables.is_empty()
      && Self::strip_routing_mentions(current_reply, members).chars().count() <= 80
      && chain_done_msgs.len() >= 2
    {
      let prev1 = chain_done_msgs[chain_done_msgs.len() - 1];
      let prev2 = chain_done_msgs[chain_done_msgs.len() - 2];
      if prev1.0 == next_target
        && prev2.0 == current_speaker
        && prev1.2 == 0
        && prev2.2 == 0
        && Self::strip_routing_mentions(prev1.1, members).chars().count() <= 80
        && Self::strip_routing_mentions(prev2.1, members).chars().count() <= 80
      {
        return Some("已拦截空转：同对成员连续短回复往返，自动结束接力".to_string());
      }
    }
    None
  }

  pub(super) fn is_group_review_stage(stage_label: Option<&str>) -> bool {
    matches!(stage_label, Some("Draf awal" | "Review silang" | "Sintesis final" | "方案初稿" | "交叉评审" | "综合定稿"))
  }

  pub(super) fn build_group_review_stage(
    member_key: &AccountKey,
    stage_label: Option<&str>,
    completed: &[(String, String)],
  ) -> (String, Option<String>, Option<GroupAttachment>) {
    if completed.is_empty() {
      let instruction = {
        "请针对「当前问题」给出清晰完整的初始方案与关键依据。"
      };
      return (instruction.to_string(), None, None);
    }

    let full_prev_summary = completed
      .iter()
      .enumerate()
      .map(|(index, (speaker, text))| {
        let clean_label = if speaker.contains('@') {
          format!("阶段{}初稿", index + 1)
        } else {
          format!("前稿（{speaker}）")
        };
        format!("### {clean_label}\n{}", text.trim())
      })
      .collect::<Vec<_>>()
      .join("\n\n");
    let is_final = matches!(stage_label, Some("Sintesis final" | "综合定稿"));
    let format_with_body = |body: &str| match is_final {
      true => format!("请结合以下初稿与审阅意见，整合输出最终可直接落地的完整结论：\n{body}"),
      false => format!("请检查以下初稿中的漏洞、边界风险与遗漏，并给出具体修正建议：\n{body}"),
    };

    let char_count = full_prev_summary.chars().count();
    

    let filename = format!("review-stage-{}.md", completed.len());
    let attachment_note = match is_final {
      true => format!("请完整阅读附件 `{filename}` 中的初稿与审阅意见，整合输出最终可直接落地的完整结论。"),
      false => format!("请完整阅读附件 `{filename}` 中的前期方案内容，检查其中的漏洞、边界风险与遗漏，并给出具体修正建议。"),
    };
    let mut fallback_body: String = full_prev_summary.chars().take(REVIEW_FALLBACK_CHAR_LIMIT).collect();
    if char_count > REVIEW_FALLBACK_CHAR_LIMIT {
      fallback_body.push_str("\n...(后续超长内容已略)");
    }
    (
      attachment_note,
      Some(format_with_body(&fallback_body)),
      Some(GroupAttachment {
        filename,
        mime_type: "text/markdown".to_string(),
        content: full_prev_summary,
      }),
    )
  }

  pub(super) async fn run_group_review_pipeline(
    self: Arc<Self>,
    app: AppHandle,
    group_id: String,
    user_msg_id: String,
    raw_user_content: String,
    jobs: Vec<(usize, AccountKey, String, Option<String>, Option<ProviderId>)>,
  ) {
    self
      .run_group_review_pipeline_from(
        app,
        group_id,
        user_msg_id,
        raw_user_content,
        Vec::new(),
        jobs,
      )
      .await;
  }

  pub(super) async fn run_group_review_pipeline_from(
    self: Arc<Self>,
    app: AppHandle,
    group_id: String,
    user_msg_id: String,
    raw_user_content: String,
    initial_completed: Vec<(String, String)>,
    jobs: Vec<(usize, AccountKey, String, Option<String>, Option<ProviderId>)>,
  ) {
    let stop_ver = self.group_stop_version(&group_id);
    let mut completed: Vec<(String, String)> = initial_completed;
    for (pos, (_, member_key, msg_id, stage_label, auto_ch)) in jobs.iter().enumerate() {
      if self.group_stop_version(&group_id) != stop_ver
        || Self::group_turn_cancelled(&group_id, msg_id)
      {
        for (_, _, rem_msg_id, _, _) in &jobs[pos..] {
          self
            .update_group_message_state(
              &app,
              &group_id,
              rem_msg_id,
              GroupReplyStatus::Error,
              None,
              Some(Some(
                "Tahap Review dibatalkan; tahap berikutnya tidak dijalankan".to_string(),
              )),
              true,
            )
            .await;
        }
        break;
      }
      let (stage_inst, fallback_stage_inst, attachment) =
        Self::build_group_review_stage(member_key, stage_label.as_deref(), &completed);

      let reply_opt = Box::pin(self.run_group_member_turn_with_failover(
          &app,
          &group_id,
          member_key,
          msg_id,
          &user_msg_id,
          &raw_user_content,
          Some(&stage_inst),
          fallback_stage_inst.as_deref(),
          attachment.as_ref(),
          0,
          auto_ch.as_ref(),
        ))
        .await;

      if let Some((actual_key, reply_text)) = reply_opt {
        let alias = {
          let locked = self.inner.lock().await;
          Self::resolve_member_alias_locked(&locked, &actual_key)
            .unwrap_or_else(|| actual_key.uuid.chars().take(6).collect())
        };
        completed.push((alias, reply_text));
      } else {
        let is_waiting_approval = {
          let locked = self.inner.lock().await;
          locked
            .store
            .group_chats
            .iter()
            .find(|g| g.id == group_id)
            .and_then(|g| g.messages.iter().find(|m| m.id == *msg_id))
            .is_some_and(|m| m.status == GroupReplyStatus::WaitingApproval)
        };
        if is_waiting_approval {
          break;
        }
        for (_, _, rem_msg_id, _, _) in &jobs[pos + 1..] {
          self
            .update_group_message_state(
              &app,
              &group_id,
              rem_msg_id,
              GroupReplyStatus::Error,
              None,
              Some(Some("前序评审阶段未完成，已中止后续流程".to_string())),
              true,
            )
            .await;
        }
        break;
      }
    }
  }


  pub(super) fn commander_workers(
    locked: &InnerState,
    group_index: usize,
    commander_key: &AccountKey,
  ) -> Vec<crate::group_orchestrator::CommanderWorker> {
      let group = &locked.store.group_chats[group_index];
      let eligible = Self::collect_group_eligible_members_locked(locked, group_index);
      let mut workers = Vec::new();
      for (wk, walias) in &eligible {
        if wk == commander_key {
          continue;
        }
        let slot = crate::group_orchestrator::slot_label(workers.len());
        let provider_short = Self::channel_display_label_locked(locked, &wk.provider_id);
        let display_tag =
          Self::format_disambiguated_member_mention_token(wk, walias, &eligible);
        let role_desc = group
          .member_roles
          .iter()
          .find(|mr| mr.member == *wk)
          .map(|mr| mr.role.trim().to_string())
          .filter(|r| !r.is_empty());
        workers.push(crate::group_orchestrator::CommanderWorker {
          key: wk.clone(),
          slot,
          alias: walias.clone(),
          provider_short,
          display_tag,
          role: role_desc,
        });
      }
      workers
  }

  /// Dispatch yang ditolak parser ditampilkan pada bubble komandan,
  /// tidak dibuang diam-diam.
  pub(super) async fn surface_commander_rejected(
    &self,
    app: &AppHandle,
    group_id: &str,
    msg_id: &str,
    plan: &crate::group_orchestrator::CommanderPlan,
  ) {
    let note = match plan {
      crate::group_orchestrator::CommanderPlan::Dispatch { rejected, .. }
        if !rejected.is_empty() =>
      {
        Some(format!("[Dispatch tidak dijalankan]\n{}", rejected.join("\n")))
      }
      crate::group_orchestrator::CommanderPlan::FinalAnswer(text)
        if text.contains("[Dispatch tidak dijalankan]") =>
      {
        text
          .split_once("[Dispatch tidak dijalankan]")
          .map(|(_, rest)| format!("[Dispatch tidak dijalankan]{rest}"))
      }
      _ => None,
    };
    let Some(note) = note else { return };
    let current = {
      let locked = self.inner.lock().await;
      locked
        .store
        .group_chats
        .iter()
        .find(|g| g.id == group_id)
        .and_then(|g| g.messages.iter().find(|m| m.id == msg_id))
        .map(|m| m.content.clone())
    };
    if let Some(current) = current.filter(|c| !c.contains("[Dispatch tidak dijalankan]")) {
      self
        .update_group_message_state(
          app,
          group_id,
          msg_id,
          GroupReplyStatus::Done,
          Some(format!("{current}\n\n{note}")),
          Some(None),
          true,
        )
        .await;
    }
  }

  #[allow(clippy::too_many_arguments)]
  pub(super) async fn run_group_commander_pipeline(
    self: Arc<Self>,
    app: AppHandle,
    group_id: String,
    user_msg_id: String,
    raw_user_content: String,
    commander_key: AccountKey,
    initial_cmd_msg_id: String,
    initial_auto_ch: Option<ProviderId>,
    recovered_reply: Option<(String, u8)>,
  ) {
    let run_lock = {
      let mut locked = self.inner.lock().await;
      locked.group_commander_locks.retain(|_, lock| lock.strong_count() > 0);
      let entry = locked.group_commander_locks.entry((group_id.clone(), user_msg_id.clone())).or_default();
      entry.upgrade().unwrap_or_else(|| {
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        *entry = Arc::downgrade(&lock);
        lock
      })
    };
    let Ok(_run_guard) = run_lock.try_lock() else { return };
    let stop_ver = self.group_stop_version(&group_id);
    let (max_rounds, commander_alias, workers, saved_instruction) = {
      let mut locked = self.inner.lock().await;
      let Some(group_index) = locked.store.group_chats.iter().position(|group| group.id == group_id)
      else {
        return;
      };
      // Cap ronde = maxRelayHops yang dikonfigurasi (UI), dibatasi
      // batas global yang sama dengan estafet.
      let max_rounds = locked.store.group_chats[group_index]
        .max_relay_hops
        .clamp(1, MAX_GROUP_RELAY_HOPS);
      let commander_alias = Self::resolve_member_alias_locked(&locked, &commander_key)
        .unwrap_or_else(|| "Komandan".to_string());
      let workers =
        Self::commander_workers_for_round(&locked, group_index, &commander_key, &user_msg_id);
      let Some(task) = locked.store.group_chats[group_index].messages.iter_mut()
        .find(|message| message.id == initial_cmd_msg_id)
        .and_then(|message| message.task.as_mut())
      else {
        return;
      };
      let max_rounds = *task.commander_round_limit.get_or_insert(max_rounds);
      if task.kind == GroupTaskKind::CommanderPlan && task.instruction.is_none() {
        task.await_dispatch = false;
      }
      (max_rounds, commander_alias, workers, task.instruction.clone())
    };

    let init_stage = saved_instruction.unwrap_or_else(|| crate::group_orchestrator::build_commander_system_instruction(
      1,
      max_rounds,
      &raw_user_content,
      &workers,
    ));
    let (actual_cmd_key, first_reply, start_round) = if let Some((reply, completed_round)) = recovered_reply {
      (commander_key, reply, completed_round + 1)
    } else {
      let Some((actual_key, reply)) = Box::pin(self.run_group_member_turn_with_failover(
          &app, &group_id, &commander_key, &initial_cmd_msg_id, &user_msg_id, &raw_user_content,
          Some(&init_stage), None, None, 0, initial_auto_ch.as_ref(),
        ))
        .await
      else {
        return;
      };
      (actual_key, reply, 1)
    };


    let commander_alias = {
      let locked = self.inner.lock().await;
      Self::resolve_member_alias_locked(&locked, &actual_cmd_key)
        .unwrap_or_else(|| commander_alias.clone())
    };
    let mut pending_plan =
      crate::group_orchestrator::parse_commander_plan(&first_reply, &workers, &actual_cmd_key);
    self
      .surface_commander_rejected(&app, &group_id, &initial_cmd_msg_id, &pending_plan)
      .await;

    for round in start_round..=max_rounds {
      if self.group_stop_version(&group_id) != stop_ver {
        break;
      }
      let tasks = match pending_plan {
        crate::group_orchestrator::CommanderPlan::Dispatch { tasks, .. } => tasks,
        crate::group_orchestrator::CommanderPlan::FinalAnswer(_) => Vec::new(),
      };

      let worker_jobs = {
        let mut locked = self.inner.lock().await;
        let Some(g_idx) = locked
          .store
          .group_chats
          .iter()
          .position(|g| g.id == group_id)
        else {
          return;
        };
        let messages = &locked.store.group_chats[g_idx].messages;
        if !messages.iter().any(|message| message.id == initial_cmd_msg_id) {
          return;
        }
        let same_round = |message: &GroupChatMessage, kind| {
          message.hop_depth == round && message.task.as_ref().is_some_and(|task| {
            task.kind == kind && task.user_msg_id == user_msg_id
          })
        };
        if messages.iter().any(|message| same_round(message, GroupTaskKind::CommanderSummary)) {
          return;
        }
        let already_dispatched = messages.iter().any(|message| same_round(message, GroupTaskKind::CommanderWorker));
        if already_dispatched && messages.iter().any(|message|
          same_round(message, GroupTaskKind::CommanderWorker) &&
            matches!(message.status, GroupReplyStatus::Queued | GroupReplyStatus::Sending | GroupReplyStatus::Streaming)
        ) {
          return;
        }
        if already_dispatched {
          None
        } else {
        if tasks.is_empty() {
          break;
        }
        let previous_len = messages.len();
        let ts = now_ms();
        let stage_label = format!("Tugas dari komandan · R{round}");
        let mut created = Vec::with_capacity(tasks.len());
        for (offset, task) in tasks.into_iter().enumerate() {
          let w_msg_id = Uuid::new_v4().hyphenated().to_string();
          let inst = crate::group_orchestrator::build_worker_task_instruction(
            &commander_alias,
            &raw_user_content,
            &task.instruction,
          );
          let mut reply_task = GroupReplyTask::new(&user_msg_id, &raw_user_content, GroupTaskKind::CommanderWorker);
          reply_task.instruction = Some(inst.clone());
          reply_task.worker_label = Some((task.target_slot, task.target_display_tag));
          locked.store.group_chats[g_idx].messages.push(GroupChatMessage {
            id: w_msg_id.clone(),
            role: "assistant".to_string(),
            sender: Some(task.target_member.clone()),
            sender_name: task.target_alias.clone(),
            content: String::new(),
            created_at_ms: ts + (offset as u64) + 1,
            status: GroupReplyStatus::Queued,
            targets: Vec::new(),
            error: None,
            stage_label: Some(stage_label.clone()),
            hop_depth: round,
            auto_routed_channel: None,
            media: Vec::new(),
            pending_approval: None,
            remote_id: None,
            note_actions: Vec::new(),
            reply_to_id: None,
            task: Some(Box::new(reply_task)),
          });
          created.push((task.target_member, w_msg_id, inst));
        }
        if locked.persist_metadata().is_err() {
          locked.store.group_chats[g_idx].messages.truncate(previous_len);
          return;
        }
        Some((Self::snapshot_from_locked(&locked), created))
        }
      };

      if let Some((snapshot, jobs)) = worker_jobs {
        self.emit_snapshot(&app, &snapshot);
        let worker_futs = jobs.into_iter().map(|(member, msg_id, instruction)| {
          let manager = &self;
          let app = &app;
          let group_id = &group_id;
          let user_msg_id = &user_msg_id;
          let prompt = &raw_user_content;
        async move {
          Box::pin(manager.run_group_member_turn_with_failover(
              app, group_id, &member, &msg_id, user_msg_id, prompt,
              Some(&instruction),
              None,
              None,
              round,
              None,
            ))
            .await
        }
        });
        futures_util::future::join_all(worker_futs).await;
      }

      let (synth_msg_id, synth_inst) = {
        let mut locked = self.inner.lock().await;
        if self.group_stop_version(&group_id) != stop_ver
          || Self::group_turn_cancelled(&group_id, &initial_cmd_msg_id)
        {
          return;
        }
        let Some(g_idx) = locked
          .store
          .group_chats
          .iter()
          .position(|g| g.id == group_id)
        else {
          return;
        };
        let group = &locked.store.group_chats[g_idx];
        let Ok(worker_outcomes) = Self::commander_worker_results(group, &user_msg_id, round)
        else {
          return;
        };
        let synth_inst = crate::group_orchestrator::build_commander_synthesis_instruction(
          round, max_rounds, &raw_user_content, &worker_outcomes,
        );
        let sid = Uuid::new_v4().hyphenated().to_string();
        let stage_label = format!("Ringkasan komandan · R{round}");
        let mut task = GroupReplyTask::new(&user_msg_id, &raw_user_content, GroupTaskKind::CommanderSummary);
        task.instruction = Some(synth_inst.clone());
        task.await_dispatch = false;
        task.commander_round_limit = Some(max_rounds);
        locked.store.group_chats[g_idx].messages.push(GroupChatMessage {
          id: sid.clone(),
          role: "assistant".to_string(),
          sender: Some(actual_cmd_key.clone()),
          sender_name: commander_alias.clone(),
          content: String::new(),
          created_at_ms: now_ms(),
          status: GroupReplyStatus::Queued,
          targets: Vec::new(),
          error: None,
          stage_label: Some(stage_label),
          hop_depth: round,
          auto_routed_channel: None,
          media: Vec::new(),
          pending_approval: None,
          remote_id: None,
          note_actions: Vec::new(),
          reply_to_id: None,
          task: Some(Box::new(task)),
        });
        if locked.persist_metadata().is_err() {
          locked.store.group_chats[g_idx].messages.pop();
          return;
        }
        self.emit_snapshot(&app, &Self::snapshot_from_locked(&locked));
        (sid, synth_inst)
      };

      let Some((_, synth_reply)) = Box::pin(self.run_group_member_turn_with_failover(
          &app,
          &group_id,
          &actual_cmd_key,
          &synth_msg_id,
          &user_msg_id,
          &raw_user_content,
          Some(&synth_inst),
          None,
          None,
          round,
          None,
        ))
        .await
      else {
        break;
      };


      if round >= max_rounds {
        break;
      }
      pending_plan =
        crate::group_orchestrator::parse_commander_plan(&synth_reply, &workers, &actual_cmd_key);
      self
        .surface_commander_rejected(&app, &group_id, &synth_msg_id, &pending_plan)
        .await;
    }
  }
  pub(super) async fn run_group_member_turn_inner(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: &str,
    member_key: &AccountKey,
    msg_id: &str,
    user_msg_id: &str,
    raw_user_content: &str,
    stage_instruction: Option<&str>,
    fallback_stage_instruction: Option<&str>,
    attachment: Option<&GroupAttachment>,
    hop_depth: u8,
    allow_read_followup: bool,
  ) -> Option<String> {
    let transport = {
      let mut locked = self.inner.lock().await;
      let message = locked.store.group_chats.iter_mut().find(|group| group.id == group_id)?
        .messages.iter_mut().find(|message| message.id == msg_id)?;
      if message.status == GroupReplyStatus::Error
        && Self::is_group_stop_error(message.error.as_deref())
      {
        return None;
      }
      if Self::group_turn_cancelled(group_id, msg_id) {
        return None;
      }
      if message.task.is_none() {
        let mut task = GroupReplyTask::new(user_msg_id, raw_user_content, GroupTaskKind::Reply);
        task.instruction = stage_instruction.map(str::to_owned);
        task.fallback_instruction = fallback_stage_instruction.map(str::to_owned);
        task.attachment = attachment.cloned();
        message.task = Some(Box::new(task));
      }
      Self::resolve_member_transport_locked(&locked, member_key).await
    };

    let transport = match transport {
      Ok(t) => t,
      Err(err) => {
        self
          .update_group_message_state(
            app,
            group_id,
            msg_id,
            GroupReplyStatus::Error,
            None,
            Some(Some(err)),
            true,
          )
          .await;
        return None;
      }
    };

    // Semaphore global sebelum member lock: turn yang antre permit
    // tidak memegang lock akun, jadi switch video/direct akun sama
    // tidak terblokir dan tidak ada inversi urutan lock (pemegang
    // permit yang mengambil channel lock anggota lain).
    let _turn_permit = crate::group_transport::group_turn_semaphore()
      .acquire_owned()
      .await
      .ok();
    if Self::group_turn_cancelled(group_id, msg_id) {
      return None;
    }
    let member_guard = if matches!(&transport, ResolvedMemberTransport::WebView { .. }) {
      let member_lock = {
        let mut locked = self.inner.lock().await;
        Arc::clone(locked.group_member_locks.entry(base_account_key(member_key)).or_default())
      };
      let guard = member_lock.lock_owned().await;
      let stopped_while_waiting = {
        let locked = self.inner.lock().await;
        let stopped = locked
          .store
          .group_chats
          .iter()
          .find(|group| group.id == group_id)
          .and_then(|group| group.messages.iter().find(|message| message.id == msg_id))
          .is_none_or(|message| {
            message.status == GroupReplyStatus::Error
              && Self::is_group_stop_error(message.error.as_deref())
          });
        stopped
      };
      if stopped_while_waiting || Self::group_turn_cancelled(group_id, msg_id) {
        return None;
      }
      Some(guard)
    } else {
      None
    };
    let reply_opt = match transport {
      ResolvedMemberTransport::WebView { .. } => {
        let mut proto_done: Option<Option<String>> = None;
        if member_key.provider_id.is_muse() {
          proto_done = Box::pin(self.try_protocol_member_turn(
            app,
            group_id,
            member_key,
            msg_id,
            user_msg_id,
            raw_user_content,
            stage_instruction,
            fallback_stage_instruction,
            attachment,
            hop_depth,
          ))
          .await;
        }
        if let Some(res) = proto_done {
          res
        } else {
          #[cfg(desktop)]
          {
            {
              let mut locked = self.inner.lock().await;
              *locked
                .in_flight_group_members
                .entry(member_key.clone())
                .or_insert(0) += 1;
              Self::apply_desktop_layout_locked(app, &locked);
            }
            let reply = if let Ok(_permit) = Arc::clone(&self.group_worker_semaphore).acquire_owned().await {
              self
                .execute_webview_member_turn(
                  app,
                  group_id,
                  member_key,
                  msg_id,
                  user_msg_id,
                  raw_user_content,
                  stage_instruction,
                  fallback_stage_instruction,
                  attachment,
                  hop_depth,
                )
                .await
            } else {
              None
            };

            {
              let mut locked = self.inner.lock().await;
              if let Some(cnt) = locked.in_flight_group_members.get_mut(member_key) {
                *cnt = cnt.saturating_sub(1);
                if *cnt == 0 {
                  locked.in_flight_group_members.remove(member_key);
                }
              }
              if let Some(entry) = locked.warm_pool.get_mut(member_key) {
                entry.last_used_ms = now_ms();
              }
              Self::apply_desktop_layout_locked(app, &locked);
            }
            reply
          }
          #[cfg(not(desktop))]
          {
            let _ = (fallback_stage_instruction, attachment);
            self
              .update_group_message_state(
                app,
                group_id,
                msg_id,
                GroupReplyStatus::Error,
                None,
                Some(Some("移动端群聊仅支持 Muse 协议直连成员".to_string())),
                true,
              )
              .await;
            None
          }
        }
      }
      _ => None,
    };
    drop(member_guard);

    reply_opt
  }
  pub(super) fn run_group_a2a_chain(
    self: Arc<Self>,
    app: AppHandle,
    group_id: String,
    member_key: AccountKey,
    msg_id: String,
    user_msg_id: String,
    raw_user_content: String,
    hop_depth: u8,
    recovered_reply: Option<String>,
  ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    Box::pin(async move {
    let stop_ver = self.group_stop_version(&group_id);
    let (task_instruction, auto_ch) = {
      let locked = self.inner.lock().await;
      let msg = locked
        .store
        .group_chats
        .iter()
        .find(|g| g.id == group_id)
        .and_then(|g| g.messages.iter().find(|m| m.id == msg_id));
      let instr = msg
        .and_then(|m| m.task.as_ref())
        .and_then(|t| t.instruction.clone());
      let auto_ch = if hop_depth == 0 {
        msg
          .and_then(|m| m.auto_routed_channel.as_deref())
          .and_then(ProviderId::parse)
      } else {
        None
      };
      (instr, auto_ch)
    };
    let stage_hint = if let Some(instr) = task_instruction.filter(|s| !s.trim().is_empty()) {
      Some(instr)
    } else if hop_depth > 0 {
      Some(format!("A2A 接力第 {hop_depth} 跳"))
    } else {
      None
    };
    let (actual_key, reply_text) = if let Some(reply) = recovered_reply {
      (member_key, reply)
    } else {
      match Box::pin(self.run_group_member_turn_with_failover(
          &app, &group_id, &member_key, &msg_id, &user_msg_id, &raw_user_content,
          stage_hint.as_deref(), None, None, hop_depth, auto_ch.as_ref(),
        ))
        .await
      {
        Some(reply) => reply,
        None => {
          if self.group_stop_version(&group_id) != stop_ver {
            return;
          }
          let snap_opt = {
            let mut locked = self.inner.lock().await;
            if let Some(g) = locked.store.group_chats.iter_mut().find(|g| g.id == group_id) {
              let msg_meta = g
                .messages
                .iter()
                .find(|m| m.id == msg_id)
                .map(|m| (m.status, m.error.clone(), m.task.as_ref().and_then(|t| t.task_card_id.clone())));
              let (msg_status, msg_err, linked_card_id) = msg_meta
                .unwrap_or((GroupReplyStatus::Error, None, None));
              let has_other_active_branch = g.messages.iter().any(|m| {
                m.id != msg_id
                  && m.role == "assistant"
                  && m.task.as_ref().is_some_and(|t| t.user_msg_id == user_msg_id)
                  && matches!(
                    m.status,
                    GroupReplyStatus::Queued
                      | GroupReplyStatus::Sending
                      | GroupReplyStatus::Streaming
                      | GroupReplyStatus::WaitingApproval
                  )
              });
              let card_idx = g.task_cards.iter().position(|c| {
                linked_card_id.as_deref().is_some_and(|cid| c.id == cid)
                  || c.root_user_msg_id.as_deref() == Some(user_msg_id.as_str())
              });
              if let Some(c_idx) = card_idx {
                let prev_card = g.task_cards[c_idx].clone();
                let err_reason = if msg_status == GroupReplyStatus::WaitingApproval {
                  "等待人工审批确认".to_string()
                } else {
                  msg_err.unwrap_or_else(|| "成员执行失败".to_string())
                };
                if msg_status == GroupReplyStatus::WaitingApproval {
                  g.task_cards[c_idx].status = GroupTaskCardStatus::InProgress;
                  g.task_cards[c_idx].step_label = "Menunggu persetujuan".to_string();
                  g.task_cards[c_idx].last_error = None;
                  g.task_cards[c_idx].updated_at_ms = now_ms();
                } else if has_other_active_branch {
                  if g.task_cards[c_idx].last_error.is_none() {
                    g.task_cards[c_idx].last_error = Some(err_reason);
                  }
                  g.task_cards[c_idx].updated_at_ms = now_ms();
                } else {
                  g.task_cards[c_idx].status = GroupTaskCardStatus::Blocked;
                  g.task_cards[c_idx].last_error = Some(err_reason);
                  g.task_cards[c_idx].updated_at_ms = now_ms();
                }
                if locked.persist_metadata().is_err() {
                  if let Some(g_mut) = locked.store.group_chats.iter_mut().find(|g| g.id == group_id) {
                    if let Some(c_mut) = g_mut.task_cards.get_mut(c_idx) {
                      *c_mut = prev_card;
                    }
                  }
                  None
                } else {
                  self.mark_store_dirty();
                  Some(Self::snapshot_from_locked(&locked))
                }
              } else {
                None
              }
            } else {
              None
            }
          };
          if let Some(snap) = snap_opt {
            self.emit_snapshot(&app, &snap);
          }
          return;
        }
      }
    };

    if self.group_stop_version(&group_id) != stop_ver {
      return;
    }

    let group_automation_allowed = true;

    enum NextHopOutcome {
      Spawn {
        snap: ManagerSnapshot,
        spawned: Vec<(AccountKey, String, String, Option<u8>)>,
      },
      EmitOnly(ManagerSnapshot),
    }

    let outcome = {
      let mut locked = self.inner.lock().await;
      if self.group_stop_version(&group_id) != stop_ver {
        return;
      }
      let Some(g_idx) = locked
        .store
        .group_chats
        .iter()
        .position(|g| g.id == group_id)
      else {
        return;
      };

      let ts = now_ms();
      let is_nudge_turn = locked.store.group_chats[g_idx]
        .messages
        .iter()
        .find(|m| m.id == user_msg_id)
        .is_some_and(|m| m.content.trim_start().starts_with("[进度催办]"));
      let Some((msg_media, msg_sender_name, linked_card_id, msg_task_kind)) = locked.store.group_chats[g_idx]
        .messages
        .iter()
        .find(|message| message.id == msg_id)
        .map(|message| {
          (
            message.media.clone(),
            message.sender_name.clone(),
            message.task.as_ref().and_then(|t| t.task_card_id.clone()),
            message.task.as_ref().map(|t| t.kind),
          )
        })
      else {
        return;
      };

      let extracted_deliverables: Vec<TaskDeliverable> =
        if !group_automation_allowed
          || (reply_text.trim().is_empty() && msg_media.is_empty())
        {
          Vec::new()
        } else {
          Vec::new()
        };
      let prev_cards = locked.store.group_chats[g_idx].task_cards.clone();
      let target_card_idx = if group_automation_allowed {
        locked.store.group_chats[g_idx]
          .task_cards
          .iter()
          .position(|c| {
            linked_card_id.as_deref().is_some_and(|cid| c.id == cid)
              || c.root_user_msg_id.as_deref() == Some(user_msg_id.as_str())
          })
      } else {
        None
      };
      if let Some(c_idx) = target_card_idx {
        let card = &mut locked.store.group_chats[g_idx].task_cards[c_idx];
        for item in &extracted_deliverables {
          if !card.deliverables.iter().any(|d| d.path_or_url == item.path_or_url) {
            card.deliverables.push(item.clone());
          }
        }
        card.updated_at_ms = ts;
        card.last_nudged_at_ms = None;
        card.escalated_at_ms = None;
      }

      let max_hops = locked.store.group_chats[g_idx]
        .max_relay_hops
        .clamp(1, MAX_GROUP_RELAY_HOPS);
      let allow_return = locked.store.group_chats[g_idx].allow_relay_return;
      let max_revisits = locked.store.group_chats[g_idx].max_revisits_per_member;
      let eligible_members = Self::collect_group_eligible_members_locked(&locked, g_idx);

      let card_template_info = target_card_idx
        .and_then(|c_idx| {
          let c = &locked.store.group_chats[g_idx].task_cards[c_idx];
          Some((c.template_id.clone()?, c.template_step_index?))
        });
      let active_tpl = card_template_info.as_ref().and_then(|(tpl_id, _)| {
        locked.store.group_chats[g_idx]
          .relay_templates
          .iter()
          .find(|t| t.id == *tpl_id)
          .cloned()
      });
      let effective_max_hops = active_tpl
        .as_ref()
        .map(|tpl| {
          max_hops
            .max((tpl.steps.len().saturating_sub(1)) as u8)
            .min(MAX_GROUP_RELAY_HOPS)
        })
        .unwrap_or(max_hops);

      let is_a2a_mode = locked.store.group_chats[g_idx].workflow_mode == GroupWorkflowMode::A2aRelay
        || msg_task_kind == Some(GroupTaskKind::A2aRelay)
        || card_template_info.is_some();

      let mut next_targets: Vec<AccountKey> = Vec::new();
      let mut next_template_step: Option<(u8, String, String)> = None;
      let mut explicit_handoff_used = false;
      let mut blocked_reason: Option<String> = None;
      let mut pingpong_intercepted_msg: Option<Option<String>> = None;

      // Pool peserta ronde dari targets pesan pengguna; estafet satu
      // rantai berurutan di dalam pool ini.
      let pool_keys: Vec<AccountKey> = locked.store.group_chats[g_idx]
        .messages
        .iter()
        .find(|m| m.id == user_msg_id && m.role == "user")
        .map(|m| m.targets.clone())
        .filter(|targets| !targets.is_empty())
        .unwrap_or_else(|| eligible_members.iter().map(|(k, _)| k.clone()).collect());
      let pool_members: Vec<(AccountKey, String)> = eligible_members
        .iter()
        .filter(|(k, _)| pool_keys.contains(k))
        .cloned()
        .collect();
      let mut visited: Vec<AccountKey> = locked.store.group_chats[g_idx]
        .messages
        .iter()
        .filter(|message| {
          message.task.as_ref().is_some_and(|task| {
            task.kind == GroupTaskKind::A2aRelay && task.user_msg_id == user_msg_id
          })
        })
        .filter_map(|message| message.sender.clone())
        .collect();
      visited.push(actual_key.clone());
      let pool_exhausted = pool_keys.iter().all(|k| visited.contains(k));
      let template_done = match (active_tpl.as_ref(), card_template_info.as_ref()) {
        (Some(tpl), Some((_, cur_step_idx))) => {
          (*cur_step_idx as usize) + 1 >= tpl.steps.len()
        }
        _ => false,
      };

      if is_a2a_mode && hop_depth < effective_max_hops {

        let all_members: Vec<(AccountKey, String)> = locked.store.group_chats[g_idx]
          .members
          .iter()
          .map(|m| {
            let alias = Self::resolve_member_alias_locked(&locked, m)
              .unwrap_or_else(|| m.uuid.chars().take(6).collect());
            (m.clone(), alias)
          })
          .collect();
        if !reply_text.trim().is_empty() {
          if let Err(reason) =
            Self::parse_at_mentions_checked(&reply_text, &all_members, &eligible_members)
          {
            blocked_reason = Some(format!("Handoff estafet tidak dijalankan: {reason}"));
          }
        }
        let explicit_targets = if reply_text.trim().is_empty() || blocked_reason.is_some() {
          Vec::new()
        } else {
          Self::select_a2a_relay_targets(
            &reply_text,
            &actual_key,
            &pool_members,
            &visited,
            1,
            allow_return,
            max_revisits,
          )
        };
        if !explicit_targets.is_empty() {
          let mut chain_done: Vec<&GroupChatMessage> = locked.store.group_chats[g_idx]
            .messages
            .iter()
            .filter(|m| {
              m.id != msg_id
                && m.role == "assistant"
                && m.status == GroupReplyStatus::Done
                && m.sender.is_some()
                && m.task.as_ref().is_some_and(|task| {
                  task.kind == GroupTaskKind::A2aRelay && task.user_msg_id == user_msg_id
                })
            })
            .collect();
          chain_done.sort_by_key(|m| m.created_at_ms);
          let chain_done_refs: Vec<(&AccountKey, &str, usize)> = chain_done
            .iter()
            .filter_map(|m| Some((m.sender.as_ref()?, m.content.as_str(), m.media.len())))
            .collect();
          let mut pingpong_reason: Option<String> = None;
          let filtered_targets: Vec<AccountKey> = explicit_targets
            .into_iter()
            .filter(|t| {
              if let Some(reason) = Self::should_circuit_break_a2a_pingpong(
                &chain_done_refs,
                &actual_key,
                &reply_text,
                &extracted_deliverables,
                t,
                &eligible_members,
              ) {
                if pingpong_reason.is_none() {
                  pingpong_reason = Some(reason);
                }
                false
              } else {
                true
              }
            })
            .collect();
          if filtered_targets.is_empty() {
            if let Some(reason) = pingpong_reason {
              if let Some(cur_msg) = locked.store.group_chats[g_idx]
                .messages
                .iter_mut()
                .find(|m| m.id == msg_id)
              {
                pingpong_intercepted_msg = Some(cur_msg.stage_label.clone());
                cur_msg.stage_label = Some("Estafet dihentikan".to_string());
              }
              blocked_reason = Some(reason);
            }
          } else {
            explicit_handoff_used = true;
            next_targets = filtered_targets;
            if let (Some(tpl), Some((_, cur_step_idx))) = (active_tpl.as_ref(), card_template_info.as_ref()) {
              if let Some(mapped_idx) = Self::resolve_template_step_on_explicit_handoff(
                &tpl.steps,
                *cur_step_idx,
                &next_targets[0],
              ) {
                next_template_step = Some(Self::build_template_step_context(
                  tpl,
                  mapped_idx,
                  mapped_idx <= *cur_step_idx as usize,
                ));
              }
            }
          }
        } else if blocked_reason.is_some() {
          // Handoff tak dikenal: berhenti jujur, kartu Blocked.
        } else if let (Some(tpl), Some((_, cur_step_idx))) = (active_tpl.as_ref(), card_template_info.as_ref()) {
          let next_idx = (*cur_step_idx as usize) + 1;
          if next_idx < tpl.steps.len() {
            let step = &tpl.steps[next_idx];
            if eligible_members.iter().any(|(k, _)| *k == step.member) {
              next_targets.push(step.member.clone());
              next_template_step = Some(Self::build_template_step_context(tpl, next_idx, false));
            } else {
              blocked_reason = Some(format!(
                "Anggota langkah template {}/{} sedang tidak bisa menerima pesan",
                next_idx + 1,
                tpl.steps.len()
              ));
            }
          }
        } else if let Some(next_key) = pool_keys
          .iter()
          .find(|k| *k != &actual_key && !visited.contains(k))
        {
          // Tanpa mention: giliran berikutnya sesuai urutan peserta.
          if pool_members.iter().any(|(k, _)| k == next_key) {
            next_targets.push(next_key.clone());
          } else {
            blocked_reason = Some(
              "Peserta estafet berikutnya sedang tidak bisa menerima pesan".to_string(),
            );
          }
        }
      } else if is_a2a_mode {
        if let (Some(tpl), Some((_, cur_step_idx))) = (active_tpl.as_ref(), card_template_info.as_ref()) {
          if (*cur_step_idx as usize) + 1 < tpl.steps.len() {
            blocked_reason = Some(format!(
              "Batas hop estafet tercapai ({effective_max_hops}); langkah template berikutnya belum dijalankan"
            ));
          }
        } else if !pool_exhausted {
          blocked_reason = Some(format!(
            "Batas hop estafet tercapai ({effective_max_hops}) sebelum semua peserta menerima giliran"
          ));
        }
      }

      let has_other_active_branch = locked.store.group_chats[g_idx].messages.iter().any(|m| {
        m.id != msg_id
          && m.role == "assistant"
          && m.task.as_ref().is_some_and(|t| t.user_msg_id == user_msg_id)
          && matches!(
            m.status,
            GroupReplyStatus::Queued
              | GroupReplyStatus::Sending
              | GroupReplyStatus::Streaming
              | GroupReplyStatus::WaitingApproval
          )
      });
      let has_other_unresolved_err = locked.store.group_chats[g_idx].messages.iter().any(|m| {
        m.id != msg_id
          && m.role == "assistant"
          && m.task.as_ref().is_some_and(|t| t.user_msg_id == user_msg_id)
          && matches!(
            m.status,
            GroupReplyStatus::Error
              | GroupReplyStatus::NeedsAuth
              | GroupReplyStatus::WaitingApproval
          )
      });

      if next_targets.is_empty() {
        let mut updated_card = false;
        if let Some(c_idx) = target_card_idx {
          let card = &mut locked.store.group_chats[g_idx].task_cards[c_idx];
          if !has_other_active_branch {
            if let Some(reason) = blocked_reason {
              card.status = GroupTaskCardStatus::Blocked;
              card.last_error = Some(reason);
            } else if has_other_unresolved_err {
              card.status = GroupTaskCardStatus::Blocked;
              if card.last_error.is_none() {
                card.last_error = Some("并行分支存在失败或待审批消息".to_string());
              }
            } else if is_nudge_turn {
              let explicit_done = ["已完成", "已全部完成", "任务完成", "交付完成"]
                .iter()
                .any(|kw| reply_text.contains(kw))
                && !["处理中", "进行中", "还在", "稍等", "还未完成", "还没完成", "暂未完成"]
                  .iter()
                  .any(|kw| reply_text.contains(kw));
              if !extracted_deliverables.is_empty() || explicit_done {
                card.status = GroupTaskCardStatus::Done;
                card.last_error = None;
              } else {
                card.status = GroupTaskCardStatus::InProgress;
                card.last_error = None;
              }
            } else if pool_exhausted || template_done || pool_keys.len() <= 1 {
              card.status = GroupTaskCardStatus::Done;
              card.last_error = None;
            } else {
              // Tanpa handoff dan peserta belum semua kebagian: bukan Done.
              card.status = GroupTaskCardStatus::Blocked;
              card.last_error = Some(
                "Estafet berhenti sebelum semua peserta menerima giliran".to_string(),
              );
            }
          }
          card.updated_at_ms = ts;
          card.last_nudged_at_ms = None;
          card.escalated_at_ms = None;
          updated_card = true;
        }
        let updated_msg = pingpong_intercepted_msg.is_some();
        if updated_card || updated_msg {
          let persist_res = if updated_msg {
            locked.persist()
          } else {
            locked.persist_metadata()
          };
          if persist_res.is_err() {
            locked.store.group_chats[g_idx].task_cards = prev_cards;
            if let Some(prev_label) = pingpong_intercepted_msg {
              if let Some(cur_msg) = locked.store.group_chats[g_idx]
                .messages
                .iter_mut()
                .find(|m| m.id == msg_id)
              {
                cur_msg.stage_label = prev_label;
              }
            }
            None
          } else {
            self.mark_store_dirty();
            Some(NextHopOutcome::EmitOnly(Self::snapshot_from_locked(&locked)))
          }
        } else {
          None
        }
      } else {
        let speaker_raw_alias = Self::resolve_member_alias_locked(&locked, &actual_key)
          .unwrap_or_else(|| actual_key.uuid.chars().take(6).collect());
        let speaker_alias = Self::format_disambiguated_member_mention_token(
          &actual_key,
          &speaker_raw_alias,
          &eligible_members,
        );
        let next_hop = hop_depth + 1;
        let resolve_step_for_target = |tk: &AccountKey| -> Option<(u8, String, String)> {
          if let (Some(tpl), Some((_, cur_step_idx))) = (active_tpl.as_ref(), card_template_info.as_ref()) {
            if explicit_handoff_used {
              Self::resolve_template_step_on_explicit_handoff(&tpl.steps, *cur_step_idx, tk)
                .map(|mapped_idx| {
                  Self::build_template_step_context(tpl, mapped_idx, mapped_idx <= *cur_step_idx as usize)
                })
            } else {
              let next_idx = (*cur_step_idx as usize) + 1;
              (next_idx < tpl.steps.len() && tpl.steps[next_idx].member == *tk)
                .then(|| Self::build_template_step_context(tpl, next_idx, false))
            }
          } else {
            None
          }
        };
        let primary_template_step = resolve_step_for_target(&next_targets[0]).or(next_template_step);
        let stage_label = primary_template_step
          .as_ref()
          .map(|s| s.1.clone())
          .unwrap_or_else(|| format!("Estafet A2A #{next_hop}"));

        let relay_prompt = Self::build_a2a_relay_prompt(
          &speaker_alias,
          &reply_text,
          &extracted_deliverables,
        );
        let mut spawned = Vec::with_capacity(next_targets.len());
        let previous_len = locked.store.group_chats[g_idx].messages.len();
        let first_next = next_targets[0].clone();
        let first_next_alias = Self::resolve_member_alias_locked(&locked, &first_next)
          .unwrap_or_else(|| first_next.uuid.chars().take(6).collect());
        let target_count = next_targets.len();

        for (offset, target_key) in next_targets.into_iter().enumerate() {
          let alias = Self::resolve_member_alias_locked(&locked, &target_key)
            .unwrap_or_else(|| target_key.uuid.chars().take(6).collect());
          let target_step = if offset == 0 {
            primary_template_step.clone()
          } else {
            resolve_step_for_target(&target_key)
          };
          let target_stage_label = target_step
            .as_ref()
            .map(|s| s.1.clone())
            .unwrap_or_else(|| {
              if target_count == 1 {
                stage_label.clone()
              } else {
                format!("Estafet A2A #{next_hop}")
              }
            });
          let target_step_instr = target_step.as_ref().map(|s| s.2.clone());
          let reply_msg_id = Uuid::new_v4().hyphenated().to_string();
          let mut next_task = GroupReplyTask::new(&user_msg_id, &relay_prompt, GroupTaskKind::A2aRelay);
          next_task.instruction = target_step_instr;
          next_task.task_card_id = linked_card_id.clone();
          next_task.source_msg_id = Some(msg_id.clone());
          locked.store.group_chats[g_idx].messages.push(GroupChatMessage {
            id: reply_msg_id.clone(),
            role: "assistant".to_string(),
            sender: Some(target_key.clone()),
            sender_name: alias,
            content: String::new(),
            created_at_ms: ts + (offset as u64) + 1,
            status: GroupReplyStatus::Queued,
            targets: Vec::new(),
            error: None,
            stage_label: Some(target_stage_label),
            hop_depth: next_hop,
            auto_routed_channel: None,
            media: Vec::new(),
            pending_approval: None,
            remote_id: None,
            note_actions: Vec::new(),
            reply_to_id: None,
            task: Some(Box::new(next_task)),
          });
          spawned.push((target_key, reply_msg_id, relay_prompt.clone(), Some(next_hop)));
        }

        if let Some(c_idx) = target_card_idx {
          let card = &mut locked.store.group_chats[g_idx].task_cards[c_idx];
          card.status = GroupTaskCardStatus::InProgress;
          card.current_owner = Some(first_next);
          card.current_owner_name = first_next_alias;
          card.step_label = stage_label;
          card.hop_count = next_hop;
          if let Some((idx, _, _)) = primary_template_step {
            card.template_step_index = Some(idx);
          }
          card.last_error = None;
          card.updated_at_ms = ts;
          card.last_nudged_at_ms = None;
          card.escalated_at_ms = None;
        }

        if locked.persist_metadata().is_err() {
          locked.store.group_chats[g_idx].messages.truncate(previous_len);
          locked.store.group_chats[g_idx].task_cards = prev_cards;
          return;
        }
        self.mark_store_dirty();
        let snap = Self::snapshot_from_locked(&locked);
        Some(NextHopOutcome::Spawn {
          snap,
          spawned: spawned
            .into_iter()
            .map(|(tk, rid, rp, _)| (tk, rid, rp, Some(next_hop)))
            .collect(),
        })
      }
    };

    match outcome {
      Some(NextHopOutcome::EmitOnly(snap)) => {
        self.emit_snapshot(&app, &snap);
      }
      Some(NextHopOutcome::Spawn { snap, spawned }) => {
        if self.group_stop_version(&group_id) != stop_ver {
          return;
        }
        self.emit_snapshot(&app, &snap);
        for (target_key, new_msg_id, relay_prompt, next_hop_opt) in spawned {
          let next_hop = next_hop_opt.unwrap_or(hop_depth + 1);
          let mgr = Arc::clone(&self);
          let app_h = app.clone();
          let gid = group_id.clone();
          let uid = user_msg_id.clone();
          tauri::async_runtime::spawn(mgr.run_group_a2a_chain(
            app_h,
            gid,
            target_key,
            new_msg_id,
            uid,
            relay_prompt,
            next_hop,
            None,
          ));
        }
      }
      None => {}
    }
    })
  }
}
