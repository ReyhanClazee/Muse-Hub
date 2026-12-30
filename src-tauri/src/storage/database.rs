use super::*;
use rusqlite::{params, Connection, TransactionBehavior};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

const SCHEMA: i64 = 2;
const TABLES: &[&str] = &[
  "state", "accounts", "groups", "group_members", "conversations", "topics",
  "prompt_templates", "notes",
];
// Nama tabel hanya boleh dari whitelist konstanta ini; nilai/owner/id
// selalu parameter ?1/?2/?3, tidak pernah disusun dari input.
fn row_aad(table: &str, owner: &str, id: &str) -> String {
  format!("{table}\u{0}{owner}\u{0}{id}")
}

fn assert_table(table: &str) {
  assert!(
    TABLES.contains(&table) || matches!(table, "messages" | "tasks" | "threads"),
    "tabel di luar whitelist"
  );
}
const GROUP_WINDOW: usize = 120;
const DIRECT_WINDOW: usize = 80;

type DbResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Key = (&'static str, String, String);
type Fingerprint = (usize, [u8; 32]);

#[derive(Clone, Copy)]
pub enum MessageWrites<'a> {
  All,
  Only(&'a str),
  Unchanged,
  /// Ganti seluruh koleksi pesan (restore timpa): baris cold owner
  /// lama tidak boleh hidup lagi. Seluruh threads/messages/tasks
  /// dihapus dan ditulis ulang dalam transaksi yang sama.
  ReplaceAll,
}

#[derive(Default)]
struct Index {
  rows: HashMap<Key, Fingerprint>,
  starts: HashMap<String, usize>,
}

struct Database {
  connection: Connection,
  index: Index,
  key: crate::secure::DataKey,
}

pub struct AccountStorage {
  database: Option<Mutex<Database>>,
  legacy: Option<PathBuf>,
  error: Option<String>,
  key: crate::secure::DataKey,
}

fn account_id(provider: &ProviderId, uuid: &str) -> String {
  format!("{}:{uuid}", provider.as_str())
}

fn chat_id(chat: &DirectChatRecord) -> String {
  account_id(chat.provider_id.as_ref().unwrap_or(&ProviderId::muse()), &chat.account_uuid)
}

fn direct_owner(id: &str, topic: Option<&str>) -> String {
  format!("direct:{id}:{}", topic.unwrap_or_default())
}

fn create_schema(connection: &Connection) -> DbResult<()> {
  for table in TABLES {
    connection.execute_batch(&format!(
      "CREATE TABLE {table} (
        owner TEXT NOT NULL, id TEXT NOT NULL, position INTEGER NOT NULL,
        payload TEXT NOT NULL, PRIMARY KEY(owner, id)
      ) WITHOUT ROWID;"
    ))?;
  }
  connection.execute_batch(
    "CREATE TABLE threads (
       owner TEXT PRIMARY KEY NOT NULL, first_live INTEGER NOT NULL
     );
     CREATE TABLE messages (
       owner TEXT NOT NULL REFERENCES threads(owner) ON DELETE CASCADE,
       id TEXT NOT NULL, position INTEGER NOT NULL, payload TEXT NOT NULL,
       PRIMARY KEY(owner, id)
     );
     CREATE INDEX message_order ON messages(owner, position);
     CREATE TABLE tasks (
       owner TEXT NOT NULL, id TEXT NOT NULL, payload TEXT NOT NULL,
       PRIMARY KEY(owner, id),
       FOREIGN KEY(owner, id) REFERENCES messages(owner, id) ON DELETE CASCADE
     ) WITHOUT ROWID;"
  )?;
  connection.pragma_update(None, "user_version", SCHEMA)?;
  Ok(())
}

fn cache_start(messages: &[GroupChatMessage], limit: usize) -> usize {
  let mut start = messages.len().saturating_sub(limit);
  if start == 0 {
    return 0;
  }
  for (position, message) in messages.iter().enumerate() {
    if matches!(message.status, GroupReplyStatus::Queued | GroupReplyStatus::Sending
      | GroupReplyStatus::Streaming | GroupReplyStatus::WaitingApproval)
      || message.task.as_ref().is_some_and(|task| task.submission_unconfirmed)
    {
      let parent = message.task.as_ref().and_then(|task| {
        messages[..position].iter().position(|item| item.id == task.user_msg_id)
      }).or_else(|| messages[..position].iter().rposition(|item| item.role == "user"));
      start = start.min(parent.unwrap_or(position));
    }
  }
  start
}

struct Writer<'a> {
  connection: &'a Connection,
  old: &'a Index,
  next: Index,
  messages: MessageWrites<'a>,
  key: crate::secure::DataKey,
}

