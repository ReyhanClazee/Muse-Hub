use super::*;

impl SessionManager {


  #[cfg(desktop)]
  pub(super) async fn handle_external_google_oauth(
    self: &Arc<Self>,
    app: &AppHandle,
    key: AccountKey,
    view_instance_id: u64,
    oauth_url: String,
  ) {
    if key.provider_id.is_muse() {
      self
        .trigger_muse_external_google_oauth(app, key, view_instance_id, oauth_url)
        .await;
    } else {
      self.open_account_login_in_browser(app, &key, view_instance_id).await;
    }
  }

  #[cfg(desktop)]
  pub(super) async fn trigger_muse_external_google_oauth(
    &self,
    app: &AppHandle,
    key: AccountKey,
    view_instance_id: u64,
    oauth_url: String,
  ) {
    let valid_https = Url::parse(&oauth_url)
      .map(|u| u.scheme() == "https")
      .unwrap_or(false);
    if !valid_https {
      self.open_account_login_in_browser(app, &key, view_instance_id).await;
      return;
    }

    let is_visible_extra = Self::is_view_visible_for_popup(
      &self.active_view_id,
      &self.visible_extra_view_ids,
      view_instance_id,
    );
    {
      let locked = self.inner.lock().await;
      let matches = locked
        .active_slot
        .as_ref()
        .map(|s| s.account_key == key && s.view_instance_id == view_instance_id)
        .unwrap_or(false);
      if !matches && !is_visible_extra {
        return;
      }
    }

    let open_url = oauth_url.clone();
    let open_res = tokio::task::spawn_blocking(move || platform::open_external_browser(&open_url))
      .await
      .map_err(|e| format!("拉起系统浏览器任务异常: {e}"))
      .and_then(|r| r);

    let snap_opt = {
      let mut locked = self.inner.lock().await;
      let matches = locked
        .active_slot
        .as_ref()
        .map(|s| s.account_key == key && s.view_instance_id == view_instance_id)
        .unwrap_or(false);
      if !matches && !is_visible_extra {
        None
      } else {
        locked.notice = Some(match open_res {
          Ok(()) => "已在系统浏览器打开 Google 授权页；完成授权后本页连接器状态会自动同步（如回调页提示登录，请在系统浏览器登录同一 Muse 账号）".to_string(),
          Err(err) => format!("拉起系统浏览器完成 Google 授权失败：{err}"),
        });
        Some(Self::snapshot_from_locked(&locked))
      }
    };

    if let Some(snap) = snap_opt {
      self.emit_snapshot(app, &snap);
    }
  }


}
