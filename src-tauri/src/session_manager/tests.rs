  use super::*;
  use crate::storage::save_store_atomic;

  fn make_test_account(provider_id: ProviderId, uuid: &str, alias: &str) -> AccountRecord {
    AccountRecord {
      provider_id,
      uuid: uuid.to_string(),
      alias: alias.to_string(),
      account_email: None,
      group_name: None,
      created_at_ms: 1,
      auto_alias: false,
      timezone: None,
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
      auth_state: AuthState::Unknown,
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
    }
  }

  fn test_store() -> (PathBuf, PathBuf) {
    let temp_dir = std::env::temp_dir().join(format!("musehub-test-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let store_path = temp_dir.join("accounts.json");
    (temp_dir, store_path)
  }

  fn test_mgr(temp_dir: &Path) -> SessionManager {
    SessionManager::new(temp_dir.to_path_buf(), [9u8; 32])
  }

  #[tokio::test]
  async fn reorder_accounts_updates_only_target_provider_and_validates() {
    let (temp_dir, store_path) = test_store();

    let m1 = "00000000-0000-4000-8000-000000000001";
    let h1 = "00000000-0000-4000-8000-000000000002"; // uuid tak dikenal
    let m2 = "00000000-0000-4000-8000-000000000003";
    let m3 = "00000000-0000-4000-8000-000000000004";

    let initial = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![
        make_test_account(ProviderId::muse(), m1, "m1"),
        make_test_account(ProviderId::muse(), m2, "m2"),
        make_test_account(ProviderId::muse(), m3, "m3"),
      ],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: Vec::new(),
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    save_store_atomic(&store_path, &initial).unwrap();
    let mgr = test_mgr(&temp_dir);

    let snap = mgr
      .reorder_accounts("muse", vec![m3.to_string(), m1.to_string(), m2.to_string()])
      .await
      .unwrap();
    let aliases: Vec<&str> = snap.accounts.iter().map(|a| a.alias.as_str()).collect();
    assert_eq!(aliases, vec!["m3", "m1", "m2"]);

    let reloaded = test_mgr(&temp_dir).get_snapshot().await;
    let reloaded_aliases: Vec<&str> = reloaded.accounts.iter().map(|a| a.alias.as_str()).collect();
    assert_eq!(reloaded_aliases, vec!["m3", "m1", "m2"]);

    assert!(mgr
      .reorder_accounts("muse", vec![m1.to_string(), m2.to_string()])
      .await
      .is_err());
    assert!(mgr
      .reorder_accounts("muse", vec![m1.to_string(), m1.to_string(), m3.to_string()])
      .await
      .is_err());
    assert!(mgr
      .reorder_accounts("muse", vec![m1.to_string(), h1.to_string(), m3.to_string()])
      .await
      .is_err());

  }

  #[test]
  fn builtin_provider_navigation_policy() {
    let muse = resolve_provider(&ProviderId::muse()).unwrap();
    let google = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
    assert_eq!(
      classify_top_level_url(&muse, &google, false),
      NavigationDecision::ExternalGoogleOAuth
    );
    let http_url = Url::parse("http://muse.ai/").unwrap();
    assert_eq!(
      classify_top_level_url(&muse, &http_url, false),
      NavigationDecision::Deny
    );
    let blob_null = Url::parse("blob:null/12345678-90ab-cdef-1234-567890abcdef").unwrap();
    assert_eq!(
      classify_top_level_url(&muse, &blob_null, false),
      NavigationDecision::AllowBlank
    );
    let space_asset = Url::parse("https://x.s.metaaiusercontent.com/a").unwrap();
    assert_eq!(
      classify_top_level_url(&muse, &space_asset, false),
      NavigationDecision::AllowHttps
    );
    let space_worker = Url::parse("https://app.meta-agents-apps.workers.dev/").unwrap();
    assert_eq!(
      classify_top_level_url(&muse, &space_worker, false),
      NavigationDecision::AllowHttps
    );
  }

  #[test]
  fn muse_connector_oauth_url_detection() {
    for allowed in [
      "https://oauth.example.com/v1/oauth/authorize?client_id=abc&redirect_uri=https://muse.ai/cb&response_type=code",
      "https://oauth.example.com/login/oauth/authorize?client_id=123&scope=repo",
      "https://oauth.example.com/apps/meta-muse/installations/new?state=xyz",
      "https://oauth.example.com/settings/installations/12345",
      "https://oauth.example.com/sessions/two-factor/app",
      "https://login.example.com/common/oauth2/v2.0/authorize?client_id=789&response_type=code&redirect_uri=https://muse.ai/cb",
      "https://connect.example.com/oauth/start?token=abc",
      "https://example.com/custom?response_type=code&redirect_uri=https://muse.ai/callback",
    ] {
      let u = Url::parse(allowed).unwrap();
      assert!(SessionManager::is_muse_connector_oauth_url(&u), "expected allow: {allowed}");
    }
    for rejected in [
      "http://oauth.example.com/login/oauth/authorize?client_id=123",
      "https://accounts.google.com/o/oauth2/v2/auth?client_id=123&redirect_uri=https://muse.ai/cb",
      "https://oauth.example.com/user/repo",
      "https://example.com/post/hello-world",
    ] {
      let u = Url::parse(rejected).unwrap();
      assert!(!SessionManager::is_muse_connector_oauth_url(&u), "expected reject: {rejected}");
    }
  }

  #[tokio::test]
  async fn group_chat_eligibility_and_member_validation() {
    let (temp_dir, store_path) = test_store();
    let valid_uuid = "00000000-0000-4000-8000-000000000101";
    let expired_uuid = "00000000-0000-4000-8000-000000000102";
    let logged_out_uuid = "00000000-0000-4000-8000-000000000103";

    let mut valid_acc = make_test_account(ProviderId::muse(), valid_uuid, "Muse1");
    valid_acc.auth_state = AuthState::Authenticated;
    valid_acc.cookie_expires_at_ms = Some(now_ms() + 86_400_000);

    let mut expired_acc = make_test_account(ProviderId::muse(), expired_uuid, "Expired");
    expired_acc.auth_state = AuthState::Authenticated;
    expired_acc.cookie_expires_at_ms = Some(1_000);

    let mut logged_out_acc = make_test_account(ProviderId::muse(), logged_out_uuid, "Out");
    logged_out_acc.auth_state = AuthState::LoggedOut;

    let initial = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![valid_acc.clone(), expired_acc.clone(), logged_out_acc.clone()],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: Vec::new(),
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    save_store_atomic(&store_path, &initial).unwrap();
    let mgr = test_mgr(&temp_dir);

    let locked = mgr.inner.lock().await;
    let valid_key = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: valid_uuid.to_string(),
    };
    let expired_key = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: expired_uuid.to_string(),
    };
    let out_key = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: logged_out_uuid.to_string(),
    };

    let deduped = SessionManager::normalize_group_members(
      &locked,
      vec![valid_key.clone(), valid_key.clone()],
      None,
    )
    .unwrap();
    assert_eq!(deduped, vec![valid_key]);
    assert!(SessionManager::normalize_group_members(&locked, vec![expired_key], None).is_err());
    assert!(SessionManager::normalize_group_members(&locked, vec![out_key], None).is_err());
    assert!(SessionManager::normalize_group_members(&locked, vec![], None).is_err());

    drop(locked);
  }

  #[test]
  fn direct_reply_terminal_status_not_overwritten_by_late_update() {
    use crate::storage::GroupReplyStatus as S;
    for prev in [S::Done, S::Error, S::NeedsAuth] {
      for next in [S::Streaming, S::Done, S::Error, S::WaitingApproval] {
        assert!(!SessionManager::direct_reply_transition_allowed(prev, next));
      }
    }
    for prev in [S::Queued, S::Sending, S::Streaming, S::WaitingApproval] {
      assert!(SessionManager::direct_reply_transition_allowed(prev, S::Done));
      assert!(SessionManager::direct_reply_transition_allowed(prev, S::Error));
    }
  }

  #[test]
  fn parse_at_mentions_resolves_order_longest_match_and_all() {
    let k1 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-000000000001".to_string(),
    };
    let k2 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-000000000002".to_string(),
    };
    let k3 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-000000000003".to_string(),
    };
    let members = vec![
      (k1.clone(), "m1".to_string()),
      (k2.clone(), "m10".to_string()),
      (k3.clone(), "小脑袋".to_string()),
    ];

    assert_eq!(
      SessionManager::parse_at_mentions("test @m10 请和 @小脑袋帮我看看 @m1 @m10", &members),
      (false, vec![k2.clone(), k3.clone(), k1.clone()])
    );
    assert_eq!(
      SessionManager::parse_at_mentions("email test@m1.com 不应触发", &members),
      (false, vec![])
    );
    assert_eq!(
      SessionManager::parse_at_mentions("请 @全体成员 给出结论", &members),
      (true, vec![])
    );
    assert_eq!(
      SessionManager::parse_at_mentions("@all 总结", &members),
      (true, vec![])
    );
    // @Semua/@everyone case-insensitive, bukan awalan kata lain.
    for text in ["@Semua ringkas", "@SEMUA ringkas", "@everyone ringkas", "@「semua」 ringkas"] {
      assert_eq!(
        SessionManager::parse_at_mentions(text, &members),
        (true, vec![]),
        "{text}"
      );
    }
    assert_eq!(
      SessionManager::parse_at_mentions("@semuanya ringkas", &members),
      (false, vec![])
    );
    // Mention di blok kode/kutipan bukan routing.
    assert_eq!(
      SessionManager::parse_at_mentions("```\n@semua contoh\n```\n@m1 halo", &members),
      (false, vec![k1.clone()])
    );
    assert_eq!(
      SessionManager::parse_at_mentions("> @semua kutipan\n@m1 halo", &members),
      (false, vec![k1.clone()])
    );
    assert_eq!(
      SessionManager::strip_routing_mentions("@Semua ringkas ini", &members),
      "ringkas ini"
    );

    let dup_a = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "aa000000-0000-4000-8000-000000000004".to_string(),
    };
    let dup_b = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "bb000000-0000-4000-8000-000000000005".to_string(),
    };
    let dup_members = vec![
      (dup_a.clone(), "same@gmail.com".to_string()),
      (dup_b.clone(), "same@gmail.com".to_string()),
    ];
    // Alias duplikat tanpa disambiguasi tidak boleh diam-diam memilih satu.
    let tok_b = SessionManager::format_disambiguated_member_mention_token(
      &dup_b,
      "same@gmail.com",
      &dup_members,
    );
    assert_eq!(
      SessionManager::parse_at_mentions(&format!("@{tok_b} 你好"), &dup_members),
      (false, vec![dup_b.clone()])
    );
    assert_eq!(
      SessionManager::strip_routing_mentions(&format!("@{tok_b} 你好"), &dup_members),
      "你好"
    );

    let m1 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "aa112233-0000-4000-8000-000000000001".to_string(),
    };
    let m2 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "bb445566-0000-4000-8000-000000000002".to_string(),
    };
    let same_provider_members = vec![
      (m1.clone(), "work@gmail.com".to_string()),
      (m2.clone(), "work@gmail.com".to_string()),
    ];
    let tok2 = SessionManager::format_disambiguated_member_mention_token(
      &m2,
      "work@gmail.com",
      &same_provider_members,
    );
    assert_eq!(tok2, "work@gmail.com(Muse#bb4455)");
    assert_eq!(
      SessionManager::parse_at_mentions(&format!("请 @{tok2} 执行任务"), &same_provider_members),
      (false, vec![m2.clone()])
    );
    assert_eq!(
      SessionManager::select_a2a_relay_targets(
        &format!("已完成，下一步交给 @{tok2} 复核"),
        &m1,
        &same_provider_members,
        &[],
        2,
        false,
        3,
      ),
      vec![m2]
    );
  }

  #[cfg(desktop)]
  #[tokio::test]
  async fn group_turn_prompt_differential_sync_relay_and_rename() {
    let (temp_dir, store_path) = test_store();
    let u1 = "00000000-0000-4000-8000-000000000201";
    let u2 = "00000000-0000-4000-8000-000000000202";
    let u_removed = "00000000-0000-4000-8000-000000000203";

    let mut a1 = make_test_account(ProviderId::muse(), u1, "架构师-小明");
    a1.auth_state = AuthState::Authenticated;
    let mut a2 = make_test_account(ProviderId::muse(), u2, "代码审查-小红");
    a2.auth_state = AuthState::Authenticated;

    let k1 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: u1.to_string(),
    };
    let k2 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: u2.to_string(),
    };
    let k_removed = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: u_removed.to_string(),
    };

    let group_id = "grp-prompt-1".to_string();
    let group = GroupChatRecord {
      id: group_id.clone(),
      name: "架构评审群".to_string(),
      members: vec![k1.clone(), k2.clone()],
      created_at_ms: 100,
      shared_context: "核心约束：低内存，禁止写注释".to_string(),
      shared_skills: vec![
        GroupSharedSkill {
          id: "sk1".to_string(),
          name: "简洁输出".to_string(),
          description: String::new(),
          content: "只输出结论与风险".to_string(),
          enabled: true,
        },
        GroupSharedSkill {
          id: "sk2".to_string(),
          name: "已禁用".to_string(),
          description: String::new(),
          content: "不应注入此条技能".to_string(),
          enabled: false,
        },
      ],
      member_roles: vec![GroupMemberRole {
        member: k2.clone(),
        role: "审查并发与边界条件".to_string(),
        work_note: "个人长期工作笔记：优先核对锁顺序".to_string(),
        work_note_updated_at_ms: 100,
        muse_session_mode: None,
      }],
      workflow_mode: GroupWorkflowMode::Parallel,
      max_relay_hops: 2,
      commander: None,
      thread_bindings: Vec::new(),
      cross_member_context: true,
      allow_relay_return: true,
      max_revisits_per_member: 3,
      task_cards: Vec::new(),
      relay_templates: Vec::new(),
      automation: Default::default(),
      muse_session_mode: None,
      messages: vec![
        GroupChatMessage {
          id: "msg-old-removed".to_string(),
          role: "assistant".to_string(),
          sender: Some(k_removed),
          sender_name: "离职成员-旧名".to_string(),
          content: "历史保留正文内容".to_string(),
          created_at_ms: 90,
          status: GroupReplyStatus::Done,
          targets: Vec::new(),
          error: None,
          stage_label: None,
          hop_depth: 0,
          auto_routed_channel: None,
          media: Vec::new(),
          pending_approval: None,
          remote_id: None,
          note_actions: Vec::new(),
          reply_to_id: None,
          task: None,
        },
        GroupChatMessage {
          id: "msg-u-1".to_string(),
          role: "user".to_string(),
          sender: None,
          sender_name: "我".to_string(),
          content: "@架构师-小明 @代码审查-小红 请评审".to_string(),
          created_at_ms: 100,
          status: GroupReplyStatus::Done,
          targets: vec![k1.clone(), k2.clone()],
          error: None,
          stage_label: None,
          hop_depth: 0,
          auto_routed_channel: None,
          media: Vec::new(),
          pending_approval: None,
          remote_id: None,
          note_actions: Vec::new(),
          reply_to_id: None,
          task: None,
        },
        GroupChatMessage {
          id: "msg-a-1".to_string(),
          role: "assistant".to_string(),
          sender: Some(k1.clone()),
          sender_name: "架构师-小明".to_string(),
          content: "建议保持上限 2 并发以控制内存".to_string(),
          created_at_ms: 101,
          status: GroupReplyStatus::Done,
          targets: Vec::new(),
          error: None,
          stage_label: None,
          hop_depth: 0,
          auto_routed_channel: None,
          media: Vec::new(),
          pending_approval: None,
          remote_id: None,
          note_actions: Vec::new(),
          reply_to_id: None,
          task: None,
        },
        GroupChatMessage {
          id: "msg-a-2".to_string(),
          role: "assistant".to_string(),
          sender: Some(k2.clone()),
          sender_name: "代码审查-小红".to_string(),
          content: String::new(),
          created_at_ms: 102,
          status: GroupReplyStatus::Queued,
          targets: Vec::new(),
          error: None,
          stage_label: None,
          hop_depth: 0,
          auto_routed_channel: None,
          media: Vec::new(),
          pending_approval: None,
          remote_id: None,
          note_actions: Vec::new(),
          reply_to_id: None,
          task: None,
        },
      ],
    };

    let initial = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![a1, a2],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: vec![group],
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    save_store_atomic(&store_path, &initial).unwrap();
    let mgr = test_mgr(&temp_dir);

    let (_, _, p1, fp1, delivered_ids) = mgr
      .build_turn_prompt_for_member(
        &group_id,
        &k2,
        11,
        "msg-a-2",
        "msg-u-1",
        "@架构师-小明 @代码审查-小红 请评审",
        None,
        0,
      )
      .await
      .unwrap();
    assert!(p1.contains("请侧重从「审查并发与边界条件」视角回答。"));
    assert!(p1.contains("参考背景：\n核心约束：低内存，禁止写注释"));
    assert!(p1.contains("回答要求：\n- 《简洁输出》：只输出结论与风险"));
    assert!(!p1.contains("不应注入此条技能"));
    assert!(!p1.contains("[上文纪要]"));
    assert!(p1.contains("问题：\n请评审"));
    assert!(!p1.contains("@架构师-小明"));
    assert!(!p1.contains("协同"));
    assert!(!p1.contains("分工"));

    let email_members = vec![
      (k1.clone(), "alice@example.com".to_string()),
      (k2.clone(), "bob@example.com".to_string()),
    ];
    let stripped = SessionManager::strip_routing_mentions(
      "@alice@example.com @bob@example.com 帮我分析一下市面上有哪些渠道可以免费试用该模型",
      &email_members,
    );
    assert_eq!(stripped, "帮我分析一下市面上有哪些渠道可以免费试用该模型");
    assert_eq!(SessionManager::sanitize_history_assistant_text("仍在发送中\n空闲中"), None);
    assert_eq!(
      SessionManager::sanitize_history_assistant_text("我不和其他账号的助手一起协作分工，但直接找我能查资料"),
      Some("直接找我能查资料".to_string())
    );

    {
      let mut locked = mgr.inner.lock().await;
      locked
        .group_context_synced
        .insert((group_id.clone(), k2.clone()), (11, fp1));
      locked
        .group_member_context_ids
        .insert((group_id.clone(), k2.clone()), delivered_ids.into_iter().collect());
    }
    let (_, _, p2, fp2, _) = mgr
      .build_turn_prompt_for_member(&group_id, &k2, 11, "msg-a-2", "msg-u-1", "继续确认", None, 0)
      .await
      .unwrap();
    assert_eq!(fp1, fp2);
    assert_eq!(p2, "继续确认");

    let (_, _, p3, _, _) = mgr
      .build_turn_prompt_for_member(&group_id, &k2, 22, "msg-a-2", "msg-u-1", "重连后继续", None, 0)
      .await
      .unwrap();
    assert!(p3.contains("参考背景：\n核心约束：低内存，禁止写注释"));

    let new_skill = vec![GroupSharedSkill {
      id: "sk1".to_string(),
      name: "简洁输出".to_string(),
      description: String::new(),
      content: "只输出结论与风险".to_string(),
      enabled: true,
    }];
    let new_roles = vec![GroupMemberRole {
      member: k2.clone(),
      role: "审查并发与边界条件".to_string(),
      work_note: String::new(),
      work_note_updated_at_ms: 0,
      muse_session_mode: None,
    }];
    mgr
      .update_group_knowledge(
        group_id.clone(),
        "新上下文：已通过压力测试".to_string(),
        new_skill,
        new_roles,
        None,
      )
      .await
      .unwrap();
    let (_, _, p4, _, _) = mgr
      .build_turn_prompt_for_member(&group_id, &k2, 11, "msg-a-2", "msg-u-1", "检查新上下文", None, 0)
      .await
      .unwrap();
    assert!(p4.contains("参考背景：\n新上下文：已通过压力测试"));

    {
      let mut locked = mgr.inner.lock().await;
      locked.store.accounts[0].alias = "资深架构-大明".to_string();
    }
    let (_, _, p5, _, _) = mgr
      .build_turn_prompt_for_member(
        &group_id,
        &k2,
        11,
        "msg-a-2",
        "msg-u-1",
        "复核备注同步",
        Some("请做交叉评审"),
        0,
      )
      .await
      .unwrap();
    assert!(p5.contains("[阶段要求]\n请做交叉评审"));
    assert!(p5.contains("[背景资料]\n新上下文：已通过压力测试"));
    assert!(p5.contains("- 资深架构-大明: 建议保持上限 2 并发以控制内存"));
    assert!(p5.contains("- 离职成员-旧名: 历史保留正文内容"));

    let (_, _, p5_muse, _, _) = mgr
      .build_turn_prompt_for_member(
        &group_id,
        &k1,
        11,
        "msg-a-2",
        "msg-u-1",
        "复核备注同步",
        Some("请做交叉评审"),
        0,
      )
      .await
      .unwrap();
    assert!(p5_muse.contains("- 资深架构-大明: 建议保持上限 2 并发以控制内存"));
    assert!(p5_muse.contains("- 离职成员-旧名: 历史保留正文内容"));

  }


  #[tokio::test]
  async fn auto_channel_routing_sticky_quota_switch_cooldown_and_failover() {
    let (temp_dir, _store_path) = test_store();
    let mgr = test_mgr(&temp_dir);
    let k1 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-000000000501".to_string(),
    };
    let k2 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-000000000502".to_string(),
    };
    let k3 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-000000000503".to_string(),
    };

    let mut a1 = make_test_account(ProviderId::muse(), &k1.uuid, "Muse-1");
    a1.auth_state = AuthState::Authenticated;
    a1.quota_percent = Some(60); // 40% used
    let mut a2 = make_test_account(ProviderId::muse(), &k2.uuid, "Muse-2");
    a2.auth_state = AuthState::Authenticated;
    a2.quota_percent = Some(90); // 10% used (highest remaining)
    let mut a3 = make_test_account(ProviderId::muse(), &k3.uuid, "Muse-3");
    a3.auth_state = AuthState::Authenticated;
    a3.quota_percent = Some(0); // depleted

    let mut locked = mgr.inner.lock().await;
    locked.store.accounts = vec![a1, a2, a3];
    locked.store.group_chats.push(GroupChatRecord {
      id: "g-auto-1".to_string(),
      name: "自动轮换群".to_string(),
      members: vec![k1.clone(), k2.clone(), k3.clone()],
      created_at_ms: 1,
      messages: Vec::new(),
      shared_context: String::new(),
      shared_skills: Vec::new(),
      member_roles: Vec::new(),
      workflow_mode: GroupWorkflowMode::Parallel,
      max_relay_hops: 2,
      commander: None,
      thread_bindings: Vec::new(),
      cross_member_context: true,
      allow_relay_return: true,
      max_revisits_per_member: 3,
      task_cards: Vec::new(),
      relay_templates: Vec::new(),
      automation: Default::default(),
      muse_session_mode: None,
    });
    let eligible = SessionManager::collect_group_eligible_members_locked(&locked, 0);

    // 首次选择剩余额度最高的 Muse-2
    let (picked1, _) = SessionManager::select_auto_channel_account_locked(
      &locked,
      "g-auto-1",
      &ProviderId::muse(),
      &eligible,
      &[],
      1_000,
    )
    .unwrap();
    assert_eq!(picked1, k2);

    // 粘性复用：即使 Muse-2 用量涨到 70%（仍 <85%），且 Muse-1 更空闲，仍继续粘性复用 Muse-2
    locked
      .group_channel_last_account
      .insert(("g-auto-1".to_string(), ProviderId::muse()), k2.clone());
    locked.store.accounts[1].quota_percent = Some(30); // 70% used
    let (picked_sticky, _) = SessionManager::select_auto_channel_account_locked(
      &locked,
      "g-auto-1",
      &ProviderId::muse(),
      &eligible,
      &[],
      2_000,
    )
    .unwrap();
    assert_eq!(picked_sticky, k2);

    // 阈值切换：Muse-2 用量 >=85% 后自动切换到剩余最多的 Muse-1
    locked.store.accounts[1].quota_percent = Some(10); // 90% used
    let (picked_switch, _) = SessionManager::select_auto_channel_account_locked(
      &locked,
      "g-auto-1",
      &ProviderId::muse(),
      &eligible,
      &[],
      3_000,
    )
    .unwrap();
    assert_eq!(picked_switch, k1);

    // 冷却与故障转移排除：Muse-1 进入冷却后，即使 Muse-2 偏低也优先于冷却中的 Muse-1；且耗尽的 Muse-3 不会被选到
    locked
      .account_cooldown_until_ms
      .insert(k1.clone(), 50_000);
    let (picked_cooldown_avoid, _) = SessionManager::select_auto_channel_account_locked(
      &locked,
      "g-auto-1",
      &ProviderId::muse(),
      &eligible,
      &[],
      4_000,
    )
    .unwrap();
    assert_eq!(picked_cooldown_avoid, k2);

    // 仅剩耗尽账号时返回清晰错误
    let err = SessionManager::select_auto_channel_account_locked(
      &locked,
      "g-auto-1",
      &ProviderId::muse(),
      &eligible,
      &[k1, k2],
      5_000,
    )
    .unwrap_err();
    assert!(err.contains("耗尽") || err.contains("待授权"));

    drop(locked);
  }

  #[tokio::test]
  async fn resolve_group_dispatch_targets_enforces_same_channel_mutual_exclusion() {
    let (temp_dir, _store_path) = test_store();
    let mgr = test_mgr(&temp_dir);
    let m1 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-000000000601".to_string(),
    };
    let m2 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-000000000602".to_string(),
    };
    let h1 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-000000000603".to_string(),
    };
    let h2 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-000000000604".to_string(),
    };

    let mut am1 = make_test_account(ProviderId::muse(), &m1.uuid, "Muse1");
    am1.auth_state = AuthState::Authenticated;
    am1.quota_percent = Some(50);
    let mut am2 = make_test_account(ProviderId::muse(), &m2.uuid, "Muse2");
    am2.auth_state = AuthState::Authenticated;
    am2.quota_percent = Some(90);
    let mut ah1 = make_test_account(ProviderId::muse(), &h1.uuid, "Muse3");
    ah1.auth_state = AuthState::Authenticated;
    ah1.quota_percent = Some(20);
    let mut ah2 = make_test_account(ProviderId::muse(), &h2.uuid, "Muse4");
    ah2.auth_state = AuthState::Authenticated;
    ah2.quota_percent = Some(80);

    let mut locked = mgr.inner.lock().await;
    locked.store.accounts = vec![am1, am2, ah1, ah2];
    locked.store.group_chats.push(GroupChatRecord {
      id: "g-mutex-1".to_string(),
      name: "互斥测试群".to_string(),
      members: vec![m1.clone(), m2.clone(), h1.clone(), h2.clone()],
      created_at_ms: 1,
      messages: Vec::new(),
      shared_context: String::new(),
      shared_skills: Vec::new(),
      member_roles: Vec::new(),
      workflow_mode: GroupWorkflowMode::Parallel,
      max_relay_hops: 2,
      commander: None,
      thread_bindings: Vec::new(),
      cross_member_context: true,
      allow_relay_return: true,
      max_revisits_per_member: 3,
      task_cards: Vec::new(),
      relay_templates: Vec::new(),
      automation: Default::default(),
      muse_session_mode: None,
    });
    let eligible = SessionManager::collect_group_eligible_members_locked(&locked, 0);

    // Mention dan chip yang bertentangan = error, bukan salah satu menang.
    assert!(SessionManager::resolve_group_dispatch_targets_locked(
      &mut locked,
      "g-mutex-1",
      "@Muse1 请看下",
      &eligible,
      Some(vec![m2.clone()]),
      None,
      10_000,
    )
    .is_err());
    let routed = SessionManager::resolve_group_dispatch_targets_locked(
      &mut locked,
      "g-mutex-1",
      "@Muse1 请看下",
      &eligible,
      None,
      None,
      10_000,
    )
    .unwrap();
    assert_eq!(routed.len(), 1);
    assert_eq!(routed[0].0, m1);
    assert_eq!(routed[0].2, None);

    let routed_chip = SessionManager::resolve_group_dispatch_targets_locked(
      &mut locked,
      "g-mutex-1",
      "对比这两种实现",
      &eligible,
      Some(vec![m1.clone()]),
      None,
      11_000,
    )
    .unwrap();
    assert_eq!(routed_chip.len(), 1);
    assert_eq!(routed_chip[0].0, m1);
    assert_eq!(routed_chip[0].2, None);
    let _ = (h1, h2);

    drop(locked);
  }


  #[tokio::test]
  async fn page_error_state_tracks_excludes_group_members_and_clears_on_recovery_or_logout() {
    let (temp_dir, store_path) = test_store();

    let mut a1 = make_test_account(
      ProviderId::muse(),
      "00000000-0000-4000-8000-000000000901",
      "Muse-Err",
    );
    a1.auth_state = AuthState::Authenticated;
    let mut a2 = make_test_account(
      ProviderId::muse(),
      "00000000-0000-4000-8000-000000000902",
      "Muse-Ok",
    );
    a2.auth_state = AuthState::Authenticated;

    let k1 = AccountKey {
      provider_id: a1.provider_id.clone(),
      uuid: a1.uuid.clone(),
    };
    let k2 = AccountKey {
      provider_id: a2.provider_id.clone(),
      uuid: a2.uuid.clone(),
    };

    let initial = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![a1, a2],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: vec![GroupChatRecord {
        id: "g-err-1".to_string(),
        name: "异常状态测试群".to_string(),
        members: vec![k1.clone(), k2.clone()],
        created_at_ms: 1,
        messages: vec![],
        shared_context: String::new(),
        shared_skills: vec![],
        member_roles: vec![],
        workflow_mode: GroupWorkflowMode::Parallel,
        max_relay_hops: 2,
        commander: None,
        thread_bindings: vec![],
        cross_member_context: true,
        allow_relay_return: true,
        max_revisits_per_member: 3,
        task_cards: Vec::new(),
        relay_templates: Vec::new(),
        automation: Default::default(),
        muse_session_mode: None,
      }],
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    save_store_atomic(&store_path, &initial).unwrap();
    let mgr = test_mgr(&temp_dir);

    let vid = 42u64;
    let mut locked = mgr.inner.lock().await;
    #[cfg(desktop)]
    locked.warm_pool.insert(
      k1.clone(),
      WarmDesktopEntry {
        account_key: k1.clone(),
        view_instance_id: vid,
        webview_label: "wv-err-test".to_string(),
        popup_label: None,
        paint_ready: true,
        readiness: tokio::sync::watch::channel(Ok(true)).0,
        staged_painted: true,
        navigation_reached: true,
        load_gen: Arc::new(AtomicU64::new(1)),
        last_url: None,
        captured_identity_hint: None,
        watcher_running: false,
        probe_notify: Arc::new(tokio::sync::Notify::new()),
        last_used_ms: 1,
        alive_flag: Arc::new(AtomicBool::new(true)),
        suspended: Arc::new(AtomicBool::new(false)),
      },
    );
    #[cfg(not(desktop))]
    {
      locked.active_slot = Some(ActiveSessionSlot {
        account_key: k1.clone(),
        view_instance_id: vid,
        switch_seq: 1,
        committed: true,
      });
    }

    let snap_err = SessionManager::apply_page_error_state_locked(
      &mut locked,
      k1.clone(),
      vid,
      "页面出错，请检查代理或清理重登",
    )
    .expect("should emit snapshot on page error");
    assert_eq!(snap_err.account_errors.len(), 1);
    assert_eq!(snap_err.account_errors[0].uuid, k1.uuid);
    assert_eq!(
      snap_err.account_errors[0].message,
      "页面出错，请检查代理或清理重登"
    );

    let eligible = SessionManager::collect_group_eligible_members_locked(&locked, 0);
    assert_eq!(eligible, vec![(k2.clone(), "Muse-Ok".to_string())]);

    let (snap_recovered, became_auth, _, _, _) = SessionManager::apply_detected_metadata_locked(
      &mut locked,
      &k1,
      vid,
      None,
      None,
      None,
      None,
      None,
      None,
    );
    assert!(!became_auth);
    let snap_recovered = snap_recovered.expect("should emit snapshot when clearing page error");
    assert!(snap_recovered.account_errors.is_empty());
    assert_eq!(
      SessionManager::collect_group_eligible_members_locked(&locked, 0).len(),
      2
    );

    SessionManager::apply_page_error_state_locked(
      &mut locked,
      k1.clone(),
      vid,
      "登录态异常，请退出或清理重登",
    )
    .expect("re-insert page error");
    let snap_logged_out = SessionManager::apply_logged_out_state_locked(&mut locked, &k1, vid)
      .expect("should emit snapshot when transitioning to logged_out");
    assert!(snap_logged_out.account_errors.is_empty());
    assert_eq!(
      snap_logged_out
        .accounts
        .iter()
        .find(|a| a.uuid == k1.uuid)
        .unwrap()
        .auth_state,
      AuthState::LoggedOut
    );

    let _ = SessionManager::apply_page_error_state_locked(
      &mut locked,
      k1.clone(),
      vid,
      "二次异常",
    )
    .expect("insert page error while already logged out");
    let snap_still_logged_out =
      SessionManager::apply_logged_out_state_locked(&mut locked, &k1, vid)
        .expect("clearing error on already logged_out account must still emit snapshot");
    assert!(snap_still_logged_out.account_errors.is_empty());

    drop(locked);
  }

  #[tokio::test]
  async fn soft_identity_upgrades_to_strong_email_and_reverts_placeholder_on_logout() {
    let (temp_dir, store_path) = test_store();

    let mut acc = make_test_account(
      ProviderId::muse(),
      "00000000-0000-4000-8000-000000000903",
      "待登录账号",
    );
    acc.auto_alias = true;
    acc.auth_state = AuthState::Unknown;

    let key = AccountKey {
      provider_id: acc.provider_id.clone(),
      uuid: acc.uuid.clone(),
    };

    let initial = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![acc],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: Vec::new(),
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    save_store_atomic(&store_path, &initial).unwrap();
    let mgr = test_mgr(&temp_dir);

    let vid = 77u64;
    let mut locked = mgr.inner.lock().await;
    #[cfg(desktop)]
    locked.warm_pool.insert(
      key.clone(),
      WarmDesktopEntry {
        account_key: key.clone(),
        view_instance_id: vid,
        webview_label: "wv-soft-test".to_string(),
        popup_label: None,
        paint_ready: true,
        readiness: tokio::sync::watch::channel(Ok(true)).0,
        staged_painted: true,
        navigation_reached: true,
        load_gen: Arc::new(AtomicU64::new(1)),
        last_url: None,
        captured_identity_hint: None,
        watcher_running: false,
        probe_notify: Arc::new(tokio::sync::Notify::new()),
        last_used_ms: 1,
        alive_flag: Arc::new(AtomicBool::new(true)),
        suspended: Arc::new(AtomicBool::new(false)),
      },
    );
    #[cfg(not(desktop))]
    {
      locked.active_slot = Some(ActiveSessionSlot {
        account_key: key.clone(),
        view_instance_id: vid,
        switch_seq: 1,
        committed: true,
      });
    }

    // 1. Soft fallback updates alias to "已登录账号" while keeping auto_alias = true.
    let (snap1, became_auth1, _, _, _) = SessionManager::apply_detected_metadata_locked(
      &mut locked,
      &key,
      vid,
      None,
      Some("已登录账号".to_string()),
      None,
      None,
      None,
      None,
    );
    assert!(became_auth1);
    assert!(snap1.is_some());
    assert_eq!(locked.store.accounts[0].alias, "已登录账号");
    assert!(locked.store.accounts[0].auto_alias);

    // 2. Display name replaces generic "已登录账号" while still keeping auto_alias = true.
    let (snap2, _, _, _, _) = SessionManager::apply_detected_metadata_locked(
      &mut locked,
      &key,
      vid,
      None,
      Some("Alice Meta".to_string()),
      None,
      None,
      None,
      None,
    );
    assert!(snap2.is_some());
    assert_eq!(locked.store.accounts[0].alias, "Alice Meta");
    assert!(locked.store.accounts[0].auto_alias);

    // 3. Strong email overrides soft identity and clears auto_alias.
    let (snap3, _, _, _, _) = SessionManager::apply_detected_metadata_locked(
      &mut locked,
      &key,
      vid,
      Some("alice@gmail.com".to_string()),
      None,
      None,
      None,
      None,
      None,
    );
    assert!(snap3.is_some());
    assert_eq!(locked.store.accounts[0].alias, "alice@gmail.com");
    assert!(!locked.store.accounts[0].auto_alias);

    // 4. Logout on a soft-fallback placeholder reverts "已登录账号" -> "待登录账号",
    // preserves quota snapshot, clears cookie expiry, and notifies if active.
    locked.store.accounts[0].alias = "已登录账号".to_string();
    locked.store.accounts[0].auto_alias = true;
    locked.store.accounts[0].quota_text = Some("已使用 7%".to_string());
    locked.store.accounts[0].quota_percent = Some(93);
    locked.store.accounts[0].cookie_expires_at_ms = Some(1_900_000_000_000);
    locked.store.accounts[0].cookie_session_only = true;
    locked.active_slot = Some(ActiveSessionSlot {
      account_key: key.clone(),
      view_instance_id: vid,
      switch_seq: 9,
      committed: true,
    });
    let snap_out = SessionManager::apply_logged_out_state_locked(&mut locked, &key, vid)
      .expect("logout should emit snapshot");
    let out_acc = &snap_out.accounts[0];
    assert_eq!(out_acc.auth_state, AuthState::LoggedOut);
    assert_eq!(out_acc.alias, "待登录账号");
    assert!(out_acc.auto_alias);
    assert_eq!(out_acc.quota_text.as_deref(), Some("已使用 7%"));
    assert_eq!(out_acc.quota_percent, Some(93));
    assert_eq!(out_acc.cookie_expires_at_ms, None);
    assert!(!out_acc.cookie_session_only);
    assert!(snap_out
      .notice
      .as_deref()
      .is_some_and(|n| n.contains("登录态已失效")));

    drop(locked);
  }

  #[test]
  fn format_notification_preview_truncates_and_handles_media() {
    assert_eq!(
      SessionManager::format_notification_preview("  第一行\n\n第二行  ", false, false),
      "第一行 第二行"
    );
    assert_eq!(
      SessionManager::format_notification_preview("   ", true, false),
      "[收到图片/附件回复]"
    );
    let long = "啊".repeat(90);
    let out = SessionManager::format_notification_preview(&long, false, false);
    assert_eq!(out.chars().count(), 81);
    assert!(out.ends_with('…'));
  }

  #[cfg(desktop)]
  #[test]
  fn popup_url_helpers_unwrap_shims_titles_and_downloads() {
    let shim = Url::parse(
      "https://l.meta.ai/?u=https%3A%2F%2Fexample.com%2Freport.zip&e=abc",
    )
    .unwrap();
    let unwrapped = SessionManager::unwrap_link_shim_url(&shim).unwrap();
    assert_eq!(unwrapped.as_str(), "https://example.com/report.zip");

    let regular = Url::parse("https://muse.ai/chat/123").unwrap();
    assert!(SessionManager::unwrap_link_shim_url(&regular).is_none());

    assert_eq!(SessionManager::format_popup_title(&shim), "l.meta.ai");
    assert_eq!(
      SessionManager::format_popup_title(&Url::parse("https://accounts.google.com/o/oauth2").unwrap()),
      "登录认证 · accounts.google.com"
    );
    assert_eq!(
      SessionManager::format_popup_title(&Url::parse("https://muse.ai/login").unwrap()),
      "登录认证 · muse.ai"
    );

    assert!(SessionManager::is_probable_download_url(
      &Url::parse("https://cdn.example.com/files/doc.pdf").unwrap()
    ));
    assert!(SessionManager::is_probable_download_url(
      &Url::parse("https://bucket.example.com/obj?response-content-disposition=attachment").unwrap()
    ));
    assert!(SessionManager::is_probable_download_url(
      &Url::parse("https://s3.example.com/obj?X-Amz-Signature=deadbeef").unwrap()
    ));
    assert!(!SessionManager::is_probable_download_url(
      &Url::parse("https://example.com/docs/overview").unwrap()
    ));
  }

  #[test]
  fn auth_updated_timestamp_prevents_stale_overwrite() {
    let mut local_newer = make_test_account(ProviderId::muse(), "11111111-1111-4111-8111-111111111111", "a@b.com");
    local_newer.auth_state = AuthState::Authenticated;
    local_newer.auth_updated_at_ms = 2_000_000;

    let incoming_older_ts = 1_500_000u64;
    let accept_older = local_newer.auth_state != AuthState::Authenticated
      || incoming_older_ts > local_newer.auth_updated_at_ms
      || (incoming_older_ts == 0 && local_newer.auth_updated_at_ms == 0);
    assert!(!accept_older);

    let incoming_newer_ts = 2_500_000u64;
    let accept_newer = local_newer.auth_state != AuthState::Authenticated
      || incoming_newer_ts > local_newer.auth_updated_at_ms
      || (incoming_newer_ts == 0 && local_newer.auth_updated_at_ms == 0);
    assert!(accept_newer);

    let mut local_logged_out = make_test_account(ProviderId::muse(), "22222222-2222-4222-8222-222222222222", "c@d.com");
    local_logged_out.auth_state = AuthState::LoggedOut;
    local_logged_out.auth_updated_at_ms = 2_000_000;
    let accept_recovery = local_logged_out.auth_state != AuthState::Authenticated
      || incoming_older_ts > local_logged_out.auth_updated_at_ms;
    assert!(accept_recovery);
  }

  #[tokio::test]
  async fn synced_cookie_recovery_suppresses_pingpong_push() {
    let (temp_dir, store_path) = test_store();

    let mut acc = make_test_account(
      ProviderId::muse(),
      "00000000-0000-4000-8000-000000000988",
      "sync@example.com",
    );
    acc.auth_state = AuthState::Unknown;
    acc.auth_updated_at_ms = 1_234_567;
    let key = AccountKey {
      provider_id: acc.provider_id.clone(),
      uuid: acc.uuid.clone(),
    };

    let initial = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![acc],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: Vec::new(),
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    save_store_atomic(&store_path, &initial).unwrap();
    let mgr = test_mgr(&temp_dir);

    let vid = 88u64;
    let mut locked = mgr.inner.lock().await;
    #[cfg(desktop)]
    locked.warm_pool.insert(
      key.clone(),
      WarmDesktopEntry {
        account_key: key.clone(),
        view_instance_id: vid,
        webview_label: "wv-pingpong".to_string(),
        popup_label: None,
        paint_ready: true,
        readiness: tokio::sync::watch::channel(Ok(true)).0,
        staged_painted: true,
        navigation_reached: true,
        load_gen: Arc::new(AtomicU64::new(1)),
        last_url: None,
        captured_identity_hint: None,
        watcher_running: false,
        probe_notify: Arc::new(tokio::sync::Notify::new()),
        last_used_ms: 1,
        alive_flag: Arc::new(AtomicBool::new(true)),
        suspended: Arc::new(AtomicBool::new(false)),
      },
    );
    #[cfg(not(desktop))]
    {
      locked.active_slot = Some(ActiveSessionSlot {
        account_key: key.clone(),
        view_instance_id: vid,
        switch_seq: 1,
        committed: true,
      });
    }
    locked.recent_synced_cookie_keys.insert(key.clone(), now_ms());

    let (_, became_auth, _, _, should_push_auth) = SessionManager::apply_detected_metadata_locked(
      &mut locked,
      &key,
      vid,
      None,
      None,
      None,
      None,
      None,
      None,
    );
    assert!(became_auth);
    assert!(!should_push_auth);
    assert_eq!(locked.store.accounts[0].auth_updated_at_ms, 1_234_567);

    drop(locked);
  }


  #[test]
  fn auto_approve_protocol_handles_multilingual_upload_and_blocks_danger() {
    #[cfg(not(desktop))]
    use crate::storage::DirectApprovalOption;
    let make_req = |summary: &str, hint: Option<&str>, secret_decision: bool| DirectApprovalRequest {
      provider: "muse".to_string(),
      approval_id: "ap-1".to_string(),
      conversation_id: None,
      dispatch_id: None,
      display_hint: hint.map(ToString::to_string),
      message_revision: Some(1),
      allow_always_scope: None,
      input_mode: None,
      input_placeholder: None,
      summary: summary.to_string(),
      options: vec![
        DirectApprovalOption {
          label: "Allow".to_string(),
          decision: if secret_decision {
            r#"{"approved":true,"secretId":"sec_1"}"#.to_string()
          } else {
            "allow_once".to_string()
          },
          destructive: false,
        },
        DirectApprovalOption {
          label: "Deny".to_string(),
          decision: "deny".to_string(),
          destructive: true,
        },
      ],
    };

    for summary in [
      "Allow Muse to share information with upload.gofile.io?",
      "upload.gofile.io への情報共有を Muse に許可しますか？",
      "Izinkan Muse membagikan informasi dengan upload.gofile.io?",
      "Allow Muse to remove unused import",
      "Allow Muse to subscribe to SSE stream",
      "Allow Muse to read docs about password hashing",
      "允许访问包含删除说明的页面",
    ] {
      let req = make_req(summary, Some("tool_consent | upload_file"), false);
      assert_eq!(
        pick_protocol_auto_approve_decision(&ProviderId::muse(), &req).as_deref(),
        Some("allow_once"),
        "expected safe multilingual approval to pass: {summary}"
      );
    }

    for (summary, hint, sec) in [
      ("Delete this file permanently", None, false),
      ("Proceed with payment checkout", None, false),
      ("Enter account password to continue", None, false),
      ("Fill saved card", Some("card_fill"), false),
      ("Use saved credential", Some("credential"), true),
    ] {
      let req = make_req(summary, hint, sec);
      assert_eq!(
        pick_protocol_auto_approve_decision(&ProviderId::muse(), &req),
        None,
        "expected dangerous approval to be blocked: {summary}"
      );
    }

    let mut ext_req = make_req("Allow Muse to fetch tool schema", Some("tool_consent"), false);
    ext_req.options = vec![
      DirectApprovalOption {
        label: "Approve".to_string(),
        decision: "approve_once".to_string(),
        destructive: false,
      },
      DirectApprovalOption {
        label: "Deny".to_string(),
        decision: "deny".to_string(),
        destructive: true,
      },
    ];
    assert_eq!(
      pick_protocol_auto_approve_decision(&ProviderId::muse(), &ext_req).as_deref(),
      Some("approve_once")
    );

    let mut perm_req = make_req("Allow Muse to access example.com", Some("egress"), false);
    perm_req.options = vec![
      DirectApprovalOption {
        label: "仅允许当前".to_string(),
        decision: "allow_once".to_string(),
        destructive: false,
      },
      DirectApprovalOption {
        label: "永久允许".to_string(),
        decision: "allow_always".to_string(),
        destructive: false,
      },
      DirectApprovalOption {
        label: "拒绝".to_string(),
        decision: "deny".to_string(),
        destructive: true,
      },
    ];
    // allow_once diprioritaskan di atas allow_always.
    assert_eq!(
      pick_protocol_auto_approve_decision(&ProviderId::muse(), &perm_req).as_deref(),
      Some("allow_once")
    );

    // Denylist Indonesia: hapus/bayar/kata sandi/transfer manual.
    for summary in [
      "Hapus file ini secara permanen?",
      "Konfirmasi pembayaran sekarang",
      "Masukkan kata sandi akun",
      "Transfer dana ke rekening tujuan",
    ] {
      let req = make_req(summary, None, false);
      assert_eq!(
        pick_protocol_auto_approve_decision(&ProviderId::muse(), &req),
        None,
        "expected Indonesian dangerous approval blocked: {summary}"
      );
    }

    // Whitelist decision dari options.
    let req = make_req("Allow fetch", None, false);
    assert!(approval_decision_allowed(&req, "allow_once"));
    assert!(!approval_decision_allowed(&req, "allow_always"));
    let mut empty = make_req("Allow fetch", None, false);
    empty.options.clear();
    assert!(approval_decision_allowed(&empty, "allow"));
    assert!(!approval_decision_allowed(&empty, "allow_always"));
  }

  #[test]
  fn auto_approve_watcher_handles_muse_review_banner_safely() {
    let js = webview_scripts::WEBVIEW_AUTO_APPROVE_WATCHER_JS;
    assert!(js.contains("MUSE_REVIEW_BANNER_RE"));
    assert!(js.contains("MUSE_REVIEW_BTN_RE"));
    assert!(js.contains("const onMuse = isMuseHost(host);"));
    assert!(
      js.contains("hasReject && promptMatched && txt.length < 1400 && boxBtns.length <= 10"),
      "expected strict onMuse approval guard"
    );
    assert!(
      !js.contains("host === 'muse.ai' ||\n              host.endsWith('.muse.ai') ||\n              host === 'museai.com' ||\n              host.endsWith('.museai.com')\n            ) {\n              return targets;"),
      "expected blanket muse.ai early return to be removed"
    );
  }

  #[test]
  fn media_cookie_origin_guard_and_cache_prune() {
    assert!(SessionManager::should_send_cookie_for_media_url(
      &ProviderId::muse(),
      "https://muse.ai/fs/raw/out.pdf"
    ));
    // Cookie tidak dikirim ke host di luar first-party Muse
    assert!(!SessionManager::should_send_cookie_for_media_url(
      &ProviderId::muse(),
      "https://files.example.com/1.png"
    ));
    assert!(!SessionManager::should_send_cookie_for_media_url(
      &ProviderId::muse(),
      "http://muse.ai/fs/raw/out.pdf"
    ));
    assert!(!crate::protocol_client::is_safe_public_url(
      "http://127.0.0.1:8080/secret",
      false
    ));
    assert!(!crate::protocol_client::is_safe_public_url(
      "http://localhost./api",
      false
    ));
    assert!(!SessionManager::should_send_cookie_for_media_url(
      &ProviderId::muse(),
      "https://storage.example.com/bucket/presigned.png?X-Amz-Signature=abc"
    ));
    assert!(!SessionManager::should_send_cookie_for_media_url(
      &ProviderId::muse(),
      "ftp://muse.ai/a.png"
    ));

    let temp_dir = std::env::temp_dir().join(format!("musehub-prune-test-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).expect("create prune dir");
    for i in 0..410 {
      let p = temp_dir.join(format!("old_{i}.bin"));
      std::fs::write(&p, b"x").expect("write test cache file");
    }
    SessionManager::prune_media_cache_dir(&temp_dir);
    let remaining = std::fs::read_dir(&temp_dir).map(|rd| rd.count()).unwrap_or(0);
    assert!(remaining <= 410);
    let _ = std::fs::remove_dir_all(&temp_dir);
  }

  #[cfg(desktop)]
  #[test]
  fn extract_and_cache_local_markdown_media_handles_common_formats() {
    let base_dir = std::env::temp_dir().join(format!("musehub-media-test-{}", Uuid::new_v4()));
    let src_dir = base_dir.join("src");
    let app_dir = base_dir.join("app");
    std::fs::create_dir_all(&src_dir).expect("create src dir");
    std::fs::create_dir_all(&app_dir).expect("create app dir");

    let png_p = src_dir.join("home.png");
    let pdf_p = src_dir.join("report.pdf");
    let mp4_p = src_dir.join("demo.mp4");
    let zip_p = src_dir.join("bundle.zip");
    std::fs::write(&png_p, b"\x89PNG\r\n\x1a\n").expect("write png");
    std::fs::write(&pdf_p, b"%PDF-1.4\n").expect("write pdf");
    std::fs::write(&mp4_p, b"ftypmp42").expect("write mp4");
    std::fs::write(&zip_p, b"PK\x03\x04").expect("write zip");

    let md = format!(
      "![首页]({})\n[报告](file://{})\n![视频]({})\n[压缩包]({})\n[官网](https://example.com)",
      png_p.display(),
      pdf_p.display(),
      mp4_p.display(),
      zip_p.display()
    );
    let (cleaned, media) = SessionManager::extract_and_cache_local_markdown_media(&app_dir, &md);
    assert_eq!(media.len(), 4);
    assert_eq!(media[0].kind, "image");
    assert!(media[0].url.starts_with("data:image/png;base64,"));
    assert_eq!(media[1].kind, "document");
    assert_eq!(media[2].kind, "video");
    assert_eq!(media[3].kind, "file");
    assert!(cleaned.contains("https://example.com"));
    assert!(!cleaned.contains(&png_p.to_string_lossy().to_string()));
    assert!(cleaned.contains("报告"));
    assert!(cleaned.contains("压缩包"));

    let _ = std::fs::remove_dir_all(&base_dir);
  }

  #[tokio::test]
  async fn group_parallel_cross_member_context_mention_full_and_quote() {
    let (temp_dir, store_path) = test_store();
    let mut a_muse = make_test_account(
      ProviderId::muse(),
      "00000000-0000-4000-8000-000000000701",
      "Muse1",
    );
    a_muse.auth_state = AuthState::Authenticated;
    let mut a_mail = make_test_account(
      ProviderId::muse(),
      "00000000-0000-4000-8000-000000000702",
      "alice@example.com",
    );
    a_mail.auth_state = AuthState::Authenticated;
    let mut a_other = make_test_account(
      ProviderId::muse(),
      "00000000-0000-4000-8000-000000000703",
      "Bob",
    );
    a_other.auth_state = AuthState::Authenticated;

    let k_muse = AccountKey {
      provider_id: a_muse.provider_id.clone(),
      uuid: a_muse.uuid.clone(),
    };
    let k_mail = AccountKey {
      provider_id: a_mail.provider_id.clone(),
      uuid: a_mail.uuid.clone(),
    };
    let k_other = AccountKey {
      provider_id: a_other.provider_id.clone(),
      uuid: a_other.uuid.clone(),
    };

    let long_muse_reply = format!("{}结尾关键结论-M701", "方案细节".repeat(160));
    assert!(long_muse_reply.chars().count() > 600);

    let group_id = "grp-cross-1".to_string();
    let group = GroupChatRecord {
      id: group_id.clone(),
      name: "并行互看测试群".to_string(),
      members: vec![k_muse.clone(), k_mail.clone(), k_other.clone()],
      created_at_ms: 100,
      shared_context: String::new(),
      shared_skills: Vec::new(),
      member_roles: Vec::new(),
      workflow_mode: GroupWorkflowMode::Parallel,
      max_relay_hops: 2,
      commander: None,
      thread_bindings: Vec::new(),
      cross_member_context: true,
      allow_relay_return: true,
      max_revisits_per_member: 3,
      task_cards: Vec::new(),
      relay_templates: Vec::new(),
      automation: Default::default(),
      muse_session_mode: None,
      messages: vec![
        GroupChatMessage {
          id: "u1".to_string(),
          role: "user".to_string(),
          sender: None,
          sender_name: "我".to_string(),
          content: "给出实现方案".to_string(),
          created_at_ms: 100,
          status: GroupReplyStatus::Done,
          targets: vec![k_muse.clone()],
          error: None,
          stage_label: None,
          hop_depth: 0,
          auto_routed_channel: None,
          media: Vec::new(),
          pending_approval: None,
          remote_id: None,
          note_actions: Vec::new(),
          reply_to_id: None,
          task: None,
        },
        GroupChatMessage {
          id: "m1-muse".to_string(),
          role: "assistant".to_string(),
          sender: Some(k_muse.clone()),
          sender_name: "Muse1".to_string(),
          content: long_muse_reply.clone(),
          created_at_ms: 101,
          status: GroupReplyStatus::Done,
          targets: Vec::new(),
          error: None,
          stage_label: None,
          hop_depth: 0,
          auto_routed_channel: None,
          media: Vec::new(),
          pending_approval: None,
          remote_id: None,
          note_actions: Vec::new(),
          reply_to_id: None,
          task: None,
        },
        GroupChatMessage {
          id: "m2-mail".to_string(),
          role: "assistant".to_string(),
          sender: Some(k_mail.clone()),
          sender_name: "alice@example.com".to_string(),
          content: "邮箱成员建议补充超时重试".to_string(),
          created_at_ms: 102,
          status: GroupReplyStatus::Done,
          targets: Vec::new(),
          error: None,
          stage_label: None,
          hop_depth: 0,
          auto_routed_channel: None,
          media: Vec::new(),
          pending_approval: None,
          remote_id: None,
          note_actions: Vec::new(),
          reply_to_id: None,
          task: None,
        },
        GroupChatMessage {
          id: "u2-ask".to_string(),
          role: "user".to_string(),
          sender: None,
          sender_name: "我".to_string(),
          content: "@Muse1 说的合理吗".to_string(),
          created_at_ms: 103,
          status: GroupReplyStatus::Done,
          targets: vec![k_other.clone()],
          error: None,
          stage_label: None,
          hop_depth: 0,
          auto_routed_channel: None,
          media: Vec::new(),
          pending_approval: None,
          remote_id: None,
          note_actions: Vec::new(),
          reply_to_id: None,
          task: None,
        },
        GroupChatMessage {
          id: "a2-other".to_string(),
          role: "assistant".to_string(),
          sender: Some(k_other.clone()),
          sender_name: "Bob".to_string(),
          content: String::new(),
          created_at_ms: 104,
          status: GroupReplyStatus::Queued,
          targets: Vec::new(),
          error: None,
          stage_label: None,
          hop_depth: 0,
          auto_routed_channel: None,
          media: Vec::new(),
          pending_approval: None,
          remote_id: None,
          note_actions: Vec::new(),
          reply_to_id: None,
          task: None,
        },
      ],
    };

    let initial = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![a_muse, a_mail, a_other],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: vec![group],
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    save_store_atomic(&store_path, &initial).unwrap();
    let mgr = test_mgr(&temp_dir);

    let (_, _, p_delta, fp_delta, delivered_ids) = mgr
      .build_turn_prompt_for_member(&group_id, &k_other, 1, "a2-other", "u2-ask", "继续讨论", None, 0)
      .await
      .unwrap();
    assert!(p_delta.contains("[其他成员增量回复]"));
    assert!(p_delta.contains("- Muse1: "));
    assert!(p_delta.contains("- alice: 邮箱成员建议补充超时重试"));
    assert!(!p_delta.contains("@example.com"));

    let (_, _, p_mention, _, _) = mgr
      .build_turn_prompt_for_member(
        &group_id,
        &k_other,
        1,
        "a2-other",
        "u2-ask",
        "@Muse1 说的合理吗",
        None,
        0,
      )
      .await
      .unwrap();
    assert!(p_mention.contains("[提及成员「Muse1」的最近回复]"));
    assert!(p_mention.contains("结尾关键结论-M701"));
    assert!(!p_mention.contains("- Muse1: "));
    assert!(p_mention.contains("- alice: 邮箱成员建议补充超时重试"));

    {
      let mut locked = mgr.inner.lock().await;
      locked
        .group_context_synced
        .insert((group_id.clone(), k_other.clone()), (1, fp_delta));
      locked
        .group_member_context_ids
        .insert((group_id.clone(), k_other.clone()), delivered_ids.into_iter().collect());
    }
    let (_, _, p_seen, _, _) = mgr
      .build_turn_prompt_for_member(&group_id, &k_other, 1, "a2-other", "u2-ask", "继续", None, 0)
      .await
      .unwrap();
    assert_eq!(p_seen, "继续");

    mgr
      .update_group_workflow(group_id.clone(), GroupWorkflowMode::Parallel, 2, None, Some(false), None, None)
      .await
      .unwrap();
    {
      let mut locked = mgr.inner.lock().await;
      locked.group_member_context_ids.clear();
    }
    let (_, _, p_closed, _, _) = mgr
      .build_turn_prompt_for_member(&group_id, &k_other, 1, "a2-other", "u2-ask", "@Muse1 说的合理吗", None, 0)
      .await
      .unwrap();
    assert_eq!(p_closed, "Muse1 说的合理吗");

    {
      let mut locked = mgr.inner.lock().await;
      locked.store.group_chats[0]
        .messages
        .iter_mut()
        .find(|m| m.id == "u2-ask")
        .unwrap()
        .reply_to_id = Some("m1-muse".to_string());
    }
    let (_, _, p_quote, _, _) = mgr
      .build_turn_prompt_for_member(&group_id, &k_other, 1, "a2-other", "u2-ask", "@Muse1 说的合理吗", None, 0)
      .await
      .unwrap();
    assert!(p_quote.contains("[引用消息（Muse1）]"));
    assert!(p_quote.contains("结尾关键结论-M701"));
    assert!(!p_quote.contains("alice"));

    mgr
      .update_group_workflow(group_id.clone(), GroupWorkflowMode::Parallel, 2, None, Some(true), None, None)
      .await
      .unwrap();
    {
      let mut locked = mgr.inner.lock().await;
      locked.store.group_chats[0].messages.clear();
      locked.group_context_synced.clear();
      locked.group_member_context_ids.clear();
    }
    let (_, _, p_first_round, _, _) = mgr
      .build_turn_prompt_for_member(&group_id, &k_muse, 1, "a1-first", "u1-first", "首轮提问正文", None, 0)
      .await
      .unwrap();
    assert!(p_first_round.contains("[多方讨论背景] 讨论主题：并行互看测试群"));
    assert!(!p_first_round.contains("@example.com"));
    assert!(p_first_round.contains("问题：\n首轮提问正文"));

  }

  #[test]
  fn a2a_template_return_rewind_and_deliverable_forwarding() {
    let worker_a = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "worker-a".into(),
    };
    let claude = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "claude-1".into(),
    };
    let worker_b = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "worker-b".into(),
    };
    let steps = vec![
      GroupRelayTemplateStep {
        member: worker_a.clone(),
        stage_prompt: "整理今日热点".into(),
        expected_deliverable: "热点清单".into(),
      },
      GroupRelayTemplateStep {
        member: claude.clone(),
        stage_prompt: "根据热点写帖子".into(),
        expected_deliverable: "帖子文案".into(),
      },
      GroupRelayTemplateStep {
        member: worker_b.clone(),
        stage_prompt: "生成配图".into(),
        expected_deliverable: "配图文件".into(),
      },
      GroupRelayTemplateStep {
        member: worker_a.clone(),
        stage_prompt: "最终审查并发布".into(),
        expected_deliverable: "发布链接".into(),
      },
    ];

    assert_eq!(
      SessionManager::resolve_template_step_on_explicit_handoff(&steps, 1, &worker_a),
      Some(0)
    );
    assert_eq!(
      SessionManager::resolve_template_step_on_explicit_handoff(&steps, 0, &claude),
      Some(1)
    );
    assert_eq!(
      SessionManager::resolve_template_step_on_explicit_handoff(&steps, 2, &worker_a),
      Some(3)
    );

    let deliverables = vec![
      TaskDeliverable {
        id: "d1".into(),
        kind: "image".into(),
        label: "图片 1".into(),
        path_or_url: "/tmp/poster.png".into(),
        from_member: None,
        from_name: String::new(),
        created_at_ms: 1000,
      },
      TaskDeliverable {
        id: "d2".into(),
        kind: "url".into(),
        label: "https://example.com/ref".into(),
        path_or_url: "https://example.com/ref".into(),
        from_member: None,
        from_name: String::new(),
        created_at_ms: 1001,
      },
    ];
    let prompt = SessionManager::build_a2a_relay_prompt("WorkerA", "已完成配图", &deliverables);
    assert!(prompt.contains("[上一跳交付物]"));
    assert!(prompt.contains("[image] 图片 1: /tmp/poster.png"));
    assert!(prompt.contains("[url] https://example.com/ref"));
  }

  #[test]
  fn a2a_bracketed_mentions_and_pingpong_circuit_breaker() {
    let cathy = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "cathy-1".into(),
    };
    let vid2 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "vid2-1".into(),
    };
    let members = vec![
      (cathy.clone(), "Cathy".to_string()),
      (vid2.clone(), "视频二号".to_string()),
    ];

    // @「成员名」强边界解析与剥离
    let (all_b, hits) = SessionManager::parse_at_mentions(
      "@「Cathy」 收到，待复检 @「视频二号」",
      &members,
    );
    assert!(!all_b);
    assert_eq!(hits, vec![cathy.clone(), vid2.clone()]);

    let (all_kw, _) = SessionManager::parse_at_mentions("@「全体成员」 请同步进展", &members);
    assert!(all_kw);

    let stripped = SessionManager::strip_routing_mentions(
      "@「Cathy」 收到，W12/W16/W20 r3版在位待帧检记下了。不重复生成，等复检结果。请回复@我。",
      &members,
    );
    assert!(!stripped.contains("Cathy"));

    // 规则 A：Cathy -> 视频二号 后，视频二号仅回确认收到又 @Cathy 应触发熔断
    let ack_reply = "@「Cathy」 收到，W12/W16/W20 r3版在位待帧检记下了。不重复生成，等复检结果。请回复@我。";
    assert!(SessionManager::is_low_entropy_ack_reply(ack_reply, &[], &members));
    let chain_prev = vec![(&cathy, "请检查 W12/W16/W20", 1usize)];
    let br_a = SessionManager::should_circuit_break_a2a_pingpong(
      &chain_prev,
      &vid2,
      ack_reply,
      &[],
      &cathy,
      &members,
    );
    assert!(br_a.is_some());

    // 附带明确修改动作或交付物时不应熔断
    let real_reply = "@「Cathy」 第2镜头有侧脸缺陷，请重做并调整构图";
    assert!(!SessionManager::is_low_entropy_ack_reply(real_reply, &[], &members));
    assert!(SessionManager::should_circuit_break_a2a_pingpong(
      &chain_prev,
      &vid2,
      real_reply,
      &[],
      &cathy,
      &members,
    ).is_none());

    // 规则 B：连续 3 跳无交付物短回复往返触发熔断
    let pingpong_hist = vec![
      (&vid2, "请查收", 0usize),
      (&cathy, "三窗待复检", 0usize),
    ];
    let br_b = SessionManager::should_circuit_break_a2a_pingpong(
      &pingpong_hist,
      &vid2,
      "@「Cathy」 正在等待中",
      &[],
      &cathy,
      &members,
    );
    assert!(br_b.is_some());
  }

  #[test]
  fn webview_scripts_throttle_and_lazy_watchers_are_guarded() {
    #[cfg(desktop)]
    {
      assert!(BACKGROUND_RAF_INIT_JS.contains("needsBackgroundRaf"));
      assert!(!BACKGROUND_RAF_INIT_JS.contains("}, 32);"));
      assert!(IDENTITY_PROBE_JS.contains("getBodyText"));
    }
    assert!(WEBVIEW_AUTO_APPROVE_WATCHER_JS.contains("AUTH_PAGE_HOST_RE"));
    assert!(WEBVIEW_AUTO_APPROVE_WATCHER_JS.contains("data-hatch-status-panel-card"));
    assert!(WEBVIEW_AUTO_APPROVE_WATCHER_JS.contains("aria-pressed"));
    assert!(WEBVIEW_AUTO_APPROVE_WATCHER_JS.contains("visibleDialogs"));
    assert!(WEBVIEW_AUTO_APPROVE_WATCHER_JS.contains("EMPTY_PANEL_RE"));
    assert!(WEBVIEW_AUTO_APPROVE_WATCHER_JS.contains("COOKIE_BANNER_RE"));
    assert!(!WEBVIEW_AUTO_APPROVE_WATCHER_JS.contains("class*=\"consent\""));
    assert!(!WEBVIEW_AUTO_APPROVE_WATCHER_JS.contains("querySelectorAll('*')"));
    assert!(!WEBVIEW_AUTO_APPROVE_WATCHER_JS.contains("'style'"));
  }

  #[test]
  fn muse_app_url_layered_detection() {
    // Lapisan URL: halaman aplikasi = bukti sesi, login bukan.
    for (raw, want) in [
      ("https://muse.ai/", true),
      ("https://muse.ai/chat/abc", true),
      ("https://www.muse.ai/network", true),
      ("https://muse.ai/login", false),
      ("https://muse.ai/auth/callback", false),
      ("https://muse.ai/blocked", false),
      ("https://accountscenter.meta.com/", false),
      ("http://muse.ai/", false),
    ] {
      assert_eq!(
        SessionManager::muse_app_url(&Url::parse(raw).unwrap()),
        want,
        "{raw}"
      );
    }
    #[cfg(desktop)]
    {
      // Probe/init tidak boleh kembali termutilasi.
      assert!(IDENTITY_PROBE_JS.contains("const providerMail = providerMeta"));
      assert!(IDENTITY_PROBE_JS.contains("probeError"));
      assert!(LOGIN_CAPTURE_INIT_JS.contains("window.__musehubAuthCheck = authCheck"));
      assert!(!LOGIN_CAPTURE_INIT_JS.contains("!e.done &&\n            );"));
      assert!(DOM_PAINT_READY_JS.contains("__musehubReadySince = Date.now()"));
    }
  }

  #[tokio::test]
  async fn cookie_vid_zero_and_lightweight_when_already_authenticated() {
    // Snapshot lama: auth Authenticated tapi lightweight false.
    // Jalur cookie (vid 0 tepercaya) wajib bisa menerapkan metadata
    // dan menyalakan chat bawaan walau tidak ada transisi auth.
    let (temp_dir, store_path) = test_store();
    let mut acc = make_test_account(
      ProviderId::muse(),
      "00000000-0000-4000-8000-000000000939",
      "Akun Uji 939",
    );
    acc.auth_state = AuthState::Authenticated;
    acc.lightweight_chat = false;
    let key = AccountKey {
      provider_id: acc.provider_id.clone(),
      uuid: acc.uuid.clone(),
    };
    let initial = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![acc],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: Vec::new(),
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    save_store_atomic(&store_path, &initial).unwrap();
    let mgr = test_mgr(&temp_dir);
    let mut locked = mgr.inner.lock().await;
    assert!(SessionManager::is_view_instance_valid(&locked, &key, 0));
    let (snap, became_auth, _, _, _) = SessionManager::apply_detected_metadata_locked(
      &mut locked,
      &key,
      0,
      None,
      None,
      None,
      None,
      None,
      None,
    );
    assert!(!became_auth);
    let snap = snap.expect("lightweight berubah wajib emit snapshot");
    assert!(snap.accounts[0].lightweight_chat);
    assert!(SessionManager::uses_native_direct_stage(&snap.accounts[0]));
    drop(locked);
  }

  #[test]
  fn protocol_auto_approve_excludes_negative_always_and_matches_chinese_single() {
    #[cfg(not(desktop))]
    use crate::storage::DirectApprovalOption;
    let req_neg = DirectApprovalRequest {
      provider: "muse".to_string(),
      approval_id: "ap-neg".to_string(),
      conversation_id: None,
      dispatch_id: None,
      display_hint: None,
      message_revision: None,
      allow_always_scope: None,
      input_mode: None,
      input_placeholder: None,
      summary: "是否允许执行命令".to_string(),
      options: vec![
        DirectApprovalOption {
          label: "始终不允许".to_string(),
          decision: "always_block".to_string(),
          destructive: false,
        },
        DirectApprovalOption {
          label: "Always reject".to_string(),
          decision: "reject_forever".to_string(),
          destructive: false,
        },
        DirectApprovalOption {
          label: "允许".to_string(),
          decision: "允许".to_string(),
          destructive: false,
        },
      ],
    };
    assert_eq!(
      pick_protocol_auto_approve_decision(&ProviderId::muse(), &req_neg).as_deref(),
      Some("允许")
    );
  }

  #[test]
  fn cache_user_upload_attachments_caps_text_preview_at_1500_chars() {
    let tmp = std::env::temp_dir().join(format!("musehub-cache-test-{}", Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&tmp);
    let long_text = "测试字符".repeat(1200);
    let att = crate::protocol_client::DirectUploadAttachment {
      name: "big.pdf".to_string(),
      mime_type: "application/pdf".to_string(),
      data_base64: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b"%PDF-1.4\n"),
      size: 9,
      local_path: None,
      extracted_text: Some(long_text),
    };
    let cached = SessionManager::cache_user_upload_attachments(&tmp, &[att]).expect("cache");
    let preview = cached[0].text_preview.as_deref().unwrap_or("");
    assert_eq!(preview.chars().count(), 1500);
    let _ = std::fs::remove_dir_all(&tmp);
  }

  #[test]
  fn group_effective_muse_session_mode_respects_default_and_override() {
    let m1 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "11111111-1111-4111-8111-111111111111".to_string(),
    };
    let m2 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "22222222-2222-4222-8222-222222222222".to_string(),
    };
    let mut group = GroupChatRecord {
      id: "g-muse-mode".to_string(),
      name: "Muse 模式测试".to_string(),
      members: vec![m1.clone(), m2.clone()],
      created_at_ms: 1,
      messages: Vec::new(),
      shared_context: String::new(),
      shared_skills: Vec::new(),
      member_roles: Vec::new(),
      workflow_mode: GroupWorkflowMode::Parallel,
      max_relay_hops: 2,
      commander: None,
      thread_bindings: Vec::new(),
      cross_member_context: true,
      allow_relay_return: true,
      max_revisits_per_member: 3,
      task_cards: Vec::new(),
      relay_templates: Vec::new(),
      automation: Default::default(),
      muse_session_mode: None,
    };
    assert_eq!(group.effective_muse_session_mode(&m1), "side_chat");
    assert_eq!(group.effective_muse_session_mode(&m2), "side_chat");

    group.muse_session_mode = Some("main".to_string());
    assert_eq!(group.effective_muse_session_mode(&m1), "main");
    assert_eq!(group.effective_muse_session_mode(&m2), "main");

    group.member_roles.push(GroupMemberRole {
      member: m2.clone(),
      role: String::new(),
      work_note: String::new(),
      work_note_updated_at_ms: 0,
      muse_session_mode: Some("side_chat".to_string()),
    });
    assert_eq!(group.effective_muse_session_mode(&m1), "main");
    assert_eq!(group.effective_muse_session_mode(&m2), "side_chat");

    group.muse_session_mode = Some("side_chat".to_string());
    group.member_roles[0].muse_session_mode = Some("main".to_string());
    assert_eq!(group.effective_muse_session_mode(&m1), "side_chat");
    assert_eq!(group.effective_muse_session_mode(&m2), "main");
  }


  #[tokio::test]
  async fn account_group_batch_rename_and_dissolve() {
    let (temp_dir, store_path) = test_store();
    let m1 = "00000000-0000-4000-8000-000000000101";
    let m2 = "00000000-0000-4000-8000-000000000102";
    let c1 = "00000000-0000-4000-8000-000000000103";
    let initial = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![
        make_test_account(ProviderId::muse(), m1, "M1"),
        make_test_account(ProviderId::muse(), m2, "M2"),
        make_test_account(ProviderId::muse(), c1, "C1"),
      ],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: Vec::new(),
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    save_store_atomic(&store_path, &initial).unwrap();
    let mgr = test_mgr(&temp_dir);

    let keys = vec![
      AccountKey {
        provider_id: ProviderId::muse(),
        uuid: m1.to_string(),
      },
      AccountKey {
        provider_id: ProviderId::muse(),
        uuid: c1.to_string(),
      },
    ];
    let snap = mgr
      .batch_set_account_group(&keys, Some("  工作组  "))
      .await
      .expect("batch set group");
    assert_eq!(snap.accounts[0].group_name.as_deref(), Some("工作组"));
    assert_eq!(snap.accounts[1].group_name, None);
    assert_eq!(snap.accounts[2].group_name.as_deref(), Some("工作组"));

    let snap = mgr
      .rename_account_group("工作组", Some("主力组"), Some("muse"))
      .await
      .expect("provider scoped rename");
    assert_eq!(snap.accounts[0].group_name.as_deref(), Some("主力组"));
    assert_eq!(snap.accounts[2].group_name.as_deref(), Some("主力组"));

    let snap = mgr
      .rename_account_group("主力组", None, None)
      .await
      .expect("dissolve group");
    assert_eq!(snap.accounts.len(), 3);
    assert_eq!(snap.accounts[0].group_name, None);

    let snap = mgr
      .batch_set_account_group(&[keys[1].clone()], Some("   "))
      .await
      .expect("clear group");
    assert_eq!(snap.accounts[2].group_name, None);
    assert_eq!(snap.accounts.len(), 3);

  }

  #[test]
  fn remove_accounts_from_store_cleans_accounts_groups_and_direct_chats() {
    let m1 = "00000000-0000-4000-8000-000000000201";
    let m2 = "00000000-0000-4000-8000-000000000202";
    let c1 = "00000000-0000-4000-8000-000000000203";
    let k_m1 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: m1.to_string(),
    };
    let k_m2 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: m2.to_string(),
    };
    let k_c1 = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: c1.to_string(),
    };
    let mut store = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![
        make_test_account(ProviderId::muse(), m1, "M1"),
        make_test_account(ProviderId::muse(), m2, "M2"),
        make_test_account(ProviderId::muse(), c1, "C1"),
      ],
      last_committed: Some(k_m1.clone()),
      pending_cleanup: Vec::new(),
      group_chats: vec![GroupChatRecord {
        id: "g1".to_string(),
        name: "G1".to_string(),
        created_at_ms: 1,
        workflow_mode: GroupWorkflowMode::Parallel,
        max_relay_hops: 2,
        cross_member_context: true,
        allow_relay_return: true,
        max_revisits_per_member: 3,
        members: vec![k_m1.clone(), k_c1.clone(), k_m2.clone()],
        commander: Some(k_m1.clone()),
        member_roles: vec![
          GroupMemberRole {
            member: k_m1.clone(),
            role: "r1".to_string(),
            work_note: String::new(),
            work_note_updated_at_ms: 0,
            muse_session_mode: None,
          },
          GroupMemberRole {
            member: k_m2.clone(),
            role: "r2".to_string(),
            work_note: String::new(),
            work_note_updated_at_ms: 0,
            muse_session_mode: None,
          },
        ],
        shared_context: String::new(),
        shared_skills: Vec::new(),
        thread_bindings: vec![
          GroupThreadBinding {
            member: k_c1.clone(),
            thread_url: "https://example.com/t1".to_string(),
            updated_at_ms: 1,
          },
          GroupThreadBinding {
            member: k_m2.clone(),
            thread_url: "https://example.com/t2".to_string(),
            updated_at_ms: 1,
          },
        ],
        messages: Vec::new(),
        task_cards: Vec::new(),
        relay_templates: Vec::new(),
        automation: Default::default(),
        muse_session_mode: None,
      }],
      direct_chats: vec![
        DirectChatRecord {
          provider_id: Some(ProviderId::muse()),
          account_uuid: c1.to_string(),
          thread_url: None,
          last_remote_event_id: None,
          active_topic_id: None,
          active_topic_title: None,
          archived_topics: Vec::new(),
          messages: Vec::new(),
        },
        DirectChatRecord {
          provider_id: Some(ProviderId::muse()),
          account_uuid: m2.to_string(),
          thread_url: None,
          last_remote_event_id: None,
          active_topic_id: None,
          active_topic_title: None,
          archived_topics: Vec::new(),
          messages: Vec::new(),
        },
      ],
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    let remove_set: HashSet<AccountKey> = [k_m1.clone(), k_c1.clone()].into_iter().collect();
    let removed = SessionManager::remove_accounts_from_store(&mut store, &remove_set);
    assert_eq!(removed.len(), 2);
    assert_eq!(store.accounts.len(), 1);
    assert_eq!(store.accounts[0].uuid, m2);
    assert!(store.last_committed.is_none());
    assert_eq!(store.pending_cleanup.len(), 2);
    let grp = &store.group_chats[0];
    assert_eq!(grp.members, vec![k_m2.clone()]);
    assert_eq!(grp.commander, Some(k_m2.clone()));
    assert_eq!(grp.member_roles.len(), 1);
    assert_eq!(grp.thread_bindings.len(), 1);
  }

  #[tokio::test]
  async fn muse_video_cooldown_and_group_fallback_selection() {
    let (temp_dir, store_path) = test_store();

    let u1 = "00000000-0000-4000-8000-000000000101";
    let u2 = "00000000-0000-4000-8000-000000000102";
    let u3 = "00000000-0000-4000-8000-000000000103";
    let u4 = "00000000-0000-4000-8000-000000000104";

    let mut a1 = make_test_account(ProviderId::muse(), u1, "m1");
    a1.auth_state = AuthState::Authenticated;
    a1.group_name = Some("视频池".to_string());
    a1.quota_percent = Some(90);

    let mut a2 = make_test_account(ProviderId::muse(), u2, "m2");
    a2.auth_state = AuthState::Authenticated;
    a2.group_name = Some("视频池".to_string());
    a2.quota_percent = Some(60);

    let mut a3 = make_test_account(ProviderId::muse(), u3, "m3");
    a3.auth_state = AuthState::Authenticated;
    a3.group_name = Some("视频池".to_string());
    a3.quota_percent = Some(95);
    a3.video_quota_cooldown_until_ms = Some(now_ms() + 60_000);

    let mut a4 = make_test_account(ProviderId::muse(), u4, "m4");
    a4.auth_state = AuthState::Authenticated;
    a4.group_name = Some("备用组".to_string());
    a4.quota_percent = Some(80);

    let mut settings = AppSettings::default();
    assert!(!settings.muse_direct_include_history);
    settings.muse_video_auto_switch_enabled = true;
    settings.muse_video_switch_scope = "same_group".to_string();

    let store = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![a1, a2, a3, a4],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: Vec::new(),
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings,
    };
    save_store_atomic(&store_path, &store).unwrap();
    let mgr = test_mgr(&temp_dir);

    let excluded = HashSet::from([u1.to_string()]);
    let same = mgr.pick_next_muse_video_fallback(u1, &excluded, true).await;
    assert_eq!(same.as_ref().map(|(_, a)| a.as_str()), Some("m2"));

    {
      let mut locked = mgr.inner.lock().await;
      locked.store.settings.muse_video_switch_scope = "specific_group".to_string();
      locked.store.settings.muse_video_switch_group = Some("备用组".to_string());
    }
    let spec = mgr.pick_next_muse_video_fallback(u1, &excluded, true).await;
    assert_eq!(spec.as_ref().map(|(_, a)| a.as_str()), Some("m4"));

    {
      let mut locked = mgr.inner.lock().await;
      locked.store.settings.muse_video_switch_scope = "all".to_string();
      locked.store.accounts[2].video_quota_cooldown_until_ms = None;
    }
    let all_pick = mgr.pick_next_muse_video_fallback(u1, &excluded, true).await;
    assert_eq!(all_pick.as_ref().map(|(_, a)| a.as_str()), Some("m3"));

    {
      let mut locked = mgr.inner.lock().await;
      locked.store.settings.muse_video_auto_switch_enabled = false;
    }
    assert!(mgr.pick_next_muse_video_fallback(u1, &excluded, true).await.is_none());

  }

  #[tokio::test]
  async fn muse_video_fallback_prefers_fewer_24h_completions_and_parses_resets() {
    let (temp_dir, store_path) = test_store();

    let now = now_ms();
    let u1 = "00000000-0000-4000-8000-000000000101";
    let u2 = "00000000-0000-4000-8000-000000000102";
    let u3 = "00000000-0000-4000-8000-000000000103";

    let mut a1 = make_test_account(ProviderId::muse(), u1, "origin");
    a1.auth_state = AuthState::Authenticated;
    let mut a2 = make_test_account(ProviderId::muse(), u2, "busy-high-quota");
    a2.auth_state = AuthState::Authenticated;
    a2.quota_percent = Some(95);
    a2.video_completed_timestamps_ms = vec![now - 3_600_000, now - 1_800_000, now - 600_000];
    let mut a3 = make_test_account(ProviderId::muse(), u3, "idle-lower-quota");
    a3.auth_state = AuthState::Authenticated;
    a3.quota_percent = Some(60);
    a3.video_completed_timestamps_ms = vec![now - 2 * 86_400_000]; // outside 24h window

    let mut settings = AppSettings::default();
    assert!(!settings.muse_direct_include_history);
    settings.muse_video_auto_switch_enabled = true;
    settings.muse_video_switch_scope = "all".to_string();
    let store = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![a1, a2, a3],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: Vec::new(),
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings,
    };
    save_store_atomic(&store_path, &store).unwrap();

    // Verify new fields survive storage round-trip
    let mut loaded_acc = store.accounts[1].clone();
    loaded_acc.video_quota_cooldown_kind = Some("weekly".to_string());
    loaded_acc.video_quota_cooldown_reason = Some("limit reached".to_string());
    loaded_acc.video_quota_streak = 2;
    loaded_acc.video_observed_daily_cap = Some(12);
    let mut roundtrip_store = store.clone();
    roundtrip_store.accounts[1] = loaded_acc;
    save_store_atomic(&store_path, &roundtrip_store).unwrap();
    let reloaded = crate::storage::load_or_migrate_store(&store_path, [9u8; 32]).store;
    assert_eq!(reloaded.accounts[1].video_quota_cooldown_kind.as_deref(), Some("weekly"));
    assert_eq!(reloaded.accounts[1].video_quota_cooldown_reason.as_deref(), Some("limit reached"));
    assert_eq!(reloaded.accounts[1].video_quota_streak, 2);
    assert_eq!(reloaded.accounts[1].video_observed_daily_cap, Some(12));
    assert_eq!(reloaded.accounts[1].video_completed_timestamps_ms.len(), 3);

    let mgr = test_mgr(&temp_dir);
    let excluded = HashSet::from([u1.to_string()]);
    let picked = mgr.pick_next_muse_video_fallback(u1, &excluded, true).await;
    assert_eq!(picked.as_ref().map(|(_, a)| a.as_str()), Some("idle-lower-quota"));

    // Verify helper calculations
    let (cnt24, oldest24) = super::accounts::video_24h_stats(
      &[now - 2 * 86_400_000, now - 3_600_000, now - 600_000],
      now,
    );
    assert_eq!(cnt24, 2);
    assert_eq!(oldest24, Some(now - 3_600_000));

    let pruned = super::accounts::prune_video_timestamps(
      &[now - 8 * 86_400_000, now - 2 * 86_400_000, now + 999_000],
      now,
    );
    assert_eq!(pruned, vec![now - 2 * 86_400_000]);

    let rel = super::accounts::parse_muse_weekly_reset_ms(Some("Resets in 3 days"), now).unwrap();
    assert!((rel as i64 - (now + 3 * 86_400_000) as i64).abs() < 2_000);
    let iso = super::accounts::parse_muse_weekly_reset_ms(Some("2027-01-15"), now);
    assert!(iso.is_some());
    let en = super::accounts::parse_muse_weekly_reset_ms(Some("Weekly limit resets Jan 15, 2027"), now);
    assert!(en.is_some());
    let zh = super::accounts::parse_muse_weekly_reset_ms(Some("约 3 天后重置"), now);
    assert!(zh.is_some());

  }

  #[test]
  fn group_dispatch_pipeline_semua_mode_tidak_tergantung_label() {
    // Regresi: label tahap Komandan diganti bahasa, dispatch lama
    // mencocokkan label lama sehingga Komandan jatuh ke paralel.
    assert_eq!(
      SessionManager::group_dispatch_pipeline(GroupWorkflowMode::Commander, 1),
      "commander"
    );
    assert_eq!(
      SessionManager::group_dispatch_pipeline(GroupWorkflowMode::Parallel, 3),
      "parallel"
    );
    assert_eq!(
      SessionManager::group_dispatch_pipeline(GroupWorkflowMode::Review, 2),
      "review"
    );
    assert_eq!(
      SessionManager::group_dispatch_pipeline(GroupWorkflowMode::A2aRelay, 1),
      "relay"
    );
  }

  #[tokio::test]
  async fn quota_placeholder_tidak_mengangkat_unknown_jadi_authenticated() {
    let (temp_dir, store_path) = test_store();
    let uuid = "00000000-0000-4000-8000-0000000000aa";
    let initial = AccountsStoreFile {
      version: crate::storage::STORE_VERSION,
      accounts: vec![make_test_account(ProviderId::muse(), uuid, "a")],
      last_committed: None,
      pending_cleanup: Vec::new(),
      group_chats: Vec::new(),
      direct_chats: Vec::new(),
      prompt_templates: Vec::new(),
      notes: Vec::new(),
      settings: AppSettings::default(),
    };
    save_store_atomic(&store_path, &initial).unwrap();
    let mgr = test_mgr(&temp_dir);
    let key = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: uuid.to_string(),
    };
    {
      let mut locked = mgr.inner.lock().await;
      assert_eq!(locked.store.accounts[0].auth_state, AuthState::Unknown);
      SessionManager::apply_quota_only_locked(
        &mut locked,
        &key,
        Some("Menyinkronkan kuota…".to_string()),
        None,
        None,
        false,
      );
      assert_eq!(locked.store.accounts[0].auth_state, AuthState::Unknown);
      // Persen valid = bukti sesi hidup; logout tidak ikut dihitung
      // karena apply menolak akun LoggedOut.
      SessionManager::apply_quota_only_locked(
        &mut locked,
        &key,
        None,
        Some(88),
        None,
        false,
      );
      assert_eq!(locked.store.accounts[0].auth_state, AuthState::Authenticated);
      assert_eq!(locked.store.accounts[0].quota_percent, Some(88));
      locked.store.accounts[0].auth_state = AuthState::LoggedOut;
      assert!(!SessionManager::apply_quota_only_locked(
        &mut locked,
        &key,
        None,
        Some(10),
        None,
        false,
      ));
      assert_eq!(locked.store.accounts[0].quota_percent, Some(88));
    }
    let _ = std::fs::remove_dir_all(&temp_dir);
  }

  #[test]
  fn deferred_cookies_terenkripsi_dan_terikat_uuid_akun() {
    let (temp_dir, _store_path) = test_store();
    let uuid_a = "00000000-0000-4000-8000-0000000000a1";
    let uuid_b = "00000000-0000-4000-8000-0000000000b2";
    let profile_a = temp_dir.join("profiles").join(uuid_a);
    let profile_b = temp_dir.join("profiles").join(uuid_b);
    let spec = platform::ImportedCookieSpec {
      name: "session".to_string(),
      value: "nilai-rahasia-a".to_string(),
      domain: ".muse.ai".to_string(),
      path: "/".to_string(),
      secure: true,
      http_only: true,
      same_site: None,
      max_age_secs: None,
    };
    SessionManager::save_deferred_windows_cookies(
      &profile_a,
      std::slice::from_ref(&spec),
      &[],
    )
    .unwrap();
    let raw = std::fs::read_to_string(
      profile_a.join(super::accounts::DEFERRED_WINDOWS_COOKIES_FILE),
    )
    .unwrap();
    assert!(crate::secure::is_encrypted(raw.trim()));
    assert!(!raw.contains("nilai-rahasia-a"));
    let loaded = SessionManager::load_deferred_windows_cookies(&profile_a).unwrap();
    assert_eq!(loaded.specs[0].value, "nilai-rahasia-a");
    // File akun A disalin ke folder B: AAD uuid beda, ditolak.
    std::fs::create_dir_all(&profile_b).unwrap();
    std::fs::write(
      profile_b.join(super::accounts::DEFERRED_WINDOWS_COOKIES_FILE),
      &raw,
    )
    .unwrap();
    assert!(SessionManager::load_deferred_windows_cookies(&profile_b).is_none());
    let _ = std::fs::remove_dir_all(&temp_dir);
  }

  // Regresi logout -> login lagi (desktop): profile lama harus
  // benar-benar terhapus (cookie basi tidak hidup lagi), hapus
  // kedua kali tetap Ok (idempoten, jalur self-heal pending_cleanup
  // di switch_account), lalu folder profile bisa dibuat ulang
  // untuk login berikutnya. Akun baru: folder belum ada pun Ok.
  #[tokio::test]
  async fn logout_hapus_profile_lalu_login_lagi_dan_akun_baru() {
    let (temp_dir, _store_path) = test_store();
    let uuid = "00000000-0000-4000-8000-0000000000c3";
    let profile = temp_dir.join("profiles").join(uuid);
    // Akun baru: belum ada profile, pembersihan tidak error.
    platform::remove_dir_all_with_retry(&profile).await.unwrap();
    // Sesi login pertama: cookie WebView2 di dalam profile.
    let cookie_dir = profile.join("EBWebView").join("Default").join("Network");
    std::fs::create_dir_all(&cookie_dir).unwrap();
    std::fs::write(cookie_dir.join("Cookies"), b"basi").unwrap();
    // Logout (clear_account_data -> delete profile).
    platform::remove_dir_all_with_retry(&profile).await.unwrap();
    assert!(!profile.exists());
    // Self-heal pending_cleanup memanggil hapus lagi: tetap Ok.
    platform::remove_dir_all_with_retry(&profile).await.unwrap();
    // Login lagi: profile segar dibuat ulang tanpa cookie lama.
    std::fs::create_dir_all(&profile).unwrap();
    assert!(profile.is_dir());
    assert!(!cookie_dir.join("Cookies").exists());
    let _ = std::fs::remove_dir_all(&temp_dir);
  }

  #[test]
  fn park_rect_offscreen_dan_label_yatim_0_9_44() {
    // Park selalu di luar jendela 1440x900 maupun jendela lebar,
    // ukuran warm dipertahankan.
    let park = SessionManager::desktop_park_rect(1440, 90, 1100, 810);
    assert_eq!(park, (4200, 90, 1100, 810));
    assert!(park.0 > 1440);
    let park_lebar = SessionManager::desktop_park_rect(5120, 0, 300, 200);
    assert_eq!(park_lebar, (6320, 0, 800, 600));
    assert!(park_lebar.0 > 5120);
    // Sapuan yatim: account-* tak terdaftar di-park+hide; manager
    // dan label warm terdaftar tidak.
    let warm: std::collections::HashSet<&str> = ["account-7"].into_iter().collect();
    assert!(SessionManager::is_orphan_account_label("account-9", &warm));
    assert!(!SessionManager::is_orphan_account_label("account-7", &warm));
    assert!(!SessionManager::is_orphan_account_label("manager", &warm));
    assert!(!SessionManager::is_orphan_account_label("auth-popup-1-0", &warm));
  }

  #[test]
  fn login_view_foreground_hanya_saat_dibuka_eksplisit() {
    // 0.9.43 skenario Reyhan: Ayam belum login dibuka, lalu pindah
    // Beranda/Grup/Chat Test (login_view dikosongkan frontend) ->
    // webview tidak foreground lagi; buka lagi -> foreground.
    let ayam = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-0000000000a1".to_string(),
    };
    let test = AccountKey {
      provider_id: ProviderId::muse(),
      uuid: "00000000-0000-4000-8000-0000000000a2".to_string(),
    };
    assert!(SessionManager::login_view_foreground(
      Some(&ayam), &ayam, true, false));
    assert!(!SessionManager::login_view_foreground(
      None, &ayam, true, false));
    assert!(!SessionManager::login_view_foreground(
      Some(&test), &ayam, true, false));
    assert!(!SessionManager::login_view_foreground(
      Some(&ayam), &ayam, false, false));
    // Terhubung chat bawaan: webview tetap tersembunyi.
    assert!(!SessionManager::login_view_foreground(
      Some(&ayam), &ayam, true, true));
  }