impl Writer<'_> {
  fn put(
    &mut self, table: &'static str, owner: &str, id: &str, position: usize, record: &impl Serialize,
  ) -> DbResult<()> {
    assert_table(table);
    let payload = serde_json::to_string(record)?;
    let stored = crate::secure::encrypt_text_aad(&self.key, &row_aad(table, owner, id), &payload)?;
    let key = (table, owner.to_owned(), id.to_owned());
    let stamp = (position, Sha256::digest(payload.as_bytes()).into());
    if self.old.rows.get(&key) != Some(&stamp) {
      if table == "tasks" {
        self.connection.prepare_cached(
          "INSERT INTO tasks(owner,id,payload) VALUES(?1,?2,?3)
           ON CONFLICT(owner,id) DO UPDATE SET payload=excluded.payload"
        )?.execute(params![owner, id, stored])?;
      } else {
        self.connection.prepare_cached(&format!(
          "INSERT INTO {table}(owner,id,position,payload) VALUES(?1,?2,?3,?4)
           ON CONFLICT(owner,id) DO UPDATE SET position=excluded.position,payload=excluded.payload"
        ))?.execute(params![owner, id, position, stored])?;
      }
    }
    if self.next.rows.insert(key, stamp).is_some() {
      return Err(format!("{table} 中有重复记录，已取消保存").into());
    }
    Ok(())
  }

  fn collection<T: Serialize>(
    &mut self, table: &'static str, owner: &str, items: &[T], id: impl Fn(&T) -> String,
  ) -> DbResult<()> {
    for (position, item) in items.iter().enumerate() {
      self.put(table, owner, &id(item), position, item)?;
    }
    Ok(())
  }

  fn messages(&mut self, owner: String, messages: &[GroupChatMessage], limit: usize) -> DbResult<()> {
    if messages.is_empty() {
      return Ok(());
    }
    let base = self.old.starts.get(&owner).copied().unwrap_or_default();
    let start = base + cache_start(messages, limit);
    if self.next.starts.insert(owner.clone(), start).is_some() {
      return Err("会话标识重复，已取消保存".into());
    }
    if self.old.starts.get(&owner) != Some(&start) {
      self.connection.prepare_cached(
        "INSERT INTO threads(owner,first_live) VALUES(?1,?2)
         ON CONFLICT(owner) DO UPDATE SET first_live=excluded.first_live"
      )?.execute(params![owner, start])?;
    }
    for (offset, message) in messages.iter().enumerate() {
      let position = base + offset;
      let unchanged = match self.messages {
        MessageWrites::All | MessageWrites::ReplaceAll => false,
        MessageWrites::Only(id) => message.id != id,
        MessageWrites::Unchanged => true,
      };
      if unchanged && position >= start {
        let key = ("messages", owner.clone(), message.id.clone());
        if let Some(stamp) = self.old.rows.get(&key).filter(|stamp| stamp.0 == position) {
          if self.next.rows.insert(key, *stamp).is_some() {
            return Err("消息标识重复，已取消保存".into());
          }
          let task_key = ("tasks", owner.clone(), message.id.clone());
          if let Some(task_stamp) = self.old.rows.get(&task_key) {
            self.next.rows.insert(task_key, *task_stamp);
          }
          continue;
        }
      }
      if let Some(task) = &message.task {
        let mut body = message.clone();
        body.task = None;
        self.put("messages", &owner, &message.id, position, &body)?;
        self.put("tasks", &owner, &message.id, position, task)?;
      } else {
        self.put("messages", &owner, &message.id, position, message)?;
      }
    }
    Ok(())
  }

  fn write(mut self, store: &AccountsStoreFile) -> DbResult<Index> {
    self.put("state", "", "settings", 0, &store.settings)?;
    self.put("state", "", "session", 1, &(store.version, &store.last_committed, &store.pending_cleanup))?;
    self.collection("accounts", "", &store.accounts, |account| account_id(&account.provider_id, &account.uuid))?;
    self.collection("prompt_templates", "", &store.prompt_templates, |template| template.id.clone())?;
    self.collection("notes", "", &store.notes, |note| note.id.clone())?;
    for (position, group) in store.group_chats.iter().enumerate() {
      let head = GroupChatRecord {
        id: group.id.clone(), name: group.name.clone(), created_at_ms: group.created_at_ms,
        shared_context: group.shared_context.clone(), shared_skills: group.shared_skills.clone(),
        member_roles: group.member_roles.clone(), workflow_mode: group.workflow_mode,
        max_relay_hops: group.max_relay_hops, commander: group.commander.clone(),
        thread_bindings: group.thread_bindings.clone(), cross_member_context: group.cross_member_context,
        allow_relay_return: group.allow_relay_return,
        max_revisits_per_member: group.max_revisits_per_member,
        task_cards: group.task_cards.clone(),
        relay_templates: group.relay_templates.clone(),
        automation: group.automation.clone(),
        muse_session_mode: group.muse_session_mode.clone(),
        members: Vec::new(), messages: Vec::new(),
      };
      self.put("groups", "", &group.id, position, &head)?;
      self.collection("group_members", &group.id, &group.members, |member| account_id(&member.provider_id, &member.uuid))?;
      self.messages(format!("group:{}", group.id), &group.messages, GROUP_WINDOW)?;
    }

    for (position, chat) in store.direct_chats.iter().enumerate() {
      let id = chat_id(chat);
      let head = DirectChatRecord {
        provider_id: chat.provider_id.clone(), account_uuid: chat.account_uuid.clone(),
        thread_url: chat.thread_url.clone(), last_remote_event_id: chat.last_remote_event_id.clone(),
        active_topic_id: chat.active_topic_id.clone(), active_topic_title: chat.active_topic_title.clone(),
        archived_topics: Vec::new(), messages: Vec::new(),
      };
      self.put("conversations", "", &id, position, &head)?;
      self.collection("topics", &id, &chat.archived_topics, |topic| topic.id.clone())?;
      self.messages(direct_owner(&id, chat.active_topic_id.as_deref()), &chat.messages, DIRECT_WINDOW)?;
      for topic in &chat.archived_topics {
        self.messages(direct_owner(&id, Some(&topic.id)), &topic.messages, DIRECT_WINDOW)?;
      }
    }
    for owner in self.old.starts.keys() {
      if !self.next.starts.contains_key(owner) {
        self.connection.prepare_cached("DELETE FROM threads WHERE owner=?1")?.execute([owner])?;
      }
    }
    for key @ (table, owner, id) in self.old.rows.keys() {
      assert_table(table);
      if !self.next.rows.contains_key(key) {
        self.connection.prepare_cached(&format!("DELETE FROM {table} WHERE owner=?1 AND id=?2"))?
          .execute(params![owner, id])?;
      }
    }
    self.next.rows.retain(|(table, owner, _), (position, _)| {
      !matches!(*table, "messages" | "tasks") || *position >= self.next.starts[owner]
    });
    Ok(self.next)
  }
}

struct Reader<'a> {
  connection: &'a Connection,
  index: Index,
  full: bool,
  key: crate::secure::DataKey,
}

