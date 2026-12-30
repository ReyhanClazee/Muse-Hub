use crate::storage::AccountKey;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommanderWorker {
  pub key: AccountKey,
  pub slot: String,
  pub alias: String,
  pub provider_short: String,
  pub display_tag: String,
  pub role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommanderDispatch {
  pub target_member: AccountKey,
  pub target_slot: String,
  pub target_alias: String,
  pub target_display_tag: String,
  pub instruction: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommanderPlan {
  Dispatch {
    summary: String,
    tasks: Vec<CommanderDispatch>,
    /// Baris dispatch yang tidak dijalankan (anggota tak dikenal/ambigu,
    /// tugas kosong, melebihi cap). Wajib ditampilkan ke pengguna,
    /// tidak boleh dibuang diam-diam.
    rejected: Vec<String>,
  },
  FinalAnswer(String),
}

#[derive(Debug, Deserialize)]
struct DispatchEnvelope {
  #[serde(default)]
  summary: Option<String>,
  tasks: Vec<DispatchItem>,
}

#[derive(Debug, Deserialize)]
struct DispatchItem {
  #[serde(default, alias = "target", alias = "name")]
  member: String,
  #[serde(default, alias = "instruction", alias = "prompt")]
  task: String,
}

const MAX_DISPATCHES_PER_ROUND: usize = 6;

pub fn slot_label(index: usize) -> String {
  if index < 26 {
    ((b'A' + index as u8) as char).to_string()
  } else {
    format!("M{}", index + 1)
  }
}

pub fn build_commander_system_instruction(
  round: u8,
  max_rounds: u8,
  user_goal: &str,
  workers: &[CommanderWorker],
) -> String {
  let goal_trim = user_goal.trim();
  if workers.is_empty() {
    return goal_trim.to_string();
  }

  let first_slot = workers[0].slot.as_str();

  let worker_tag = |w: &CommanderWorker| -> String {
    let tag = w.display_tag.trim().trim_start_matches('@');
    if !tag.is_empty() {
      return tag.to_string();
    }
    let alias = w.alias.trim();
    if !alias.is_empty() {
      alias.to_string()
    } else {
      w.provider_short.trim().to_string()
    }
  };

  let first_tag = worker_tag(&workers[0]);
  let example_lines = if workers.len() >= 2 {
    let second_tag = worker_tag(&workers[1]);
    format!(
      "@{first_tag}: 给 {first_tag} 的具体分工内容与产出要求\n@{second_tag}: 给 {second_tag} 的具体分工内容与产出要求"
    )
  } else {
    format!("@{first_tag}: 给 {first_tag} 的具体分工内容与产出要求")
  };

  let roster = workers
    .iter()
    .map(|w| {
      let tag = worker_tag(w);
      match w.role.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => format!("- @{tag}（分工：{r}）"),
        None => format!("- @{tag}"),
      }
    })
    .collect::<Vec<_>>()
    .join("\n");

  format!(
    "请担任本次协作的任务统筹（第 {round}/{max_rounds} 轮），根据下方目标为团队成员拆解并分配并行子任务。\n\n用户目标：\n{goal_trim}\n\n可分配的协作者：\n{roster}\n\n执行规则：\n1. 这一步请重点做好拆解与分工，不要代替协作者直接把最终成品全部写完。\n2. 请按下面格式为每位被分配任务的协作者单独写一行指令（请原样保留 @ 后的完整成员标识，不要改用 A/B 等字母代号）：\n{example_lines}\n3. 仅当用户只是纯打招呼（例如「你好」）而没有任何实质任务时，才直接简短回复。\n4. 不要自行访问外部链接或向用户弹出交互确认卡，直接拆解任务并按格式分配即可。"
  )
}

pub fn build_worker_task_instruction(
  _commander_alias: &str,
  user_goal: &str,
  subtask: &str,
) -> String {
  let goal_clip: String = user_goal.trim().chars().take(1200).collect();
  let task_clip: String = subtask.trim().chars().take(3000).collect();
  format!(
    "整体目标：\n{goal_clip}\n\n你负责的专项子任务：\n{task_clip}\n\n请专注完成你的子任务并给出清晰、完整的结果。不要向用户弹出交互确认卡或选择题；遇到需要登录、付费或受限拦截的网站请直接跳过并如实记录现状，直接输出最终整理结果。"
  )
}

fn is_url_stop_char(ch: char) -> bool {
  ch.is_whitespace()
    || matches!(
      ch,
      '<' | '>'
        | '"'
        | '\''
        | '`'
        | '，'
        | '。'
        | '；'
        | '：'
        | '！'
        | '？'
        | '、'
        | '（'
        | '）'
        | '「'
        | '」'
        | '『'
        | '』'
        | '《'
        | '》'
        | '【'
        | '】'
    )
}

fn trim_bare_url_tail(raw: &str) -> (&str, &str) {
  let mut end = raw.len();
  while end > 0 {
    let ch = raw[..end].chars().next_back().unwrap();
    if matches!(ch, ',' | '.' | ';' | ':' | '!' | '?') {
      end -= ch.len_utf8();
      continue;
    }
    if ch == ')' {
      let opens = raw[..end].matches('(').count();
      let closes = raw[..end].matches(')').count();
      if closes > opens {
        end -= 1;
        continue;
      }
    }
    if ch == ']' {
      let opens = raw[..end].matches('[').count();
      let closes = raw[..end].matches(']').count();
      if closes > opens {
        end -= 1;
        continue;
      }
    }
    break;
  }
  (&raw[..end], &raw[end..])
}

pub fn neutralize_links_for_commander(raw: &str) -> String {
  let mut out = String::with_capacity(raw.len() + 32);
  let mut i = 0usize;
  let bytes = raw.as_bytes();
  let len = bytes.len();

  while i < len {
    if raw[i..].starts_with("```") {
      out.push_str("```");
      i += 3;
      if let Some(rel) = raw[i..].find("```") {
        out.push_str(&raw[i..i + rel + 3]);
        i += rel + 3;
      } else {
        out.push_str(&raw[i..]);
        break;
      }
      continue;
    }

    if bytes[i] == b'`' {
      out.push('`');
      i += 1;
      if let Some(rel) = raw[i..].find('`') {
        out.push_str(&raw[i..i + rel + 1]);
        i += rel + 1;
      } else {
        out.push_str(&raw[i..]);
        break;
      }
      continue;
    }

    if bytes[i] == b'[' {
      if let Some(close_bracket_rel) = raw[i + 1..].find(']') {
        let label = &raw[i + 1..i + 1 + close_bracket_rel];
        let after_bracket = i + 1 + close_bracket_rel + 1;
        if !label.contains('\n') && raw[after_bracket..].starts_with('(') {
          let url_start = after_bracket + 1;
          let rest = &raw[url_start..];
          if rest.starts_with("https://") || rest.starts_with("http://") {
            let mut paren_depth = 1usize;
            let mut url_end = None;
            for (rel_idx, ch) in rest.char_indices() {
              if ch.is_whitespace() || ch == '\n' {
                break;
              }
              if ch == '(' {
                paren_depth += 1;
              } else if ch == ')' {
                paren_depth -= 1;
                if paren_depth == 0 {
                  url_end = Some(rel_idx);
                  break;
                }
              }
            }
            if let Some(end_rel) = url_end {
              let url = &rest[..end_rel];
              let label_trim = label.trim();
              if label_trim.is_empty() {
                out.push('`');
                out.push_str(url);
                out.push('`');
              } else {
                out.push_str(label_trim);
                out.push_str("（`");
                out.push_str(url);
                out.push_str("`）");
              }
              i = url_start + end_rel + 1;
              continue;
            }
          }
        }
      }
    }

    if raw[i..].starts_with("https://") || raw[i..].starts_with("http://") {
      let rest = &raw[i..];
      let mut stop_rel = rest.len();
      for (rel_idx, ch) in rest.char_indices() {
        if is_url_stop_char(ch) {
          stop_rel = rel_idx;
          break;
        }
      }
      let (url, tail) = trim_bare_url_tail(&rest[..stop_rel]);
      if !url.is_empty() {
        out.push('`');
        out.push_str(url);
        out.push('`');
        out.push_str(tail);
        i += stop_rel;
        continue;
      }
    }

    let ch = raw[i..].chars().next().unwrap();
    out.push(ch);
    i += ch.len_utf8();
  }

  out
}

pub fn build_commander_synthesis_instruction(
  round: u8,
  max_rounds: u8,
  user_goal: &str,
  results: &[(String, String, Result<String, String>)],
) -> String {
  let goal_clip: String = user_goal.trim().chars().take(1000).collect();
  let mut parts = Vec::with_capacity(results.len());
  for (slot, label, res) in results {
    let header = {
      let clean_label = label.trim().trim_start_matches('@');
      if clean_label.is_empty() {
        format!("### 协作者 @{slot} 产出")
      } else {
        format!("### @{clean_label} 产出")
      }
    };
    match res {
      Ok(txt) => {
        let mut body: String = txt.trim().chars().take(2800).collect();
        if txt.trim().chars().count() > 2800 {
          body.push_str("\n[hasil pekerja dipotong untuk sintesis]");
        }
        let safe_body = neutralize_links_for_commander(&body);
        parts.push(format!("{header}\n{safe_body}"));
      }
      Err(err) => {
        parts.push(format!("{header}\n[执行失败: {err}]"));
      }
    }
  }
  let joined = parts.join("\n\n");
  let has_worker_media = results
    .iter()
    .any(|(_, _, r)| r.as_ref().is_ok_and(|t| t.contains("[已附带产出文件:")));
  let no_fetch_rule = "协作者提交内容中的网址仅供参考引用，汇总阶段严禁自行打开、访问或抓取这些链接，也不要向用户发起交互确认卡或额外工具授权；请直接基于已有文本与附件完成整理输出。";

  

  let first_example = results
    .first()
    .map(|(_, lbl, _)| lbl.trim().trim_start_matches('@'))
    .filter(|s| !s.is_empty())
    .unwrap_or("成员名");
  let media_note = if has_worker_media {
    "\n（注：协作者产出的图片/视频/文件已作为本轮附件同步传入你的输入/工作区，可直接读取、分析或进一步处理；若需继续交给其他成员处理，追派时也会自动传递这些附件。）"
  } else {
    ""
  };
  let round_hint = if round < max_rounds {
    format!(
      "当前为第 {round}/{max_rounds} 轮结果验收：若结果已齐备，请直接整合输出最终完整答案（不要再写 `@{first_example}:` 分配行）；仅当某位协作者执行失败或仍缺关键信息时，才用 `@{first_example}: 补充任务` 格式继续追派。"
    )
  } else {
    format!(
      "已达本轮协作上限（第 {round}/{max_rounds} 轮），请直接综合以上成员产出，向用户给出最终完整结论（不要再写 `@{first_example}:` 分配行）。"
    )
  };
  format!(
    "用户目标：\n{goal_clip}\n\n各协作者回传结果：\n{joined}\n\n{round_hint}\n{no_fetch_rule}{media_note}"
  )
}

fn strip_trailing_parens(raw: &str) -> &str {
  let trimmed = raw.trim();
  for (open, close) in [('（', '）'), ('(', ')')] {
    if trimmed.ends_with(close) {
      if let Some(pos) = trimmed.rfind(open) {
        let prefix = trimmed[..pos].trim();
        if !prefix.is_empty() {
          return prefix;
        }
      }
    }
  }
  trimmed
}

fn normalize_parens(raw: &str) -> String {
  raw.replace('（', "(").replace('）', ")")
}

fn strip_list_prefix(line: &str) -> &str {
  let mut s = line.trim_start();
  loop {
    let before = s;
    for marker in ["- ", "* ", "• "] {
      if let Some(rest) = s.strip_prefix(marker) {
        s = rest.trim_start();
      }
    }
    let digit_len = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len > 0 && digit_len <= 2 {
      let after_digits = &s[digit_len..];
      if let Some(rest) = after_digits
        .strip_prefix('.')
        .or_else(|| after_digits.strip_prefix(')'))
        .or_else(|| after_digits.strip_prefix('、'))
      {
        if !rest.is_empty() {
          s = rest.trim_start();
        }
      }
    }
    if s == before {
      break;
    }
  }
  s
}

fn match_worker<'a>(
  raw_name: &str,
  workers: &'a [CommanderWorker],
  commander_key: &AccountKey,
  allow_bare_slot: bool,
) -> Option<&'a CommanderWorker> {
  let trimmed = raw_name
    .trim()
    .trim_matches(['*', '_', '`'])
    .trim();
  if trimmed.is_empty() {
    return None;
  }

  let has_at = trimmed.starts_with('@');
  let clean = trimmed.trim_start_matches('@').trim();
  if clean.is_empty() {
    return None;
  }

  let norm_clean = normalize_parens(clean);
  let tag_matches: Vec<&CommanderWorker> = workers
    .iter()
    .filter(|w| {
      if w.key == *commander_key {
        return false;
      }
      let tag = w.display_tag.trim().trim_start_matches('@');
      !tag.is_empty()
        && (tag.eq_ignore_ascii_case(clean)
          || normalize_parens(tag).eq_ignore_ascii_case(&norm_clean))
    })
    .collect();
  if tag_matches.len() == 1 {
    return Some(tag_matches[0]);
  }
  if tag_matches.len() > 1 {
    return None;
  }

  let base_candidate = strip_trailing_parens(clean);
  let slot_candidate = if let Some(rest) = base_candidate.strip_prefix("协作者") {
    Some(rest.trim())
  } else if has_at || allow_bare_slot {
    Some(base_candidate)
  } else {
    None
  };

  // 1. Unique slot match (e.g. @A, 协作者A, @协作者A, or bare A when allow_bare_slot=true)
  if let Some(slot_cand) = slot_candidate {
    if !slot_cand.is_empty() {
      if let Some(found) = workers
        .iter()
        .find(|w| w.key != *commander_key && w.slot.eq_ignore_ascii_case(slot_cand))
      {
        return Some(found);
      }
    }
  }

  // 2. Exact alias match; alias duplikat ambigu, wajib tag disambiguasi.
  let alias_matches: Vec<&CommanderWorker> = workers
    .iter()
    .filter(|w| {
      w.key != *commander_key
        && (w.alias.trim().eq_ignore_ascii_case(clean)
          || w.alias.trim().eq_ignore_ascii_case(base_candidate))
    })
    .collect();
  if alias_matches.len() == 1 {
    return Some(alias_matches[0]);
  }
  if alias_matches.len() > 1 {
    return None;
  }

  // 3. Unique prefix match (e.g. role name before "·" or partial unique prefix)
  let lower = base_candidate.to_ascii_lowercase();
  if lower.chars().count() >= 2 {
    let prefix_matches: Vec<&CommanderWorker> = workers
      .iter()
      .filter(|w| {
        if w.key == *commander_key {
          return false;
        }
        let a_trim = w.alias.trim();
        let a_low = a_trim.to_ascii_lowercase();
        !a_low.is_empty() && a_low.starts_with(&lower)
      })
      .collect();
    if prefix_matches.len() == 1 {
      return Some(prefix_matches[0]);
    }
  }
  None
}

