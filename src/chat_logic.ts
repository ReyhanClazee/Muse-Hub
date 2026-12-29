// Logika murni chat: label akun, kode error tersanitasi.
// Diuji scripts/test-chat-logic.mjs.

export function accountLabel(alias: string, role?: string | null, email?: string | null): string {
  const name = (alias || "").trim();
  if ([...name].length > 1) return name;
  const r = (role || "").trim();
  if ([...r].length > 1) return r;
  const local = (email || "").split("@")[0].trim();
  if ([...local].length > 1) return local;
  return name;
}

// Kode spesifik dari error backend mentah; teks mentah tidak ditampilkan.
export function errorCode(raw: unknown, hasContent = false): string {
  const text = String(raw ?? "");
  const mh = text.match(/MH-[A-Z]+-[A-Z0-9]+/);
  if (mh) return mh[0];
  if (/登录|Cookie|auth|unauthor|sesi/i.test(text)) return "MH-SESI-01";
  if (/超时|timeout|timed out|等待/i.test(text)) return "MH-TIMEOUT-01";
  if (/暂未|未收到|未生成|同步|parse|解析/i.test(text)) return "MH-BALAS-01";
  if (hasContent) return "MH-PARSIAL-01";
  return "MH-KIRIM-01";
}

export function errorText(code: string): string {
  switch (code) {
    case "MH-SESI-01": return "Sesi akun berakhir. Masuk lagi untuk melanjutkan.";
    case "MH-TIMEOUT-01": return "Balasan belum diterima sampai batas waktu. Ketuk Coba lagi untuk menyinkronkan.";
    case "MH-BALAS-01": return "Balasan belum bisa dibaca. Ketuk Coba lagi untuk menyinkronkan.";
    case "MH-PARSIAL-01": return "Balasan baru sebagian. Ketuk Coba lagi untuk menyinkronkan sisanya.";
    case "MH-KIRIM-01": return "Pesan belum terkirim. Periksa koneksi lalu coba lagi.";
    default: return "Terjadi kesalahan. Coba lagi.";
  }
}

// Pesan hasil sinkron kuota: sukses hanya bila ada data valid masuk.
export function quotaSyncMessage(attempted: number, succeeded: number): string {
  if (attempted > 0 && succeeded >= attempted) return "Kuota disinkronkan.";
  if (succeeded > 0)
    return "Kuota sebagian disinkronkan. Sisanya memakai data terakhir.";
  return "Kuota belum bisa disinkronkan. Data terakhir tetap ditampilkan. (MH-KUOTA-01)";
}

// Sapaan Beranda generik: nama pengguna opsional dari Pengaturan.
export function greeting(name?: string | null): string {
  const n = (name || "").trim().replace(/\s+/g, " ").slice(0, 40);
  return n ? `Halo, ${n}` : "Halo";
}