impl Reader<'_> {
  fn collection<T: DeserializeOwned>(&mut self, table: &'static str, owner: &str) -> DbResult<Vec<T>> {
    let mut statement = self.connection.prepare_cached(&format!(
      "SELECT id,position,payload FROM {table} WHERE owner=?1 ORDER BY position"
    ))?;
    let mut rows = statement.query([owner])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
      let id: String = row.get(0)?;
      let position: usize = row.get(1)?;
      let stored: String = row.get(2)?;
      let payload = crate::secure::decrypt_text_aad(&self.key, &row_aad(table, owner, &id), &stored)?;
      self.index.rows.insert((table, owner.to_owned(), id), (position, Sha256::digest(payload.as_bytes()).into()));
      items.push(serde_json::from_str(&payload)?);
    }
    Ok(items)
  }

  fn messages(&mut self, owner: String) -> DbResult<Vec<GroupChatMessage>> {
    let Some(&start) = self.index.starts.get(&owner) else {
      return Ok(Vec::new());
    };
    let mut statement = self.connection.prepare_cached(
      "SELECT m.id,m.position,m.payload,t.payload FROM messages m
       LEFT JOIN tasks t ON m.owner=t.owner AND m.id=t.id
       WHERE m.owner=?1 AND m.position>=?2 ORDER BY m.position"
    )?;
    let first = if self.full { 0 } else { start };
    let mut rows = statement.query(params![&owner, first])?;
    let mut messages = Vec::new();
    while let Some(row) = rows.next()? {
      let id: String = row.get(0)?;
      let position: usize = row.get(1)?;
      let stored: String = row.get(2)?;
      let payload = crate::secure::decrypt_text_aad(&self.key, &row_aad("messages", &owner, &id), &stored)?;
      let mut message: GroupChatMessage = serde_json::from_str(&payload)?;
      if message.id != id || position != first + messages.len() {
        return Err("消息标识或顺序不匹配".into());
      }
      if position >= start {
        self.index.rows.insert(("messages", owner.clone(), id.clone()), (position, Sha256::digest(payload.as_bytes()).into()));
      }
      if let Some(stored_task) = row.get::<_, Option<String>>(3)? {
        let task = crate::secure::decrypt_text_aad(&self.key, &row_aad("tasks", &owner, &id), &stored_task)?;
        message.task = Some(serde_json::from_str(&task)?);
        if position >= start {
          self.index.rows.insert(("tasks", owner.clone(), id), (position, Sha256::digest(task.as_bytes()).into()));
        }
      }
      messages.push(message);
    }
    if messages.is_empty() || first + messages.len() <= start {
      return Err("数据库缺少会话消息".into());
    }
    Ok(messages)
  }

  fn load(connection: &Connection, full: bool, key: crate::secure::DataKey) -> DbResult<(AccountsStoreFile, Index)> {
    let mut reader = Reader { connection, full, index: Index::default(), key };
    let mut statement = connection.prepare("SELECT owner,first_live FROM threads")?;
    reader.index.starts = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
      .collect::<rusqlite::Result<_>>()?;
    let mut state: Vec<Value> = reader.collection("state", "")?;
    if state.len() < 2 || state.len() > 3 {
      return Err("数据库缺少应用配置".into());
    }
    if state.len() == 3 { state.remove(2); }
    let (version, last_committed, pending_cleanup) = serde_json::from_value(state.remove(1))?;
    if version != STORE_VERSION {
      return Err("不支持此账号数据版本".into());
    }
    let mut store = AccountsStoreFile {
      version, last_committed, pending_cleanup, settings: serde_json::from_value(state.remove(0))?,
      accounts: reader.collection("accounts", "")?,
      group_chats: reader.collection("groups", "")?,
      direct_chats: reader.collection("conversations", "")?,
      prompt_templates: reader.collection("prompt_templates", "")?,
      notes: reader.collection("notes", "")?,
    };
    for group in &mut store.group_chats {
      group.members = reader.collection("group_members", &group.id)?;
      group.messages = reader.messages(format!("group:{}", group.id))?;
    }
    for chat in &mut store.direct_chats {
      let id = chat_id(chat);
      chat.messages = reader.messages(direct_owner(&id, chat.active_topic_id.as_deref()))?;
      chat.archived_topics = reader.collection("topics", &id)?;
      for topic in &mut chat.archived_topics {
        topic.messages = reader.messages(direct_owner(&id, Some(&topic.id)))?;
      }
    }
    Ok((store, reader.index))
  }
}

fn conversations<'a>(
  groups: &'a mut [GroupChatRecord],
  chats: &'a mut [DirectChatRecord],
) -> impl Iterator<Item = (String, &'a mut Vec<GroupChatMessage>, usize)> {
  let groups = groups.iter_mut().map(|group| {
    (format!("group:{}", group.id), &mut group.messages, GROUP_WINDOW)
  });
  let direct = chats.iter_mut().flat_map(|chat| {
    let id = chat_id(chat);
    let active = direct_owner(&id, chat.active_topic_id.as_deref());
    std::iter::once((active, &mut chat.messages, DIRECT_WINDOW))
      .chain(chat.archived_topics.iter_mut().map(move |topic| {
        (direct_owner(&id, Some(&topic.id)), &mut topic.messages, DIRECT_WINDOW)
      }))
  });
  groups.chain(direct)
}

fn trim_cache(store: &mut AccountsStoreFile) {
  for (_, messages, limit) in conversations(&mut store.group_chats, &mut store.direct_chats) {
    let start = cache_start(messages, limit);
    messages.drain(..start);
  }
}

fn prepare_topics(store: &mut AccountsStoreFile) {
  for chat in &mut store.direct_chats {
    if chat.active_topic_id.is_none() && chat.messages.len() > DIRECT_WINDOW {
      chat.active_topic_id = Some(format!("topic-{}", Uuid::new_v4().simple()));
    }
  }
}

fn recover_interrupted(store: &mut AccountsStoreFile) -> bool {
  let mut changed = false;
  let groups = store.group_chats.iter_mut().flat_map(|group| &mut group.messages);
  let direct = store.direct_chats.iter_mut().flat_map(|chat| {
    chat.messages.iter_mut().chain(chat.archived_topics.iter_mut().flat_map(|topic| &mut topic.messages))
  });
  for message in groups.chain(direct) {
    if matches!(message.status, GroupReplyStatus::Queued | GroupReplyStatus::Sending | GroupReplyStatus::Streaming) {
      changed = true;
      if let Some(task) = &mut message.task {
        task.submission_unconfirmed |= message.status == GroupReplyStatus::Streaming;
      }
      // Parsial terputus bukan Done: isi dipertahankan, status Error.
      message.status = GroupReplyStatus::Error;
      message.error.get_or_insert_with(|| "上次应用退出时未完成生成".to_string());
    } else if message.status == GroupReplyStatus::WaitingApproval {
      let in_mem_only = message.pending_approval.as_ref().is_none_or(|ap| {
        matches!(ap.provider.as_str(), "desktop" | "webview_input" | "webview_click")
      });
      if in_mem_only {
        changed = true;
        let had_req = message.pending_approval.take().is_some();
        message.status = GroupReplyStatus::Error;
        message.error.get_or_insert_with(|| {
          if had_req {
            "上次应用退出导致待确认操作已中断，请重试".to_string()
          } else {
            "上次授权请求状态不完整".to_string()
          }
        });
      }
    }
  }
  changed
}

impl Database {
  fn filter_history(&self, store: &mut AccountsStoreFile) -> DbResult<()> {
    let mut query = self.connection.prepare_cached(
      "SELECT EXISTS(SELECT 1 FROM messages WHERE owner=?1 AND id=?2 AND position<?3)"
    )?;
    for (owner, messages, _) in conversations(&mut store.group_chats, &mut store.direct_chats) {
      let Some(&start) = self.index.starts.get(&owner).filter(|start| **start > 0) else {
        continue;
      };
      let mut duplicates = std::collections::HashSet::new();
      for message in messages.iter() {
        if !self.index.rows.contains_key(&("messages", owner.clone(), message.id.clone()))
          && query.query_row(params![owner, &message.id, start], |row| row.get::<_, bool>(0))?
        {
          duplicates.insert(message.id.clone());
        }
      }
      if !duplicates.is_empty() {
        messages.retain(|message| !duplicates.contains(&message.id));
      }
    }
    Ok(())
  }