fn parse_directive_line<'a>(
  raw_line: &str,
  workers: &'a [CommanderWorker],
  commander_key: &AccountKey,
) -> Option<Result<(&'a CommanderWorker, String), String>> {
  let after_list = strip_list_prefix(raw_line);
  // Baris diawali backtick adalah contoh inline-code, bukan dispatch.
  if after_list.trim_start().starts_with('`') {
    return None;
  }
  let s = after_list.trim_start_matches(['*', '_']).trim_start();
  if !(s.starts_with('@') || s.starts_with("协作者")) {
    return None;
  }

  let (colon_pos, colon_len) = match (s.find(':'), s.find('：')) {
    (Some(a), Some(b)) => {
      if a < b {
        (a, 1)
      } else {
        (b, '：'.len_utf8())
      }
    }
    (Some(a), None) => (a, 1),
    (None, Some(b)) => (b, '：'.len_utf8()),
    (None, None) => return None,
  };

  let before = s[..colon_pos].trim().trim_end_matches(['*', '_', '`']).trim();
  if before.is_empty()
    || before.chars().count() > 96
    || before.contains(['。', '！', '？', '，', ','])
  {
    return None;
  }

  let after = s[colon_pos + colon_len..]
    .trim_start_matches(['*', '_'])
    .trim();
  let Some(worker) = match_worker(before, workers, commander_key, false) else {
    return Some(Err(format!(
      "dispatch ke {before} tidak dijalankan: anggota tidak dikenal, ambigu, atau bukan pekerja ronde ini"
    )));
  };
  if after.is_empty() {
    return Some(Err(format!(
      "dispatch ke {before} tidak dijalankan: tugas kosong"
    )));
  }
  Some(Ok((worker, after.to_string())))
}

