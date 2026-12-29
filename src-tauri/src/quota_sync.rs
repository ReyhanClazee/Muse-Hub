// Logika murni sinkronisasi kuota: placeholder tidak pernah menimpa
// data valid, data kosong/gagal tidak menghapus data terakhir, dan
// hasil sinkron dibedakan sukses/sebagian/gagal/kosong/timeout.
// Diuji standalone: rustc --test src-tauri/src/quota_sync.rs

#[derive(Debug, Clone, PartialEq)]
pub struct QuotaFields<D> {
  pub text: Option<String>,
  pub percent: Option<u8>,
  pub detail: Option<D>,
  pub synced_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuotaIncoming<D> {
  pub text: Option<String>,
  pub percent: Option<u8>,
  pub detail: Option<D>,
}

pub fn is_quota_placeholder(text: &str) -> bool {
  matches!(
    text.trim(),
    "额度充足" | "正在同步额度…" | "Kuota cukup" | "Menyinkronkan kuota…"
  )
}

/// Data masuk dianggap valid hanya bila ada persen, detail, atau teks
/// nyata (bukan placeholder loading). "Kuota cukup" sendirian tanpa
/// persen/detail adalah placeholder, bukan bukti sinkron berhasil.
pub fn quota_incoming_valid<D>(incoming: &QuotaIncoming<D>) -> bool {
  incoming.percent.is_some()
    || incoming.detail.is_some()
    || incoming
      .text
      .as_deref()
      .is_some_and(|t| !t.trim().is_empty() && t.trim().len() <= 60 && !is_quota_placeholder(t))
}

/// Terapkan data kuota masuk ke state tersimpan. Mengembalikan true
/// bila state berubah. Aturan:
/// - masuk kosong/placeholder: state valid lama dipertahankan apa
///   adanya; placeholder lama dibersihkan agar tidak tampil loading
///   selamanya.
/// - masuk valid: teks/persen/detail yang ada diperbarui, yang tidak
///   ada (None) tidak menghapus nilai lama; waktu sinkron dicatat.
pub fn apply_quota<D: PartialEq>(
  state: &mut QuotaFields<D>,
  incoming: QuotaIncoming<D>,
  now_ms: u64,
) -> bool {
  if !quota_incoming_valid(&incoming) {
    if state
      .text
      .as_deref()
      .is_some_and(is_quota_placeholder)
      && state.percent.is_none()
      && state.detail.is_none()
    {
      state.text = None;
      return true;
    }
    return false;
  }
  let mut changed = false;
  if let Some(detail) = incoming.detail {
    if state.detail.as_ref() != Some(&detail) {
      state.detail = Some(detail);
      changed = true;
    }
  }
  if let Some(text) = incoming.text {
    let cleaned = text.trim();
    if !cleaned.is_empty() && cleaned.len() <= 60 && !is_quota_placeholder(cleaned) {
      if state.text.as_deref() != Some(cleaned) {
        state.text = Some(cleaned.to_string());
        changed = true;
      }
    }
  }
  if let Some(percent) = incoming.percent {
    if state.percent != Some(percent) {
      state.percent = Some(percent);
      changed = true;
    }
  }
  // Sinkron valid tercatat walau nilainya sama, tetapi probe berkala
  // tidak boleh memicu persist/emit terus: waktu hanya maju bila
  // nilai berubah atau sudah lewat 60 detik.
  let stale = state
    .synced_at_ms
    .is_none_or(|t| now_ms.saturating_sub(t) >= 60_000);
  if changed || stale {
    if state.synced_at_ms != Some(now_ms) {
      state.synced_at_ms = Some(now_ms);
      changed = true;
    }
  }
  changed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaSyncOutcome {
  /// Semua akun terhubung berhasil disinkronkan.
  Success,
  /// Sebagian berhasil, sebagian gagal/kosong.
  Partial,
  /// Ada akun terhubung tetapi tidak ada yang berhasil.
  Failed,
  /// Tidak ada akun terhubung yang bisa disinkronkan.
  Empty,
  /// Sinkronisasi lain masih berjalan melewati batas tunggu.
  Timeout,
}

pub fn quota_sync_outcome(attempted: usize, succeeded: usize, timed_out: bool) -> QuotaSyncOutcome {
  if timed_out {
    return QuotaSyncOutcome::Timeout;
  }
  match (attempted, succeeded) {
    (0, _) => QuotaSyncOutcome::Empty,
    (a, s) if s >= a => QuotaSyncOutcome::Success,
    (_, 0) => QuotaSyncOutcome::Failed,
    _ => QuotaSyncOutcome::Partial,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn state(text: Option<&str>, percent: Option<u8>) -> QuotaFields<&'static str> {
    QuotaFields {
      text: text.map(ToString::to_string),
      percent,
      detail: None,
      synced_at_ms: None,
    }
  }
  fn incoming(
    text: Option<&str>,
    percent: Option<u8>,
  ) -> QuotaIncoming<&'static str> {
    QuotaIncoming {
      text: text.map(ToString::to_string),
      percent,
      detail: None,
    }
  }

  #[test]
  fn sukses_menyimpan_persen_dan_waktu() {
    let mut s = state(None, None);
    assert!(apply_quota(&mut s, incoming(Some("已使用 12%"), Some(88)), 1_000));
    assert_eq!(s.percent, Some(88));
    assert_eq!(s.synced_at_ms, Some(1_000));
    // Nilai sama dalam 60 detik: tidak berubah (anti loop probe).
    assert!(!apply_quota(&mut s, incoming(Some("已使用 12%"), Some(88)), 2_000));
    assert_eq!(s.synced_at_ms, Some(1_000));
    // Lewat 60 detik waktu sinkron maju lagi.
    assert!(apply_quota(&mut s, incoming(Some("已使用 12%"), Some(88)), 62_000));
    assert_eq!(s.synced_at_ms, Some(62_000));
  }

  #[test]
  fn kosong_dan_placeholder_tidak_menghapus_data_terakhir() {
    let mut s = state(Some("已使用 12%"), Some(88));
    s.synced_at_ms = Some(1_000);
    assert!(!apply_quota(&mut s, incoming(None, None), 2_000));
    assert!(!apply_quota(
      &mut s,
      incoming(Some("Menyinkronkan kuota…"), None),
      3_000
    ));
    assert_eq!(s.percent, Some(88));
    assert_eq!(s.synced_at_ms, Some(1_000));
    // Teks nyata tanpa persen tidak menull persen lama.
    assert!(apply_quota(&mut s, incoming(Some("已使用 20%"), None), 4_000));
    assert_eq!(s.percent, Some(88));
  }

  #[test]
  fn placeholder_lama_dibersihkan_bukan_loading_selamanya() {
    let mut s = state(Some("Menyinkronkan kuota…"), None);
    assert!(apply_quota(&mut s, incoming(None, None), 1_000));
    assert_eq!(s.text, None);
    assert_eq!(s.synced_at_ms, None);
  }

  #[test]
  fn hasil_sukses_sebagian_gagal_kosong_timeout() {
    assert_eq!(quota_sync_outcome(2, 2, false), QuotaSyncOutcome::Success);
    assert_eq!(quota_sync_outcome(2, 1, false), QuotaSyncOutcome::Partial);
    assert_eq!(quota_sync_outcome(2, 0, false), QuotaSyncOutcome::Failed);
    assert_eq!(quota_sync_outcome(0, 0, false), QuotaSyncOutcome::Empty);
    assert_eq!(quota_sync_outcome(2, 0, true), QuotaSyncOutcome::Timeout);
    assert!(!quota_incoming_valid(&incoming(Some("Kuota cukup"), None)));
    assert!(quota_incoming_valid(&incoming(Some("Kuota cukup"), Some(100))));
  }
}