  fn open(directory: &Path, key: crate::secure::DataKey) -> DbResult<(Self, AccountsStoreFile)> {
    fs::create_dir_all(directory)?;
    let path = directory.join("accounts.db");
    let legacy = directory.join("accounts.json");
    let backup = directory.join("accounts.json.bak");
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(std::time::Duration::from_secs(5))?;
    connection.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON;")?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = transaction.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let mut migrated = false;
    let mut reencrypted_plaintext = false;
    let (mut store, index) = match version {
      0 => {
        let nonempty: bool = transaction.query_row(
          "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table')", [], |row| row.get(0)
        )?;
        if nonempty || backup.try_exists()? {
          return Err("账号数据库未初始化且存在旧数据，已停止写入".into());
        }
        migrated = legacy.try_exists()?;
        let mut source = if migrated { read_legacy(&legacy)? } else { AccountsStoreFile::default() };
        prepare_topics(&mut source);
        create_schema(&transaction)?;
        let writer = Writer { connection: &transaction, old: &Index::default(), next: Index::default(), messages: MessageWrites::All, key };
        writer.write(&source)?;
        let (copy, index) = Reader::load(&transaction, true, key)?;
        if copy != source {
          return Err("账号数据导入校验失败".into());
        }
        let check: String = transaction.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
        if check != "ok" {
          return Err("数据库完整性校验失败".into());
        }
        (copy, index)
      }
      1 | SCHEMA => {
        // Migrasi Tahap 3: payload plaintext skema 1 ditulis ulang
        // terenkripsi AES-256-GCM di tempat, lalu versi dinaikkan.
        // Skema 2 juga dipindai: fast-path lama sempat menulis pesan
        // plaintext, baris seperti itu dienkripsi ulang di sini.
        // VACUUM setelah commit membuang halaman plaintext lama.
        for table in TABLES.iter().chain(["messages", "tasks"].iter()) {
          let rows: Vec<(String, String, String)> = {
            let mut statement = transaction.prepare(&format!(
              "SELECT owner,id,payload FROM {table}"
            ))?;
            let mapped = statement.query_map([], |row| {
              Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
            })?;
            mapped.collect::<rusqlite::Result<_>>()?
          };
          for (owner, id, payload) in rows {
            if !crate::secure::is_encrypted_v2(&payload) {
              // Plaintext lama dan v1 tanpa AAD ditulis ulang v2
              // terikat (tabel, owner, id).
              reencrypted_plaintext = true;
              let plain = crate::secure::decrypt_text(&key, &payload)?;
              let stored = crate::secure::encrypt_text_aad(&key, &row_aad(table, &owner, &id), &plain)?;
              transaction.execute(
                &format!("UPDATE {table} SET payload=?1 WHERE owner=?2 AND id=?3"),
                params![stored, owner, id],
              )?;
            }
          }
        }
        if version == 1 {
          transaction.pragma_update(None, "user_version", SCHEMA)?;
        }
        Reader::load(&transaction, false, key)?
      }
      _ => return Err("数据库版本不兼容，请使用更新版本的 Muse Hub".into()),
    };
    let migrated_schema = version == 1 || reencrypted_plaintext;
    transaction.commit()?;
    connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA secure_delete=ON;")?;
    let vacuum_marker = directory.join(".vacuum-pending");
    if migrated_schema || vacuum_marker.exists() {
      // Buang halaman/WAL berisi payload plaintext lama. Error tidak
      // ditelan: marker membuat VACUUM diulang saat buka berikutnya
      // dan pembukaan ini gagal jujur.
      if let Err(error) = connection.execute_batch(
        "PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
      ) {
        let _ = fs::write(&vacuum_marker, b"1");
        return Err(format!("VACUUM database gagal, akan diulang: {error}").into());
      }
      let _ = fs::remove_file(&vacuum_marker);
    }
    if migrated {
      // Tahap 3: cadangan JSON plaintext tidak dipertahankan.
      let _ = fs::remove_file(&legacy);
      let _ = fs::remove_file(&backup);
      trim_cache(&mut store);
    } else {
      // Sisa accounts.json/.bak plaintext dari versi lama dibuang setelah
      // database terenkripsi berhasil dibuka.
      let _ = fs::remove_file(&legacy);
      let _ = fs::remove_file(&backup);
    }
    let mut database = Self { connection, index, key };
    if recover_interrupted(&mut store) {
      database.save(&mut store, MessageWrites::All)?;
    }
    Ok((database, store))
  }

  fn try_save_single_message(
    &mut self,
    store: &AccountsStoreFile,
    target_id: &str,
  ) -> DbResult<bool> {
    let mut found: Option<(String, usize, &GroupChatMessage)> = None;
    for group in &store.group_chats {
      if let Some(offset) = group.messages.iter().position(|m| m.id == target_id) {
        found = Some((format!("group:{}", group.id), offset, &group.messages[offset]));
        break;
      }
    }
    if found.is_none() {
      'direct_search: for chat in &store.direct_chats {
        let id = chat_id(chat);
        if let Some(offset) = chat.messages.iter().position(|m| m.id == target_id) {
          found = Some((
            direct_owner(&id, chat.active_topic_id.as_deref()),
            offset,
            &chat.messages[offset],
          ));
          break;
        }
        for topic in &chat.archived_topics {
          if let Some(offset) = topic.messages.iter().position(|m| m.id == target_id) {
            found = Some((
              direct_owner(&id, Some(&topic.id)),
              offset,
              &topic.messages[offset],
            ));
            break 'direct_search;
          }
        }
      }
    }
    let Some((owner, offset, message)) = found else {
      return Ok(false);
    };
    let Some(&base) = self.index.starts.get(&owner) else {
      return Ok(false);
    };
    let position = base + offset;
    let msg_key = ("messages", owner.clone(), target_id.to_owned());
    let Some(&(existing_pos, _)) = self.index.rows.get(&msg_key) else {
      return Ok(false);
    };
    if existing_pos != position {
      return Ok(false);
    }

    let (msg_payload, task_data) = if let Some(task) = &message.task {
      let mut body = message.clone();
      body.task = None;
      let mp = serde_json::to_string(&body)?;
      let tp = serde_json::to_string(task)?;
      let th: [u8; 32] = Sha256::digest(tp.as_bytes()).into();
      (mp, Some((tp, th)))
    } else {
      (serde_json::to_string(message)?, None)
    };
    let msg_hash: [u8; 32] = Sha256::digest(msg_payload.as_bytes()).into();
    let msg_stamp = (position, msg_hash);
    let task_key = ("tasks", owner.clone(), target_id.to_owned());

