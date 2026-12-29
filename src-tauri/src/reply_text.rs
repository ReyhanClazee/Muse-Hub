//! Penggabungan teks balasan streaming/final.
//! Server bisa mengirim delta inkremental ("Masuk, ", "siap.") atau
//! snapshot kumulatif ("M", "Ma", "Masuk, siap."). Keduanya harus
//! menghasilkan teks utuh yang sama, tanpa duplikat dan tanpa fragmen.

/// Potongan yang perlu ditambahkan ke `cur` untuk chunk `chunk`.
/// `None` bila chunk sudah tercakup (snapshot lama / duplikat).
pub fn delta_append(cur: &str, chunk: &str) -> Option<String> {
  if chunk.is_empty() || chunk == cur {
    return None;
  }
  if let Some(suffix) = chunk.strip_prefix(cur) {
    // Snapshot kumulatif: hanya ekor barunya yang ditambahkan.
    return (!suffix.is_empty()).then(|| suffix.to_string());
  }
  if cur.starts_with(chunk) {
    // Snapshot lama yang lebih pendek dari yang sudah diterima.
    return None;
  }
  Some(chunk.to_string())
}

/// Gabungkan teks final ke teks yang sudah ada. Final yang lebih
/// panjang dan memuat awalan teks lama menggantikannya (sinkronisasi
/// balasan final), bukan ditempel jadi duplikat.
pub fn merge_final(existing: &str, final_text: &str) -> String {
  let existing = existing.trim();
  let final_text = final_text.trim();
  if final_text.is_empty() || existing == final_text {
    return existing.to_string();
  }
  if existing.is_empty() {
    return final_text.to_string();
  }
  if final_text.starts_with(existing) || existing.starts_with(final_text) {
    return if final_text.len() >= existing.len() {
      final_text.to_string()
    } else {
      existing.to_string()
    };
  }
  if existing.contains(final_text) {
    return existing.to_string();
  }
  if final_text.contains(existing) {
    return final_text.to_string();
  }
  format!("{existing}\n\n{final_text}")
}

/// Ratakan daftar chunk riwayat: chunk yang jadi awalan chunk lain
/// (parsial) dibuang, yang terpanjang dipertahankan.
pub fn dedup_chunks(chunks: Vec<String>) -> Vec<String> {
  let mut out: Vec<String> = Vec::new();
  for chunk in chunks {
    let chunk = chunk.trim().to_string();
    if chunk.is_empty() {
      continue;
    }
    if out.iter().any(|kept| kept == &chunk || kept.starts_with(&chunk)) {
      continue;
    }
    out.retain(|kept| !chunk.starts_with(kept.as_str()));
    out.push(chunk);
  }
  out
}

/// Label tampil akun: alias utuh; fragmen 1 karakter (hasil deteksi
/// otomatis lama) diganti peran/email yang utuh bila ada.
pub fn account_label(alias: &str, role: Option<&str>, email: Option<&str>) -> String {
  let alias = alias.trim();
  if alias.chars().count() > 1 {
    return alias.to_string();
  }
  if let Some(role) = role.map(str::trim).filter(|r| r.chars().count() > 1) {
    return role.to_string();
  }
  if let Some(local) = email
    .and_then(|e| e.split('@').next())
    .map(str::trim)
    .filter(|l| l.chars().count() > 1)
  {
    return local.to_string();
  }
  alias.to_string()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn stream(chunks: &[&str]) -> String {
    let mut cur = String::new();
    for chunk in chunks {
      if let Some(add) = delta_append(&cur, chunk) {
        cur.push_str(&add);
      }
    }
    cur
  }

  #[test]
  fn delta_incremental_masuk_siap() {
    assert_eq!(stream(&["Masuk, ", "siap."]), "Masuk, siap.");
    assert_eq!(stream(&["M", "asuk", ", siap", "."]), "Masuk, siap.");
  }

  #[test]
  fn delta_cumulative_snapshot_masuk_siap() {
    assert_eq!(
      stream(&["M", "Ma", "Masuk", "Masuk, ", "Masuk, siap", "Masuk, siap."]),
      "Masuk, siap."
    );
    // Snapshot lama/duplikat tidak menambah apa pun.
    assert_eq!(stream(&["Masuk, siap.", "Masuk", "Masuk, siap."]), "Masuk, siap.");
  }

  #[test]
  fn final_mengganti_parsial_bukan_duplikat() {
    assert_eq!(merge_final("Masuk, sia", "Masuk, siap."), "Masuk, siap.");
    assert_eq!(merge_final("", "Masuk, siap."), "Masuk, siap.");
    assert_eq!(merge_final("Masuk, siap.", "Masuk, siap."), "Masuk, siap.");
    assert_eq!(merge_final("Masuk, siap.", "p"), "Masuk, siap.");
  }

  #[test]
  fn label_akun_coding_utuh_bukan_fragmen() {
    assert_eq!(account_label("coding", None, None), "coding");
    assert_eq!(account_label("p", Some("coding"), None), "coding");
    assert_eq!(account_label("p", None, Some("coding@example.com")), "coding");
    assert_eq!(account_label("p", None, None), "p");
  }

  #[test]
  fn dedup_chunk_parsial_dan_final() {
    assert_eq!(
      dedup_chunks(vec!["Masuk, sia".into(), "Masuk, siap.".into()]),
      vec!["Masuk, siap.".to_string()]
    );
    assert_eq!(
      dedup_chunks(vec!["Masuk, siap.".into(), "p".into()]),
      vec!["Masuk, siap.".to_string(), "p".to_string()]
    );
  }
}