fn extract_dispatch_fenced_block(reply: &str) -> Option<(&str, &str)> {
  let mut fenced: Vec<(usize, String, &str)> = Vec::new();
  let mut offset = 0usize;
  while let Some(rel_start) = reply[offset..].find("```") {
    let start = offset + rel_start;
    let after_open = &reply[start + 3..];
    let Some(nl) = after_open.find('\n') else {
      break;
    };
    let lang = after_open[..nl].trim().to_ascii_lowercase();
    let body_offset = start + 3 + nl + 1;
    let Some(rel_end) = reply[body_offset..].find("```") else {
      break;
    };
    let block = reply[body_offset..body_offset + rel_end].trim();
    fenced.push((start, lang, block));
    offset = body_offset + rel_end + 3;
  }

  for target_lang in ["dispatch"] {
    for (pos, lang, block) in fenced.iter().rev() {
      if lang == target_lang && serde_json::from_str::<DispatchEnvelope>(block).is_ok() {
        return Some((reply[..*pos].trim(), *block));
      }
    }
  }
  None
}

/// Tugas kedua untuk anggota sama digabung, bukan dibuang; melebihi cap
/// masuk daftar rejected agar terlihat pengguna.
fn push_dispatch(
  tasks: &mut Vec<CommanderDispatch>,
  rejected: &mut Vec<String>,
  worker: &CommanderWorker,
  instruction: String,
) {
  if let Some(existing) = tasks.iter_mut().find(|t| t.target_member == worker.key) {
    existing.instruction.push('\n');
    existing.instruction.push_str(&instruction);
    return;
  }
  if tasks.len() >= MAX_DISPATCHES_PER_ROUND {
    rejected.push(format!(
      "dispatch ke {} tidak dijalankan: melebihi batas {MAX_DISPATCHES_PER_ROUND} tugas per ronde",
      worker.display_tag
    ));
    return;
  }
  tasks.push(CommanderDispatch {
    target_member: worker.key.clone(),
    target_slot: worker.slot.clone(),
    target_alias: worker.alias.clone(),
    target_display_tag: worker.display_tag.clone(),
    instruction,
  });
}