    let msg_changed = self.index.rows.get(&msg_key) != Some(&msg_stamp);
    let task_upsert = task_data
      .as_ref()
      .is_some_and(|(_, th)| self.index.rows.get(&task_key) != Some(&(position, *th)));
    let task_delete = task_data.is_none() && self.index.rows.contains_key(&task_key);

    if !msg_changed && !task_upsert && !task_delete {
      return Ok(true);
    }

    let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if msg_changed {
      transaction
        .prepare_cached(
          "INSERT INTO messages(owner,id,position,payload) VALUES(?1,?2,?3,?4)
           ON CONFLICT(owner,id) DO UPDATE SET position=excluded.position,payload=excluded.payload",
        )?
        .execute(params![&owner, target_id, position, crate::secure::encrypt_text_aad(&self.key, &row_aad("messages", &owner, target_id), &msg_payload)?])?;
    }
    if task_upsert {
      if let Some((ref tp, _)) = task_data {
        transaction
          .prepare_cached(
            "INSERT INTO tasks(owner,id,payload) VALUES(?1,?2,?3)
             ON CONFLICT(owner,id) DO UPDATE SET payload=excluded.payload",
          )?
          .execute(params![&owner, target_id, crate::secure::encrypt_text_aad(&self.key, &row_aad("tasks", &owner, target_id), tp)?])?;
      }
    } else if task_delete {
      transaction
        .prepare_cached("DELETE FROM tasks WHERE owner=?1 AND id=?2")?
        .execute(params![&owner, target_id])?;
    }
    transaction.commit()?;

    if msg_changed {
      self.index.rows.insert(msg_key, msg_stamp);
    }
    if task_upsert {
      if let Some((_, th)) = task_data {
        self.index.rows.insert(task_key, (position, th));
      }
    } else if task_delete {
      self.index.rows.remove(&task_key);
    }
    Ok(true)
  }

  fn save(&mut self, store: &mut AccountsStoreFile, messages: MessageWrites<'_>) -> DbResult<()> {
    prepare_topics(store);
    if let MessageWrites::Only(target_id) = messages {
      if self.try_save_single_message(store, target_id)? {
        return Ok(());
      }
    }
    if matches!(messages, MessageWrites::All) {
      self.filter_history(store)?;
    }
    let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // ReplaceAll: hapus semua thread (cascade messages/tasks) dan
    // tulis dari index kosong agar posisi mulai 0 dan tidak ada
    // baris cold owner lama yang tertinggal/resurrect.
    let empty_index;
    let old_index = if matches!(messages, MessageWrites::ReplaceAll) {
      transaction.execute_batch("DELETE FROM threads;")?;
      empty_index = Index::default();
      &empty_index
    } else {
      &self.index
    };
    let writer = Writer { connection: &transaction, old: old_index, next: Index::default(), messages, key: self.key };
    let next = writer.write(store)?;
    transaction.commit()?;
    self.index = next;
    trim_cache(store);
    Ok(())
  }
}

impl AccountStorage {
  pub(super) fn open(legacy: &Path, key: crate::secure::DataKey) -> (Self, AccountsStoreFile, Option<String>) {
    let directory = legacy.parent().unwrap_or_else(|| Path::new("."));
    match Database::open(directory, key) {
      Ok((database, store)) => (
        Self { database: Some(Mutex::new(database)), legacy: None, error: None, key }, store, None
      ),
      Err(error) => {
        // Tahap 3: tidak ada fallback simpan JSON plaintext. Bila database
        // terenkripsi gagal dibuka, berhenti menulis dan pertahankan file.
        let notice = format!("无法加载本地账号数据，已停止写入并保留原文件：{error}");
        (
          Self { database: None, legacy: None, error: Some(notice.clone()), key },
          AccountsStoreFile::default(), Some(notice),
        )
      }
    }
  }

  pub fn error(&self) -> Option<&str> {
    self.error.as_deref()
  }

  pub fn history_starts(&self) -> HashMap<String, usize> {
    let Some(database) = self.database.as_ref().and_then(|database| database.lock().ok()) else {
      return HashMap::new();
    };
    database.index.starts.iter().filter(|(_, start)| **start > 0)
      .map(|(key, start)| (key.clone(), *start)).collect()
  }

  pub fn include_history(
    &self, groups: &mut [GroupChatRecord], chats: &mut [DirectChatRecord],
  ) -> Result<(), String> {
    let Some(database) = &self.database else {
      return Ok(());
    };
    let database = database.lock().map_err(|_| "数据库状态异常")?;
    for (owner, messages, _) in conversations(groups, chats) {
      let start = database.index.starts.get(&owner).copied().unwrap_or_default();
      if start == 0 {
        continue;
      }
      let mut history = Self::read_history(&database.connection, &owner, start, start, &self.key)?;
      history.append(messages);
      *messages = history;
    }
    Ok(())
  }

  pub fn find_sync_blob_sha256(&self, safe_name: &str) -> Option<String> {
    let database = self.database.as_ref()?.lock().ok()?;
    let mut statement = database
      .connection
      .prepare_cached("SELECT owner,id,payload FROM messages")
      .ok()?;
    let mut rows = statement.query([]).ok()?;
    while let Ok(Some(row)) = rows.next() {
      let (Ok(owner), Ok(id), Ok(stored)) = (
        row.get::<_, String>(0),
        row.get::<_, String>(1),
        row.get::<_, String>(2),
      ) else {
        continue;
      };
      let Ok(payload) =
        crate::secure::decrypt_text_aad(&self.key, &row_aad("messages", &owner, &id), &stored)
      else {
        continue;
      };
      let Ok(message) = serde_json::from_str::<GroupChatMessage>(&payload) else {
        continue;
      };
      if let Some(sha) = message.media.into_iter().find_map(|m| {
        if m.local_path.as_deref().map(str::trim) == Some(safe_name) {
          m.sync_blob_sha256
        } else {
          None
        }
      }) {
        return Some(sha);
      }
    }
    None
  }

