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

/// Detail kuota hanya bukti sinkron bila memuat data nyata server
/// (persen/state/reset/label), bukan label fallback buatan klien.
pub trait QuotaDetailLike {
  fn has_real_data(&self) -> bool;
}

impl QuotaDetailLike for &str {
  fn has_real_data(&self) -> bool {
    !self.trim().is_empty() && !is_quota_placeholder(self)
  }
}

/// Teks yang menyatakan kuota tanpa batas: persen lama wajib dibuang,
/// bukan dipertahankan sebagai angka stale.
pub fn is_quota_unlimited_text(text: &str) -> bool {
  let low = text.trim().to_ascii_lowercase();
  low.contains("unlimited")
    || low.contains("tanpa batas")
    || low.contains("tidak terbatas")
    || text.contains("无限制")
    || text.contains("不限量")
    || text.contains("无限")
}

/// Data masuk dianggap valid hanya bila ada persen, detail nyata, atau
/// teks nyata (bukan placeholder loading). "Kuota cukup" sendirian
/// adalah placeholder, bukan bukti sinkron berhasil.
pub fn quota_incoming_valid<D: QuotaDetailLike>(incoming: &QuotaIncoming<D>) -> bool {
  incoming.percent.is_some_and(|p| p <= 100)
    || incoming.detail.as_ref().is_some_and(|d| d.has_real_data())
    || incoming
      .text
      .as_deref()
      .is_some_and(|t| !t.trim().is_empty() && t.trim().len() <= 60 && !is_quota_placeholder(t))
}

/// State hanya "tampilable" bila ada persen/detail/teks nyata; hanya
/// state seperti ini yang boleh memajukan synced_at.
fn quota_state_displayable<D: QuotaDetailLike>(state: &QuotaFields<D>) -> bool {
  state.percent.is_some_and(|p| p <= 100)
    || state.detail.as_ref().is_some_and(|d| d.has_real_data())
    || state
      .text
      .as_deref()
      .is_some_and(|t| !t.trim().is_empty() && !is_quota_placeholder(t))
}

/// Terapkan data kuota masuk ke state tersimpan. Mengembalikan true
/// bila state berubah. Aturan:
/// - masuk kosong/placeholder: state valid lama dipertahankan apa
///   adanya; placeholder lama dibersihkan agar tidak tampil loading
///   selamanya.
/// - masuk valid: teks/persen/detail yang ada diperbarui, yang tidak
///   ada (None) tidak menghapus nilai lama; waktu sinkron dicatat.
pub fn apply_quota<D: PartialEq + QuotaDetailLike>(
  state: &mut QuotaFields<D>,
  mut incoming: QuotaIncoming<D>,
  now_ms: u64,
) -> bool {
  // Detail placeholder tidak pernah disimpan, walau teks/persen valid.
  if incoming.detail.as_ref().is_some_and(|d| !d.has_real_data()) {
    incoming.detail = None;
  }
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
  let had_real_detail = incoming.detail.is_some();
  let unlimited = incoming
    .text
    .as_deref()
    .is_some_and(is_quota_unlimited_text);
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
  // Detail nyata tanpa persen (mis. server kini unlimited) atau teks
  // unlimited menghapus persen lama; tanpa keduanya persen lama tetap
  // karena data masuk parsial bukan bukti persen hilang.
  match incoming.percent {
    Some(percent) if percent <= 100 => {
      if state.percent != Some(percent) {
        state.percent = Some(percent);
        changed = true;
      }
    }
    _ if had_real_detail || unlimited => {
      if state.percent.is_some() {
        state.percent = None;
        changed = true;
      }
    }
    _ => {}
  }
  // Sinkron valid tercatat walau nilainya sama, tetapi probe berkala
  // tidak boleh memicu persist/emit terus: waktu hanya maju bila
  // nilai berubah atau sudah lewat 60 detik.
  let stale = state
    .synced_at_ms
    .is_none_or(|t| now_ms.saturating_sub(t) >= 60_000);
  if quota_state_displayable(state) && (changed || stale) {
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
  fn unlimited_menghapus_persen_stale_dan_synced_at_jujur() {
    let mut s = state(Some("已使用 12%"), Some(88));
    s.synced_at_ms = Some(1_000);
    assert!(apply_quota(&mut s, incoming(Some("Unlimited"), None), 2_000));
    assert_eq!(s.percent, None);
    assert_eq!(s.text.as_deref(), Some("Unlimited"));
    assert_eq!(s.synced_at_ms, Some(2_000));
    // Detail nyata tanpa persen juga menghapus persen lama.
    let mut s2 = state(None, Some(50));
    let mut masuk = incoming(None, None);
    masuk.detail = Some("Plan: Unlimited");
    assert!(apply_quota(&mut s2, masuk, 3_000));
    assert_eq!(s2.percent, None);
    // Persen di atas 100 bukan data valid.
    assert!(!quota_incoming_valid(&incoming(None, Some(101))));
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
    // Detail berisi label fallback saja bukan data nyata.
    let mut palsu = incoming(Some("Kuota cukup"), None);
    palsu.detail = Some("Kuota cukup");
    assert!(!quota_incoming_valid(&palsu));
    let mut nyata = incoming(None, None);
    nyata.detail = Some("已使用 12%");
    assert!(quota_incoming_valid(&nyata));
    // Detail placeholder dibuang walau persen valid.
    let mut s = state(None, None);
    let mut masuk = incoming(None, Some(88));
    masuk.detail = Some("Kuota cukup");
    assert!(apply_quota(&mut s, masuk, 1_000));
    assert_eq!(s.detail, None);
    assert_eq!(s.percent, Some(88));
  }
}