pub fn parse_commander_plan(
  reply: &str,
  workers: &[CommanderWorker],
  commander_key: &AccountKey,
) -> CommanderPlan {
  let trimmed = reply.trim();
  if trimmed.is_empty() {
    return CommanderPlan::FinalAnswer(String::new());
  }

  let mut tasks: Vec<CommanderDispatch> = Vec::new();
  let mut rejected: Vec<String> = Vec::new();

  // Strategy 1: Structured JSON ```dispatch``` / ```json``` block
  if let Some((lead_text, json_block)) = extract_dispatch_fenced_block(trimmed) {
    if let Ok(env) = serde_json::from_str::<DispatchEnvelope>(json_block) {
      for item in env.tasks {
        let inst = item.task.trim().to_string();
        if inst.is_empty() {
          rejected.push(format!(
            "dispatch ke {} tidak dijalankan: tugas kosong",
            item.member.trim()
          ));
          continue;
        }
        match match_worker(&item.member, workers, commander_key, true) {
          Some(w) => push_dispatch(&mut tasks, &mut rejected, w, inst),
          None => rejected.push(format!(
            "dispatch ke {} tidak dijalankan: anggota tidak dikenal, ambigu, atau bukan pekerja ronde ini",
            item.member.trim()
          )),
        }
      }
      if !tasks.is_empty() {
        let summary = env
          .summary
          .as_deref()
          .map(str::trim)
          .filter(|s| !s.is_empty())
          .unwrap_or(lead_text)
          .to_string();
        return CommanderPlan::Dispatch { summary, tasks, rejected };
      }
      if !rejected.is_empty() {
        return CommanderPlan::FinalAnswer(format!(
          "{trimmed}\n\n[Dispatch tidak dijalankan]\n{}",
          rejected.join("\n")
        ));
      }
    }
  }

  // Strategy 2: Inline slot / collaborator / alias directives (including markdown & multi-line continuation)
  let mut summary_lines: Vec<String> = Vec::new();
  let mut active_directive_open = false;
  let mut in_code_fence = false;
  let mut in_example = false;

  for line in trimmed.lines() {
    let l = line.trim();
    if l.starts_with("```") {
      in_code_fence = !in_code_fence;
      active_directive_open = false;
      summary_lines.push(l.to_string());
      continue;
    }
    if in_code_fence {
      summary_lines.push(line.to_string());
      continue;
    }
    if l.is_empty() {
      active_directive_open = false;
      in_example = false;
      continue;
    }
    let lower = l.to_ascii_lowercase();
    if lower.contains("contoh") || lower.contains("example") || l.contains("示例") || l.contains("例如") {
      in_example = true;
      active_directive_open = false;
      summary_lines.push(l.to_string());
      continue;
    }
    if l.starts_with('>') {
      // Kutipan bukan dispatch.
      active_directive_open = false;
      summary_lines.push(l.to_string());
      continue;
    }

    if !in_example {
      if let Some(directive) = parse_directive_line(l, workers, commander_key) {
        active_directive_open = false;
        match directive {
          Ok((w, body)) => {
            let before = tasks.len();
            push_dispatch(&mut tasks, &mut rejected, w, body);
            active_directive_open = tasks.len() > before
              || tasks.iter().any(|t| t.target_member == w.key);
          }
          Err(reason) => rejected.push(reason),
        }
        continue;
      }
    }

    if active_directive_open {
      if let Some(last) = tasks.last_mut() {
        if last.instruction.is_empty() {
          last.instruction.push_str(l);
        } else {
          last.instruction.push('\n');
          last.instruction.push_str(l);
        }
        continue;
      }
    }

    summary_lines.push(l.to_string());
  }

  if !tasks.is_empty() {
    return CommanderPlan::Dispatch {
      summary: summary_lines.join("\n"),
      tasks,
      rejected,
    };
  }
  if !rejected.is_empty() {
    return CommanderPlan::FinalAnswer(format!(
      "{trimmed}\n\n[Dispatch tidak dijalankan]\n{}",
      rejected.join("\n")
    ));
  }

  CommanderPlan::FinalAnswer(trimmed.to_string())
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::providers::ProviderId;

  fn worker(uuid: &str, slot: &str, alias: &str) -> CommanderWorker {
    CommanderWorker {
      key: AccountKey { provider_id: ProviderId::muse(), uuid: uuid.to_string() },
      slot: slot.to_string(),
      alias: alias.to_string(),
      provider_short: "Muse".to_string(),
      display_tag: alias.to_string(),
      role: None,
    }
  }

  #[test]
  fn example_and_unknown_dispatches_are_not_executed_or_dropped_silently() {
    let cmd = AccountKey { provider_id: ProviderId::muse(), uuid: "cmd".to_string() };
    let workers = vec![worker("w1", "A", "Budi"), worker("w2", "B", "Budi")];
    // Contoh dalam code fence / inline code tidak dieksekusi.
    let plan = parse_commander_plan("Contoh:\n```\n@Budi: tugas contoh\n```\n`@Budi: contoh lain`", &workers, &cmd);
    assert!(matches!(plan, CommanderPlan::FinalAnswer(_)));
    // Alias duplikat ambigu + anggota tak dikenal: ditolak terlihat.
    let plan = parse_commander_plan("@Budi: kerjakan\n@Hantu: kerjakan juga", &workers, &cmd);
    match plan {
      CommanderPlan::FinalAnswer(text) => assert!(text.contains("tidak dijalankan")),
      _ => panic!("dispatch ambigu/tak dikenal tidak boleh dieksekusi"),
    }
  }
}