  /// Nama file media_cache yang masih dirujuk baris pesan mana pun
  /// (termasuk cold history) dari daftar kandidat. Dipakai cleanup
  /// sesudah hapus grup/akun/clear agar file bersama tidak ikut hilang.
  pub fn referenced_media_names(
    &self,
    candidates: &std::collections::HashSet<String>,
  ) -> std::collections::HashSet<String> {
    let mut found = std::collections::HashSet::new();
    if candidates.is_empty() {
      return found;
    }
    let Some(database) = self.database.as_ref().and_then(|d| d.lock().ok()) else {
      // Database tidak terbaca: anggap semua masih dirujuk (aman).
      return candidates.clone();
    };
    let Ok(mut statement) = database
      .connection
      .prepare_cached("SELECT owner,id,payload FROM messages")
    else {
      return candidates.clone();
    };
    let Ok(mut rows) = statement.query([]) else {
      return candidates.clone();
    };
    while let Ok(Some(row)) = rows.next() {
      let (Ok(owner), Ok(id), Ok(stored)) = (
        row.get::<_, String>(0),
        row.get::<_, String>(1),
        row.get::<_, String>(2),
      ) else {
        continue;
      };
      let Ok(payload) =
        crate::secure::decrypt_text_aad(&self.key, &row_aad("messages", &owner, &id), &stored)
      else {
        continue;
      };
      let Ok(message) = serde_json::from_str::<GroupChatMessage>(&payload) else {
        continue;
      };
      for media in message.media {
        if let Some(name) = media.local_path.as_deref().map(str::trim) {
          if candidates.contains(name) {
            found.insert(name.to_string());
          }
        }
      }
      if found.len() == candidates.len() {
        break;
      }
    }
    found
  }

  pub fn history(directory: &Path, owner: &str, before: usize, key: &crate::secure::DataKey) -> Result<Vec<GroupChatMessage>, String> {
    let mut connection = Connection::open_with_flags(
      directory.join("accounts.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
    ).map_err(|error| error.to_string())?;
    connection
      .busy_timeout(std::time::Duration::from_secs(5))
      .map_err(|error| error.to_string())?;
    let transaction = connection.transaction().map_err(|error| error.to_string())?;
    let start: usize = transaction.query_row(
      "SELECT COALESCE((SELECT first_live FROM threads WHERE owner=?1), 0)", [owner], |row| row.get(0)
    ).map_err(|error| error.to_string())?;
    if before == 0 || before > start {
      return Err("当前会话已变更，请重新加载".into());
    }
    Self::read_history(&transaction, owner, before, 40, key)
  }

  fn read_history(
    connection: &Connection, owner: &str, before: usize, limit: usize,
    key: &crate::secure::DataKey,
  ) -> Result<Vec<GroupChatMessage>, String> {
    let mut statement = connection.prepare_cached(
      "SELECT m.id,m.payload,t.payload FROM messages m
       LEFT JOIN tasks t ON m.owner=t.owner AND m.id=t.id
       WHERE m.owner=?1 AND m.position<?2 ORDER BY m.position DESC LIMIT ?3"
    ).map_err(|error| error.to_string())?;
    let rows = statement.query_map(params![owner, before, limit], |row| {
      Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?))
    })
      .map_err(|error| error.to_string())?;
    let mut messages = Vec::new();
    for row in rows {
      let (id, stored, stored_task) = row.map_err(|error| error.to_string())?;
      let payload = crate::secure::decrypt_text_aad(key, &row_aad("messages", owner, &id), &stored)?;
      let mut message: GroupChatMessage = serde_json::from_str(&payload).map_err(|error| error.to_string())?;
      message.task = stored_task
        .as_deref()
        .map(|task| crate::secure::decrypt_text_aad(key, &row_aad("tasks", owner, &id), task))
        .transpose()?
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|error| error.to_string())?;
      messages.push(message);
    }
    if messages.len() != limit.min(before) {
      return Err("历史消息读取不完整".to_string());
    }
    messages.reverse();
    Ok(messages)
  }

  pub fn save(&mut self, store: &mut AccountsStoreFile, messages: MessageWrites<'_>) -> Result<(), String> {
    if let Some(database) = &mut self.database {
      return database.get_mut().map_err(|_| "数据库状态异常".to_string())?
        .save(store, messages).map_err(|error| format!("保存本地数据失败：{error}"));
    }
    Err(self.error.clone().unwrap_or_else(|| "本地存储不可用".to_string()))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  struct TempDir(PathBuf);

  impl TempDir {
    fn new(prefix: &str) -> Self {
      static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
      let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
      let path = std::env::temp_dir().join(format!(
        "musehub-db-test-{prefix}-{}-{n}",
        std::process::id()
      ));
      let _ = fs::remove_dir_all(&path);
      fs::create_dir_all(&path).unwrap();
      Self(path)
    }
  }

  impl Drop for TempDir {
    fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
    }
  }

  fn make_msg(id: &str, role: &str, content: &str, status: GroupReplyStatus) -> GroupChatMessage {
    GroupChatMessage {
      id: id.to_string(),
      role: role.to_string(),
      sender: None,
      sender_name: if role == "user" { "我".to_string() } else { "AI".to_string() },
      content: content.to_string(),
      created_at_ms: 1_700_000_000_000,
      status,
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
    }
  }

  fn make_group(id: &str, messages: Vec<GroupChatMessage>) -> GroupChatRecord {
    GroupChatRecord {
      id: id.to_string(),
      name: "Test Group".to_string(),
      members: Vec::new(),
      created_at_ms: 1_700_000_000_000,
      messages,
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
    }
  }

  #[test]
  fn legacy_json_migrates_to_encrypted_sqlite_and_plaintext_is_deleted() {
    let dir = TempDir::new("migrate");
    let legacy = dir.0.join("accounts.json");
    let mut initial = AccountsStoreFile::default();
    initial.group_chats.push(make_group(
      "g1",
      vec![
        make_msg("m1", "user", "hello", GroupReplyStatus::Done),
        make_msg("m2", "assistant", "world", GroupReplyStatus::Done),
      ],
    ));
    save_store_atomic(&legacy, &initial).unwrap();

    let (storage, store, notice) = AccountStorage::open(&legacy, [9u8; 32]);
    assert!(notice.is_none());
    assert!(storage.error().is_none());
    assert!(dir.0.join("accounts.db").exists());
    assert!(!dir.0.join("accounts.json.bak").exists());
    let db_bytes = fs::read(dir.0.join("accounts.db")).unwrap();
    assert!(!db_bytes.windows(5).any(|w| w == b"hello"));
    assert!(!legacy.exists());
    assert_eq!(store.group_chats.len(), 1);
    assert_eq!(store.group_chats[0].messages.len(), 2);

    drop(storage);
    let (reopened, restored, notice2) = AccountStorage::open(&legacy, [9u8; 32]);
    assert!(notice2.is_none());
    assert!(reopened.error().is_none());
    assert_eq!(restored, store);
  }

  #[test]
  fn sliding_window_history_pagination_and_include_history() {
    let dir = TempDir::new("window");
    let legacy = dir.0.join("accounts.json");
    let (mut storage, mut store, notice) = AccountStorage::open(&legacy, [9u8; 32]);
    assert!(notice.is_none());

    let msgs: Vec<GroupChatMessage> = (0..135)
      .map(|i| make_msg(&format!("m{i}"), "user", &format!("msg-{i}"), GroupReplyStatus::Done))
      .collect();
    store.group_chats.push(make_group("g1", msgs));
    storage.save(&mut store, MessageWrites::All).unwrap();

    assert_eq!(store.group_chats[0].messages.len(), GROUP_WINDOW);
    assert_eq!(store.group_chats[0].messages[0].id, "m15");
    assert_eq!(storage.history_starts().get("group:g1").copied(), Some(15));

    let page = AccountStorage::history(&dir.0, "group:g1", 15, &[9u8; 32]).unwrap();
    assert_eq!(page.len(), 15);
    assert_eq!(page[0].id, "m0");
    assert_eq!(page[14].id, "m14");

    let mut groups_copy = store.group_chats.clone();
    let mut chats_copy: Vec<DirectChatRecord> = Vec::new();
    storage.include_history(&mut groups_copy, &mut chats_copy).unwrap();
    assert_eq!(groups_copy[0].messages.len(), 135);
    assert_eq!(groups_copy[0].messages[0].id, "m0");
    assert_eq!(groups_copy[0].messages[134].id, "m134");
  }

  #[test]
  fn replace_all_purges_cold_rows_of_replaced_owner() {
    let dir = TempDir::new("replace-all");
    let legacy = dir.0.join("accounts.json");
    let (mut storage, mut store, _) = AccountStorage::open(&legacy, [9u8; 32]);
    let msgs: Vec<GroupChatMessage> = (0..135)
      .map(|i| make_msg(&format!("m{i}"), "user", &format!("msg-{i}"), GroupReplyStatus::Done))
      .collect();
    store.group_chats.push(make_group("g1", msgs));
    storage.save(&mut store, MessageWrites::All).unwrap();
    assert_eq!(storage.history_starts().get("group:g1").copied(), Some(15));

    // Restore timpa owner sama dengan isi baru yang lebih sedikit:
    // cold lama (m0..m14) tidak boleh resurrect.
    store.group_chats[0].messages = vec![
      make_msg("r1", "user", "baru", GroupReplyStatus::Done),
      make_msg("r2", "assistant", "balasan", GroupReplyStatus::Done),
    ];
    storage.save(&mut store, MessageWrites::ReplaceAll).unwrap();
    assert_eq!(storage.history_starts().get("group:g1").copied(), None);
    drop(storage);
    let (_reopened, restored, notice) = AccountStorage::open(&legacy, [9u8; 32]);
    assert!(notice.is_none());
    let ids: Vec<&str> = restored.group_chats[0]
      .messages
      .iter()
      .map(|m| m.id.as_str())
      .collect();
    assert_eq!(ids, vec!["r1", "r2"]);
  }

  #[test]
  fn filter_history_deduplicates_already_archived_messages_on_sync() {
    let dir = TempDir::new("dedup");
    let legacy = dir.0.join("accounts.json");
    let (mut storage, mut store, _) = AccountStorage::open(&legacy, [9u8; 32]);

    let msgs: Vec<GroupChatMessage> = (0..130)
      .map(|i| make_msg(&format!("m{i}"), "user", &format!("msg-{i}"), GroupReplyStatus::Done))
      .collect();
    store.group_chats.push(make_group("g1", msgs));
    storage.save(&mut store, MessageWrites::All).unwrap();
    assert_eq!(storage.history_starts().get("group:g1").copied(), Some(10));

    store.group_chats[0]
      .messages
      .insert(0, make_msg("m2", "user", "msg-2", GroupReplyStatus::Done));
    store.group_chats[0]
      .messages
      .push(make_msg("m130", "user", "msg-130", GroupReplyStatus::Done));
    storage.save(&mut store, MessageWrites::All).unwrap();

    assert_eq!(storage.history_starts().get("group:g1").copied(), Some(11));
    assert_eq!(store.group_chats[0].messages.len(), GROUP_WINDOW);
    assert_eq!(store.group_chats[0].messages.last().unwrap().id, "m130");
  }

  #[test]
  fn interrupted_streaming_task_recovers_and_pins_cache_window() {
    let dir = TempDir::new("recover");
    let legacy = dir.0.join("accounts.json");
    let (mut storage, mut store, _) = AccountStorage::open(&legacy, [9u8; 32]);

    let mut msgs: Vec<GroupChatMessage> = (0..130)
      .map(|i| make_msg(&format!("m{i}"), "user", &format!("msg-{i}"), GroupReplyStatus::Done))
      .collect();
    let mut streaming = make_msg("m6", "assistant", "partial", GroupReplyStatus::Streaming);
    streaming.task = Some(Box::new(GroupReplyTask::new("m5", "prompt", GroupTaskKind::CommanderPlan)));
    msgs[6] = streaming;

    store.group_chats.push(make_group("g1", msgs));
    storage.save(&mut store, MessageWrites::All).unwrap();
    drop(storage);

    let (reopened, restored, notice) = AccountStorage::open(&legacy, [9u8; 32]);
    assert!(notice.is_none());
    assert_eq!(reopened.history_starts().get("group:g1").copied(), Some(5));
    let recovered = restored.group_chats[0]
      .messages
      .iter()
      .find(|m| m.id == "m6")
      .expect("streaming task should remain in live window");
    assert_eq!(recovered.status, GroupReplyStatus::Error);
    assert!(recovered.task.as_ref().unwrap().submission_unconfirmed);
  }

  #[test]
  fn find_sync_blob_sha256_locates_media_in_cold_history() {
    let dir = TempDir::new("cold-media");
    let legacy = dir.0.join("accounts.json");
    let (mut storage, mut store, _) = AccountStorage::open(&legacy, [9u8; 32]);

    let mut msgs: Vec<GroupChatMessage> = (0..130)
      .map(|i| make_msg(&format!("m{i}"), "user", &format!("msg-{i}"), GroupReplyStatus::Done))
      .collect();
    msgs[0].media.push(GroupMediaAttachment {
      kind: "image".to_string(),
      url: "https://example.invalid/a.png".to_string(),
      mime_type: Some("image/png".to_string()),
      name: Some("a.png".to_string()),
      local_path: Some("cold_shot_1.png".to_string()),
      text_preview: None,
      size_bytes: Some(1024),
      sync_blob_sha256: Some("deadbeef1234".to_string()),
    });
    store.group_chats.push(make_group("g1", msgs));
    storage.save(&mut store, MessageWrites::All).unwrap();

    assert!(store.group_chats[0].messages.iter().all(|m| m.id != "m0"));
    assert_eq!(
      storage.find_sync_blob_sha256("cold_shot_1.png").as_deref(),
      Some("deadbeef1234")
    );
    assert!(storage.find_sync_blob_sha256("missing.png").is_none());
  }

  #[test]
  fn corrupt_database_stops_writes_and_reports_error() {
    let dir = TempDir::new("corrupt");
    let legacy = dir.0.join("accounts.json");
    fs::write(dir.0.join("accounts.db"), b"not-a-sqlite-file").unwrap();
    fs::write(dir.0.join("accounts.json.bak"), b"{}").unwrap();

    let (mut storage, mut store, notice) = AccountStorage::open(&legacy, [9u8; 32]);
    assert!(notice.is_some());
    assert!(storage.error().is_some());
    assert!(storage.save(&mut store, MessageWrites::All).is_err());
  }

  #[test]
  fn single_message_fast_path_persists_updates_task_removal_and_falls_back_for_new_messages() {
    let dir = TempDir::new("single-fast-path");
    let legacy = dir.0.join("accounts.json");
    let (mut storage, mut store, _) = AccountStorage::open(&legacy, [9u8; 32]);

    let mut m1 = make_msg("m1", "assistant", "draft", GroupReplyStatus::Streaming);
    m1.task = Some(Box::new(GroupReplyTask::new("m0", "prompt", GroupTaskKind::Reply)));
    let msgs = vec![
      make_msg("m0", "user", "hi", GroupReplyStatus::Done),
      m1,
    ];
    store.group_chats.push(make_group("g1", msgs));
    storage.save(&mut store, MessageWrites::All).unwrap();

    // Update existing message content, status, and task via fast path
    {
      let msg = &mut store.group_chats[0].messages[1];
      msg.content = "updated content".to_string();
      msg.task.as_mut().unwrap().submission_unconfirmed = true;
    }
    storage.save(&mut store, MessageWrites::Only("m1")).unwrap();

    // Clear task and mark Done via fast path
    {
      let msg = &mut store.group_chats[0].messages[1];
      msg.content = "final-reply-rahasia-xyz".to_string();
      msg.status = GroupReplyStatus::Done;
      msg.task = None;
    }
    storage.save(&mut store, MessageWrites::Only("m1")).unwrap();

    // Newly pushed message not yet in index falls back cleanly to full save
    store.group_chats[0]
      .messages
      .push(make_msg("m2", "user", "follow-up", GroupReplyStatus::Done));
    storage.save(&mut store, MessageWrites::Only("m2")).unwrap();

    drop(storage);
    for name in ["accounts.db", "accounts.db-wal"] {
      if let Ok(bytes) = fs::read(dir.0.join(name)) {
        assert!(
          !bytes.windows(24).any(|w| w == b"final-reply-rahasia-xyz"),
          "plaintext fast-path bocor di {name}"
        );
      }
    }
    let (_, restored, notice) = AccountStorage::open(&legacy, [9u8; 32]);
    assert!(notice.is_none());
    let restored_msgs = &restored.group_chats[0].messages;
    assert_eq!(restored_msgs.len(), 3);
    assert_eq!(restored_msgs[1].content, "final-reply-rahasia-xyz");
    assert_eq!(restored_msgs[1].status, GroupReplyStatus::Done);
    assert!(restored_msgs[1].task.is_none());
    assert_eq!(restored_msgs[2].id, "m2");
  }

  #[test]
  fn schema1_plaintext_payloads_migrate_to_encrypted() {
    let dir = TempDir::new("schema1");
    let legacy = dir.0.join("accounts.json");
    {
      let (mut storage, mut store, _) = AccountStorage::open(&legacy, [9u8; 32]);
      store.group_chats.push(make_group(
        "g1",
        vec![make_msg("m1", "user", "rahasia-schema1", GroupReplyStatus::Done)],
      ));
      storage.save(&mut store, MessageWrites::All).unwrap();
    }
    // Turunkan ke skema 1 plaintext seperti database Tahap 2.
    {
      let connection = Connection::open(dir.0.join("accounts.db")).unwrap();
      let rows: Vec<(String, String, String)> = {
        let mut statement = connection
          .prepare("SELECT owner,id,payload FROM messages")
          .unwrap();
        statement
          .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
          })
          .unwrap()
          .collect::<rusqlite::Result<_>>()
          .unwrap()
      };
      for (owner, id, payload) in rows {
        let plain = crate::secure::decrypt_text_aad(&[9u8; 32], &row_aad("messages", &owner, &id), &payload).unwrap();
        connection
          .execute(
            "UPDATE messages SET payload=?1 WHERE owner=?2 AND id=?3",
            params![plain, owner, id],
          )
          .unwrap();
      }
      connection.pragma_update(None, "user_version", 1).unwrap();
    }
    let (storage, store, notice) = AccountStorage::open(&legacy, [9u8; 32]);
    assert!(notice.is_none());
    assert!(storage.error().is_none());
    assert_eq!(store.group_chats[0].messages[0].content, "rahasia-schema1");
    drop(storage);
    let db_bytes = fs::read(dir.0.join("accounts.db")).unwrap();
    assert!(!db_bytes.windows(15).any(|w| w == b"rahasia-schema1"));
  }

  #[test]
  fn schema2_plaintext_message_rows_reencrypt_on_open() {
    // Baris plaintext peninggalan fast-path lama (skema tetap 2)
    // dienkripsi ulang saat database dibuka, isi tetap terbaca.
    let dir = TempDir::new("schema2-plain");
    let legacy = dir.0.join("accounts.json");
    {
      let (mut storage, mut store, _) = AccountStorage::open(&legacy, [9u8; 32]);
      store.group_chats.push(make_group(
        "g1",
        vec![make_msg("m1", "user", "rahasia-schema2", GroupReplyStatus::Done)],
      ));
      storage.save(&mut store, MessageWrites::All).unwrap();
    }
    {
      let connection = Connection::open(dir.0.join("accounts.db")).unwrap();
      let payload: String = connection
        .query_row("SELECT payload FROM messages WHERE id='m1'", [], |row| row.get(0))
        .unwrap();
      let plain = crate::secure::decrypt_text_aad(&[9u8; 32], &row_aad("messages", "group:g1", "m1"), &payload).unwrap();
      connection
        .execute("UPDATE messages SET payload=?1 WHERE id='m1'", params![plain])
        .unwrap();
    }
    let (storage, store, notice) = AccountStorage::open(&legacy, [9u8; 32]);
    assert!(notice.is_none());
    assert_eq!(store.group_chats[0].messages[0].content, "rahasia-schema2");
    drop(storage);
    for name in ["accounts.db", "accounts.db-wal"] {
      if let Ok(bytes) = fs::read(dir.0.join(name)) {
        assert!(!bytes.windows(15).any(|w| w == b"rahasia-schema2"), "{name}");
      }
    }
  }
}
